//! Explicit operator recovery for effects whose results were lost.
use crate::{State, ThemeStyle, sessions};
use beale_contracts::v1::{AcknowledgeSessionRecoveryRequest, SessionRecovery};
use prost::Message;
use rune::{El, col, text};

pub(crate) fn show(state: &mut State, recovery: SessionRecovery) {
    if recovery.unresolved_tools.is_empty() {
        return;
    }
    if let Some(request) = &recovery.request {
        state.new_research_workspace_id = Some(request.workspace_id.clone());
    }
    state.session_busy = false;
    state.session_error =
        "An interrupted tool needs your review before this session can continue.".into();
    state.session_recovery = Some(recovery);
}

pub(crate) fn check(state: &mut State, turn: String) {
    request(state, turn, None);
}

fn acknowledge(state: &mut State) {
    if state.session_busy {
        return;
    }
    let Some(recovery) = &state.session_recovery else {
        return;
    };
    request(
        state,
        recovery.turn_id.clone(),
        Some(AcknowledgeSessionRecoveryRequest {
            tool_ids: recovery
                .unresolved_tools
                .iter()
                .map(|t| t.id.clone())
                .collect(),
        }),
    );
}

fn request(
    state: &mut State,
    turn: String,
    acknowledgement: Option<AcknowledgeSessionRecoveryRequest>,
) {
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    let generation = state.session_generation;
    let acknowledged = acknowledgement.is_some();
    // Keep the composer fenced while determining whether a failed first turn
    // has unknown effects; it may not have a committed session ID yet.
    state.session_busy = true;
    std::thread::spawn(move || {
        let result = (|| {
            let addr =
                crate::connection::configured_addr().map_err(|_| "Invalid app-server address")?;
            let client = sessions::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Recovery connection unavailable")?;
            runtime.block_on(async {
                let token = crate::provider_auth::authenticated_token(&client, addr).await?;
                let path = if acknowledged {
                    beale_contracts::SESSION_RECOVERY_ACKNOWLEDGE_PATH
                } else {
                    beale_contracts::SESSION_TURN_RECOVERY_PATH
                }
                .replace("{id}", &turn);
                let url = format!("http://{addr}{path}");
                let request = if let Some(body) = acknowledgement {
                    client
                        .post(url)
                        .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE)
                        .body(body.encode_to_vec())
                } else {
                    client.get(url)
                };
                let result: SessionRecovery =
                    sessions::decode(request.bearer_auth(token).send().await.map_err(
                        |_| "Recovery request interrupted; retry after checking connection.",
                    )?)
                    .await?;
                validate(&result, &turn)?;
                Ok::<_, String>(result)
            })
        })();
        handle.update(move |state, _| {
            if state.session_generation != generation {
                return;
            }
            state.session_busy = false;
            match result {
                Ok(recovery) if acknowledged => {
                    if let Some(request) = recovery.request {
                        crate::begin_session_stream_after(
                            state,
                            request,
                            recovery.turn_id,
                            recovery.after_event,
                            (recovery.work_turn_number, recovery.work_elapsed_ms),
                        );
                    }
                }
                Ok(recovery) => show(state, recovery),
                Err(error) if acknowledged => {
                    state.session_error = error;
                }
                Err(_) => {}
            }
        });
    });
}

fn validate(result: &SessionRecovery, turn: &str) -> Result<(), String> {
    let valid = result.turn_id == turn
        && uuid::Uuid::parse_str(turn).is_ok()
        && result
            .request
            .as_ref()
            .is_some_and(|r| uuid::Uuid::parse_str(&r.workspace_id).is_ok())
        && result.unresolved_tools.len() <= 32
        && result
            .unresolved_tools
            .iter()
            .all(|t| !t.id.is_empty() && t.id.len() <= 128 && t.is_error);
    if valid {
        Ok(())
    } else {
        Err("Invalid session recovery response".into())
    }
}

pub(crate) fn view(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let recovery = state.session_recovery.as_ref()?;
    let mut panel = col().key("session-recovery").w_full().gap(10.0).child(
        text("Check whether these operations changed files, started processes, or affected a target. Acknowledging preserves their unknown outcomes and closes the turn without rerunning them.").font(crate::ui_font(13.0,400.0)).color(theme.color("#969696")).wrap()
    );
    for tool in &recovery.unresolved_tools {
        panel = panel.child(
            text(format!("{}\n{}", tool.name, tool.arguments))
                .font(crate::ui_font(12.0, 400.0))
                .color(theme.color("#c8c8c8"))
                .wrap(),
        );
    }
    if !state.session_busy {
        panel = panel.child(
            crate::design::primary_button("Effects checked — close turn", theme)
                .key("session-recovery-acknowledge")
                .on_press(acknowledge),
        );
    }
    Some(panel)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_is_fenced_to_its_turn_and_requires_error_records() {
        let turn = uuid::Uuid::new_v4().to_string();
        let mut recovery = SessionRecovery {
            turn_id: turn.clone(),
            request: Some(beale_contracts::v1::SubmitSessionTurnRequest {
                workspace_id: uuid::Uuid::new_v4().to_string(),
                ..Default::default()
            }),
            unresolved_tools: vec![beale_contracts::v1::SessionToolDetailPage {
                id: "tool-example".into(),
                is_error: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(validate(&recovery, &turn).is_ok());
        assert!(validate(&recovery, &uuid::Uuid::new_v4().to_string()).is_err());
        recovery.unresolved_tools[0].is_error = false;
        assert!(validate(&recovery, &turn).is_err());
    }
}
