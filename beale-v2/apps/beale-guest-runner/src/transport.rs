use crate::{journal::Journal, now};
use anyhow::{Context, Result, ensure};
use beale_contracts::runner::*;
use futures_util::{SinkExt, StreamExt};
use std::{collections::BTreeMap, time::Duration};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{Message, client::IntoClientRequest, protocol::WebSocketConfig},
};

#[derive(Clone, Default)]
pub struct LiveState {
    pub connected: bool,
    pub connection_generation: u64,
    /// Assignments re-announced after this connection's Welcome/controls.
    pub confirmed: std::collections::BTreeSet<String>,
    pub assignments: BTreeMap<String, Assignment>,
    pub controls: BTreeMap<String, (Lease, Control)>,
}
impl LiveState {
    pub fn control(&self, assignment: &Assignment) -> Control {
        self.controls
            .get(&assignment.lease.assignment_id)
            .filter(|(lease, _)| *lease == assignment.lease)
            .map_or(Control::Continue, |(_, command)| *command)
    }
    pub fn leased(&self, assignment: &Assignment, time: u64) -> bool {
        self.connected
            && self.confirmed.contains(&assignment.lease.assignment_id)
            && self
                .assignments
                .get(&assignment.lease.assignment_id)
                .is_some_and(|a| {
                    a.lease == assignment.lease
                        && a.config_revision == assignment.config_revision
                        && a.lease_expires_at_ms > time
                })
    }
}
struct Call {
    frame: Frame<Request>,
    reply: oneshot::Sender<Result<Response>>,
}
struct Disconnect(watch::Sender<LiveState>);
impl Drop for Disconnect {
    fn drop(&mut self) {
        self.0.send_modify(|state| state.connected = false);
    }
}
#[derive(Clone)]
pub struct Client {
    sender: mpsc::Sender<Call>,
    pub state: watch::Receiver<LiveState>,
}
impl Client {
    pub async fn call(&self, request: Request) -> Result<Response> {
        request.validate().map_err(anyhow::Error::msg)?;
        let (reply, result) = oneshot::channel();
        self.sender
            .send(Call {
                frame: Frame {
                    version: VERSION,
                    message_id: uuid::Uuid::new_v4().to_string(),
                    body: request,
                },
                reply,
            })
            .await
            .context("runner transport stopped")?;
        result.await.context("runner transport stopped")?
    }
    pub async fn wait_connected(&self, assignment: &Assignment) -> Result<()> {
        let mut state = self.state.clone();
        loop {
            let current = state.borrow().clone();
            if current.leased(assignment, now()) {
                return Ok(());
            }
            if let Some(a) = current.assignments.get(&assignment.lease.assignment_id) {
                ensure!(
                    a.lease == assignment.lease
                        && a.config_revision == assignment.config_revision
                        && a.lease_expires_at_ms > now(),
                    "assignment lease expired or replaced"
                );
            }
            tokio::select! { changed=state.changed()=> {changed.context("runner transport stopped")?;}, _=tokio::time::sleep(Duration::from_millis(100))=>{} }
        }
    }
}

pub fn start(
    bootstrap: Bootstrap,
    hello: Hello,
    journal: Journal,
) -> (
    Client,
    mpsc::Receiver<Assignment>,
    tokio::task::JoinHandle<Result<()>>,
) {
    let (sender, receiver) = mpsc::channel(32);
    let (state, watch) = watch::channel(LiveState::default());
    let (assignments, events) = mpsc::channel(128);
    let task = tokio::spawn(serve(
        bootstrap,
        hello,
        journal,
        receiver,
        state,
        assignments,
    ));
    (
        Client {
            sender,
            state: watch,
        },
        events,
        task,
    )
}

