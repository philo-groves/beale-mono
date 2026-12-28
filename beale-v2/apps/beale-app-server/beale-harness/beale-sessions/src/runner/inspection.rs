//! Ephemeral read-only challenges on an authenticated runner connection.
use super::*;
use anyhow::{Context, ensure};
use std::{collections::HashMap, sync::Mutex};
use tokio::sync::{mpsc, oneshot};

struct Connection {
    tag: String,
    generation: i64,
    sender: mpsc::Sender<Frame<Response>>,
}
struct PendingRead {
    runner: String,
    tag: String,
    generation: i64,
    context: OperationContext,
    reply: oneshot::Sender<Option<String>>,
}
#[derive(Default)]
pub struct InspectionBroker {
    connections: Mutex<HashMap<String, Connection>>,
    pending: Mutex<HashMap<String, PendingRead>>,
}
pub(super) struct Registration {
    broker: Arc<InspectionBroker>,
    runner: String,
    tag: String,
}
impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut connections) = self.broker.connections.lock()
            && connections
                .get(&self.runner)
                .is_some_and(|c| c.tag == self.tag)
        {
            connections.remove(&self.runner);
        }
        if let Ok(mut pending) = self.broker.pending.lock() {
            pending.retain(|_, p| p.tag != self.tag);
        }
    }
}
struct ReadGuard<'a> {
    broker: &'a InspectionBroker,
    id: String,
}
impl Drop for ReadGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.broker.pending.lock() {
            pending.remove(&self.id);
        }
    }
}
impl InspectionBroker {
    pub(super) fn register(
        self: &Arc<Self>,
        principal: &Principal,
        sender: mpsc::Sender<Frame<Response>>,
    ) -> anyhow::Result<Registration> {
        let tag = Uuid::new_v4().to_string();
        let mut connections = self
            .connections
            .lock()
            .map_err(|_| fault(ErrorCode::Unavailable))?;
        ensure!(
            connections
                .get(&principal.runner_id)
                .is_none_or(|c| c.generation <= principal.generation),
            "stale inspection connection"
        );
        connections.insert(
            principal.runner_id.clone(),
            Connection {
                tag: tag.clone(),
                generation: principal.generation,
                sender,
            },
        );
        self.pending
            .lock()
            .map_err(|_| fault(ErrorCode::Unavailable))?
            .retain(|_, p| p.runner != principal.runner_id);
        drop(connections);
        Ok(Registration {
            broker: self.clone(),
            runner: principal.runner_id.clone(),
            tag,
        })
    }

    /// Source is untrusted. The caller must redact before paging or model use.
    pub async fn inspect(
        &self,
        assignment: &Assignment,
        operation: &str,
        path: &str,
    ) -> anyhow::Result<String> {
        ensure!(
            !path.is_empty() && path.len() <= 4096 && !path.contains('\0'),
            "invalid inspection path"
        );
        let (tag, generation, sender) = {
            let connections = self
                .connections
                .lock()
                .map_err(|_| fault(ErrorCode::Unavailable))?;
            let connection = connections
                .get(&assignment.runner_id)
                .context("runner inspection connection unavailable")?;
            (
                connection.tag.clone(),
                connection.generation,
                connection.sender.clone(),
            )
        };
        let id = Uuid::new_v4().to_string();
        let context = OperationContext {
            lease: assignment.lease.clone(),
            config_revision: assignment.config_revision,
            operation_id: operation.into(),
        };
        let (reply, receiver) = oneshot::channel();
        {
            let mut pending = self
                .pending
                .lock()
                .map_err(|_| fault(ErrorCode::Unavailable))?;
            ensure!(pending.len() < 256, "review inspection capacity exceeded");
            pending.insert(
                id.clone(),
                PendingRead {
                    runner: assignment.runner_id.clone(),
                    tag,
                    generation,
                    context: context.clone(),
                    reply,
                },
            );
        }
        let _guard = ReadGuard {
            broker: self,
            id: id.clone(),
        };
        sender
            .try_send(Frame {
                version: VERSION,
                message_id: Uuid::new_v4().to_string(),
                body: Response::ReviewInspection(Operation {
                    context,
                    payload: beale_contracts::review::Inspection {
                        id,
                        path: path.into(),
                    },
                }),
            })
            .context("runner inspection connection unavailable")?;
        tokio::time::timeout(std::time::Duration::from_secs(10), receiver)
            .await??
            .context("runner source unavailable for inspection")
    }

    pub(super) fn accept(
        &self,
        principal: &Principal,
        operation: &Operation<beale_contracts::review::InspectionReply>,
    ) -> anyhow::Result<()> {
        let mut pending = self
            .pending
            .lock()
            .map_err(|_| fault(ErrorCode::Unavailable))?;
        let read = pending
            .get(&operation.payload.id)
            .ok_or_else(|| fault(ErrorCode::OperationConflict))?;
        ensure_code(
            read.runner == principal.runner_id
                && read.generation == principal.generation
                && read.context == operation.context,
            ErrorCode::OperationConflict,
        )?;
        let read = pending
            .remove(&operation.payload.id)
            .ok_or_else(|| fault(ErrorCode::OperationConflict))?;
        let _ = read.reply.send(operation.payload.source.clone());
        Ok(())
    }
}
