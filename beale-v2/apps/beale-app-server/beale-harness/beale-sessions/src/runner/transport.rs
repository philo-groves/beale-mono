use super::*;
use axum::{
    Router,
    extract::{
        State,
        ws::{Message, WebSocketUpgrade},
    },
    http::{HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    routing::get,
};
use futures_util::{SinkExt, StreamExt};
use std::collections::HashSet;

pub(super) fn router(proxy: Proxy) -> Router {
    Router::new()
        .route(CONNECT_PATH, get(connect))
        .with_state(proxy)
}

async fn connect(
    State(proxy): State<Proxy>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<axum::response::Response, StatusCode> {
    if !headers
        .get("sec-websocket-protocol")
        .and_then(|h| h.to_str().ok())
        .is_some_and(|v| v.split(',').any(|v| v.trim() == SUBPROTOCOL))
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let (principal, reconnect) = proxy
        .journal
        .connect(token, now())
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    let mut response = upgrade
        .protocols([SUBPROTOCOL])
        .max_message_size(MAX_FRAME_BYTES)
        .max_frame_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| serve(proxy, principal, socket))
        .into_response();
    let mut credential =
        HeaderValue::from_str(&reconnect).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    credential.set_sensitive(true);
    response
        .headers_mut()
        .insert(RECONNECT_TOKEN_HEADER, credential);
    Ok(response)
}

async fn serve(proxy: Proxy, principal: Principal, socket: axum::extract::ws::WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let (sender, mut receiver) = tokio::sync::mpsc::channel::<Frame<Response>>(32);
    let mut initialized = false;
    let mut inspection_registration = None;
    let mut announced = HashSet::new();
    let mut controls = std::collections::HashMap::new();
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
    let effects = Arc::new(tokio::sync::Semaphore::new(RUNNER_EFFECTS));
    let backlog = Arc::new(tokio::sync::Semaphore::new(RUNNER_BACKLOG));
    loop {
        tokio::select! {
            input = stream.next() => {
                let Some(Ok(message)) = input else { break; };
                let text = match message {
                    Message::Text(text) => text,
                    Message::Close(_) => break,
                    Message::Ping(_) | Message::Pong(_) => continue,
                    _ => break,
                };
                let Ok(frame) = decode_request(text.as_bytes()) else { break; };
                if proxy.journal.principal(&principal,now()).is_err() { break; }
                if !initialized {
                    let Request::Hello(hello) = &frame.body else { break; };
                    if proxy.journal.hello(&principal,hello).is_err() { break; }
                    initialized = true;
                    if let Some(broker) = proxy.backend.review_inspections() {
                        let Ok(registration) = broker.register(&principal, sender.clone()) else { break; };
                        inspection_registration = Some(registration);
                    }
                    let reply = Frame { version:VERSION,message_id:frame.message_id,body:Response::Welcome {
                        runner_id:principal.runner_id.clone(),heartbeat_interval_ms:10_000,credential_expires_at_ms:principal.expires } };
                    if send(&mut sink,&reply).await.is_err() { break; }
                    // Controls precede fresh assignment announcements. A guest
                    // must not dispatch an offline instruction before learning
                    // about a Stop/Reconfigure issued while disconnected.
                    let Ok(current)=proxy.journal.controls(&principal.runner_id) else {break;};
                    for (lease,command) in current {
                        controls.insert((lease.assignment_id.clone(),lease.epoch),command);
                        let frame=Frame {version:VERSION,message_id:Uuid::new_v4().to_string(),body:Response::Control {lease,command}};
                        if send(&mut sink,&frame).await.is_err() {return;}
                    }
                } else {
                    // Only a runner far beyond any real workload is disconnected.
                    // Busy slots make a request wait; they never drop the socket,
                    // which would leave every operation in flight indeterminate.
                    let Ok(accepted) = backlog.clone().try_acquire_owned() else { break; };
                    let worker = proxy.clone(); let principal = principal.clone(); let sender = sender.clone();
                    let effects = effects.clone();
                    // Host effects outlive the socket. Reconnection observes their
                    // durable status instead of dropping and repeating the effect.
                    tokio::spawn(async move {
                        let _accepted = accepted;
                        // Heartbeats, checkpoints and other brief journal work
                        // are never queued behind slow provider or tool calls.
                        let _slots = if matches!(frame.body, Request::Infer(_) | Request::CallTool(_)) {
                            let Ok(own) = effects.acquire_owned().await else { return; };
                            let Ok(shared) = worker.slots.clone().acquire_owned().await else { return; };
                            Some((own, shared))
                        } else {
                            None
                        };
                        let result = worker.handle(&principal,frame).await;
                        let _ = sender.send(result).await;
                    });
                }
            },
            Some(reply) = receiver.recv() => { if send(&mut sink,&reply).await.is_err() { break; } },
            _ = tick.tick() => {
                if proxy.journal.principal(&principal,now()).is_err() { break; }
                if initialized {
                    let Ok(assignments) = proxy.journal.assignments(&principal.runner_id,now()) else { break; };
                    for assignment in assignments {
                        if announced.insert((assignment.lease.assignment_id.clone(),assignment.lease.epoch,assignment.config_revision)) {
                            let frame = Frame { version:VERSION,message_id:Uuid::new_v4().to_string(),body:Response::Assignment(Box::new(assignment)) };
                            if send(&mut sink,&frame).await.is_err() { return; }
                        }
                    }
                    let Ok(current) = proxy.journal.controls(&principal.runner_id) else { break; };
                    for (lease,command) in current {
                        let key=(lease.assignment_id.clone(),lease.epoch);
                        if controls.get(&key) != Some(&command) {
                            controls.insert(key,command);
                            let frame=Frame {version:VERSION,message_id:Uuid::new_v4().to_string(),body:Response::Control {lease,command}};
                            if send(&mut sink,&frame).await.is_err() { return; }
                        }
                    }
                }
            },
        }
    }
    drop(inspection_registration);
}

async fn send(
    sink: &mut futures_util::stream::SplitSink<axum::extract::ws::WebSocket, Message>,
    frame: &Frame<Response>,
) -> anyhow::Result<()> {
    let text = serde_json::to_string(frame)?;
    anyhow::ensure!(text.len() <= MAX_FRAME_BYTES, "runner response too large");
    sink.send(Message::Text(text.into())).await?;
    Ok(())
}