async fn serve(
    bootstrap: Bootstrap,
    hello: Hello,
    journal: Journal,
    mut calls: mpsc::Receiver<Call>,
    state: watch::Sender<LiveState>,
    assignments: mpsc::Sender<Assignment>,
) -> Result<()> {
    let _disconnect = Disconnect(state.clone());
    let endpoint = url::Url::parse(&bootstrap.endpoint).context("invalid runner endpoint")?;
    ensure!(
        matches!(endpoint.scheme(), "ws" | "wss")
            && endpoint.username().is_empty()
            && endpoint.password().is_none()
            && endpoint.query().is_none()
            && endpoint.fragment().is_none()
            && endpoint.path() == CONNECT_PATH,
        "invalid runner endpoint"
    );
    let mut credential = bootstrap.enrollment_token;
    let mut expires = bootstrap.expires_at_ms;
    let mut pending: BTreeMap<String, Call> = BTreeMap::new();
    let mut backoff = 250u64;
    loop {
        state.send_modify(|s| s.connected = false);
        ensure!(
            expires > now(),
            "runner credential expired; host bootstrap renewal required"
        );
        if calls.is_closed() {
            return Ok(());
        }
        let mut request = bootstrap.endpoint.as_str().into_client_request()?;
        let mut authorization = format!("Bearer {credential}")
            .parse::<tokio_tungstenite::tungstenite::http::HeaderValue>()?;
        authorization.set_sensitive(true);
        request.headers_mut().insert("authorization", authorization);
        request
            .headers_mut()
            .insert("sec-websocket-protocol", SUBPROTOCOL.parse()?);
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_FRAME_BYTES))
            .max_frame_size(Some(MAX_FRAME_BYTES));
        let opened = tokio::time::timeout(
            Duration::from_secs(10),
            connect_async_with_config(request, Some(config), false),
        )
        .await;
        let (mut socket, response) = match opened {
            Ok(Ok(value)) => value,
            _ => {
                tokio::time::sleep(Duration::from_millis(backoff)).await;
                backoff = (backoff * 2).min(5_000);
                continue;
            }
        };
        ensure!(
            response
                .headers()
                .get("sec-websocket-protocol")
                .and_then(|v| v.to_str().ok())
                == Some(SUBPROTOCOL),
            "runner subprotocol mismatch"
        );
        credential = response
            .headers()
            .get(RECONNECT_TOKEN_HEADER)
            .and_then(|v| v.to_str().ok())
            .filter(|v| v.len() == 64)
            .context("missing runner reconnect credential")?
            .into();
        // The upgrade exchange already issued a fresh 24-hour token. Welcome
        // supplies the authoritative expiry; retain a short retry window if
        // Welcome itself is lost after consuming the enrollment token.
        expires = now() + 60_000;
        let hello_frame = Frame {
            version: VERSION,
            message_id: uuid::Uuid::new_v4().to_string(),
            body: Request::Hello(hello.clone()),
        };
        if send(&mut socket, message(&hello_frame)?).await.is_err() {
            continue;
        }
        let welcome = tokio::time::timeout(Duration::from_secs(10), socket.next()).await;
        let Ok(Some(Ok(Message::Text(text)))) = welcome else {
            continue;
        };
        let frame: Frame<Response> = decode(text.as_bytes()).map_err(anyhow::Error::msg)?;
        let Response::Welcome {
            runner_id,
            heartbeat_interval_ms,
            credential_expires_at_ms,
        } = frame.body
        else {
            anyhow::bail!("runner welcome required");
        };
        ensure!(
            (1_000..=60_000).contains(&heartbeat_interval_ms) && credential_expires_at_ms > now(),
            "invalid heartbeat or credential expiry"
        );
        journal.bind_runner(&runner_id)?;
        expires = credential_expires_at_ms;
        backoff = 250;
        state.send_modify(|s| {
            s.connected = true;
            s.connection_generation = s.connection_generation.saturating_add(1);
            s.confirmed.clear();
        });
        pending.retain(|_, call| !call.reply.is_closed());
        let mut failed = false;
        for call in pending.values() {
            if send(&mut socket, message(&call.frame)?).await.is_err() {
                failed = true;
                break;
            }
        }
        if failed {
            continue;
        }
        let mut heartbeat = tokio::time::interval(Duration::from_millis(heartbeat_interval_ms));
        let mut liveness = tokio::time::interval(Duration::from_secs(1));
        let mut last_receive = now();
        let (inspection_sender, mut inspection_replies) = mpsc::channel::<Frame<Request>>(16);
        let inspection_slots = std::sync::Arc::new(tokio::sync::Semaphore::new(8));
        loop {
            tokio::select! {
                Some(reply)=inspection_replies.recv()=> {
                    if send(&mut socket,message(&reply)?).await.is_err() {break;}
                }
                call=calls.recv()=> {
                    let Some(call)=call else {state.send_modify(|s|s.connected=false);return Ok(());};
                    let message=message(&call.frame)?;
                    pending.insert(call.frame.message_id.clone(),call);
                    if send(&mut socket,message).await.is_err() {break;}
                }
                input=socket.next()=> {
                    let Some(Ok(input))=input else {break;};
                    last_receive=now();
                    match input {
                        Message::Text(text)=> {
                            let frame:Frame<Response>=decode(text.as_bytes()).map_err(anyhow::Error::msg)?;
                            match &frame.body {
                                Response::ReviewInspection(operation)=> {
                                    let proposed = pending.values().any(|call| !call.reply.is_closed() && matches!(&call.frame.body, Request::CallTool(op) if op.context == operation.context && op.payload.publish_id == operation.context.operation_id));
                                    let assignment = state.borrow().assignments.get(&operation.context.lease.assignment_id).cloned();
                                    if proposed && let Some(assignment) = assignment && let Ok(slot) = inspection_slots.clone().try_acquire_owned() {
                                        let operation = operation.clone(); let journal = journal.clone();
                                        let sender = inspection_sender.clone(); let live = state.subscribe();
                                        tokio::spawn(async move {
                                            let _slot = slot;
                                            let reply = inspect_source(&journal, &live, &assignment, operation).await;
                                            let _ = sender.send(reply).await;
                                        });
                                    }
                                }
                                Response::Assignment(assignment)=> {
                                    assignment.validate(&hello).map_err(anyhow::Error::msg)?;
                                    ensure!(assignment.runner_id==runner_id,"assignment runner mismatch");
                                    let changed=state.borrow().assignments.get(&assignment.lease.assignment_id).is_none_or(|old|old.lease!=assignment.lease || old.config_revision!=assignment.config_revision);
                                    state.send_modify(|s|{s.confirmed.insert(assignment.lease.assignment_id.clone());s.assignments.insert(assignment.lease.assignment_id.clone(),*assignment.clone());});
                                    if changed {assignments.send(*assignment.clone()).await.context("runner consumer stopped")?;}
                                }
                                Response::Control {lease,command}=>state.send_modify(|s|{s.controls.insert(lease.assignment_id.clone(),(lease.clone(),*command));}),
                                Response::LeaseRenewed {lease,expires_at_ms}=>state.send_modify(|s|{
                                    if let Some(a)=s.assignments.get_mut(&lease.assignment_id) && a.lease==*lease {a.lease_expires_at_ms = *expires_at_ms;}
                                }),
                                _=>{}
                            }
                            if let Some(call)=pending.remove(&frame.message_id) {
                                if matches!(frame.body,Response::Accepted) && let Request::Complete(operation)=&call.frame.body {
                                    state.send_modify(|s| {let id=&operation.context.lease.assignment_id;s.assignments.remove(id);s.confirmed.remove(id);s.controls.remove(id);});
                                }
                                let _=call.reply.send(Ok(frame.body));
                            }
                        }
                        Message::Close(_)=>break,
                        Message::Ping(bytes)=>{if send(&mut socket,Message::Pong(bytes)).await.is_err(){break;}}
                        Message::Pong(_)=>{},
                        _=>anyhow::bail!("unsupported runner transport frame"),
                    }
                }
                _=heartbeat.tick()=> {
                    let active={let current=state.borrow();current.assignments.values().filter(|a|current.confirmed.contains(&a.lease.assignment_id) && a.lease_expires_at_ms>now()).cloned().collect::<Vec<_>>()};
                    for assignment in active {
                        let request=Frame {version:VERSION,message_id:uuid::Uuid::new_v4().to_string(),body:Request::Heartbeat(Operation {context:crate::context(&assignment,uuid::Uuid::new_v4().to_string()),payload:()})};
                        if send(&mut socket,message(&request)?).await.is_err(){failed=true;break;}
                    }
                    if failed {break;}
                    if send(&mut socket,Message::Ping(Vec::new().into())).await.is_err(){break;}
                }
                _=liveness.tick()=> {
                    pending.retain(|_,call|!call.reply.is_closed());
                    // Renewal reuses authenticated upgrade and fences the old
                    // socket. No provider or enrollment credential is journaled.
                    if now().saturating_add(60_000)>=expires || now().saturating_sub(last_receive)>heartbeat_interval_ms*3 {break;}
                }
            }
        }
    }
}

async fn inspect_source(
    journal: &Journal,
    live: &watch::Receiver<LiveState>,
    assignment: &Assignment,
    operation: Operation<beale_contracts::review::Inspection>,
) -> Frame<Request> {
    let connection_generation = live.borrow().connection_generation;
    let valid = || {
        operation.context.matches(assignment)
            && live.borrow().connection_generation == connection_generation
            && live.borrow().leased(assignment, now())
            && live.borrow().control(assignment) == Control::Continue
    };
    let mut source = None;
    if valid() && operation.payload.valid() {
        let read = async {
            let workspace = crate::files::inspection_workspace(journal, assignment)?;
            beale_tools::inspection::read_source(
                &workspace,
                journal.root(),
                &operation.payload.path,
            )
            .await
        };
        if let Ok(Ok(text)) = tokio::time::timeout(Duration::from_secs(8), read).await
            && valid()
        {
            source = Some(text);
        }
    }
    let mut frame = Frame {
        version: VERSION,
        message_id: uuid::Uuid::new_v4().to_string(),
        body: Request::ReviewInspection(Operation {
            context: operation.context,
            payload: beale_contracts::review::InspectionReply {
                id: operation.payload.id,
                source,
            },
        }),
    };
    if message(&frame).is_err()
        && let Request::ReviewInspection(reply) = &mut frame.body
    {
        reply.payload.source = None;
    }
    frame
}

fn message(frame: &Frame<Request>) -> Result<Message> {
    let text = serde_json::to_string(frame)?;
    ensure!(
        text.len() <= MAX_FRAME_BYTES,
        "runner request exceeds frame limit"
    );
    Ok(Message::Text(text.into()))
}

async fn send(
    socket: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    message: Message,
) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(5), socket.send(message))
        .await
        .context("runner send timed out")??;
    Ok(())
}
