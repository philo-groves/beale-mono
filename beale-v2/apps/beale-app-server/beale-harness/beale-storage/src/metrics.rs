//! Session measurements derived from committed facts and append-only turn events.
use super::{ChildTurnRow, HostDatabase, ModelUsageRow, SessionRow, ToolCallRow, TurnRow};
use anyhow::{Result, ensure};
use rusqlite::{Transaction, params};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub turns: u64,
    pub turn_duration_ms: u64,
    pub longest_turn_ms: u64,
    pub tool_calls: u64,
    pub tool_errors: u64,
    pub distinct_tools: u64,
    pub model_calls: u64,
    pub model_duration_ms: u64,
    pub longest_model_call_ms: u64,
    pub distinct_models: u64,
    pub subagent_reports: u64,
    pub subagent_error_reports: u64,
    pub subagent_cancelled: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub id: u64,
    pub at_ms: u64,
    pub kind: String,
    pub role: String,
    pub value: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventPage {
    pub events: Vec<Event>,
    pub next_id: u64,
    pub has_more: bool,
    /// Old committed turns predate event collection; their totals remain available.
    pub complete_from_start: bool,
}

pub(super) fn record_turn(
    tx: &Transaction<'_>,
    session: &SessionRow,
    turn: &TurnRow,
    agent_role: Option<&str>,
    tools: &[ToolCallRow],
    model_usage: Option<&[ModelUsageRow]>,
    child_turns: &[ChildTurnRow],
) -> Result<()> {
    let at = session.last_message_at_ms.max(0);
    let role = agent_role.unwrap_or("main");
    let record = |at_ms: i64, kind: &str, role: &str, value: i64| -> Result<()> {
        tx.execute(
            "INSERT INTO session_metric_events(session_id,turn_number,at_ms,kind,role,value) VALUES (?1,?2,?3,?4,?5,?6)",
            params![session.id, turn.number, at_ms.max(0), kind, role, value.max(0)],
        )?;
        Ok(())
    };
    record(at, "turn.committed", role, 1)?;
    record(at, "turn.duration_ms", role, turn.duration_ms)?;
    for tool in tools {
        record(
            if tool.created_at_ms > 0 {
                tool.created_at_ms
            } else {
                at
            },
            if tool.is_error {
                "tool.error"
            } else {
                "tool.success"
            },
            &tool.agent_role,
            1,
        )?;
    }
    if let Some(model_usage) = model_usage {
        for item in model_usage {
            let observed = if item.observed_at_ms > 0 {
                item.observed_at_ms
            } else {
                at
            };
            record(observed, "model.call", &item.role, 1)?;
            record(observed, "model.duration_ms", &item.role, item.duration_ms)?;
            if let Some(tokens) = item.input_tokens {
                record(observed, "model.input_tokens", &item.role, tokens)?;
            }
            if let Some(tokens) = item.output_tokens {
                record(observed, "model.output_tokens", &item.role, tokens)?;
            }
            if let Some(tokens) = item.cache_read_tokens {
                record(observed, "model.cache_read_tokens", &item.role, tokens)?;
            }
        }
    }
    for child in child_turns {
        record(
            if child.completed_at_ms > 0 {
                child.completed_at_ms
            } else {
                at
            },
            match child.status.as_str() {
                "completed" => "subagent.report",
                "failed" => "subagent.error_report",
                "cancelled" => "subagent.cancelled",
                _ => unreachable!("child status is validated before recording metrics"),
            },
            &child.role,
            1,
        )?;
    }
    Ok(())
}

impl HostDatabase {
    /// Recompute totals from canonical committed tables, including sessions created before
    /// event collection began. Values are never inferred from model text.
    pub fn session_metric_totals(&self, session_id: &str) -> Result<Totals> {
        self.with_connection(|db| {
            let (turns, turn_duration_ms, longest_turn_ms): (i64, i64, i64) = db.query_row(
                "SELECT count(*),coalesce(sum(duration_ms),0),coalesce(max(duration_ms),0) FROM session_turns WHERE session_id=?1",
                [session_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
            )?;
            let (tool_calls, tool_errors, distinct_tools): (i64, i64, i64) = db.query_row(
                "SELECT count(*),coalesce(sum(is_error),0),count(DISTINCT name) FROM session_tool_calls WHERE session_id=?1",
                [session_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
            )?;
            let (model_calls, model_duration_ms, longest_model_call_ms): (i64, i64, i64) = db.query_row(
                "SELECT count(*),coalesce(sum(m.duration_ms),0),coalesce(max(m.duration_ms),0) FROM session_model_usage m JOIN session_turns t ON t.session_id=m.session_id AND t.number=m.turn_number WHERE m.session_id=?1",
                [session_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
            )?;
            let distinct_models: i64 = db.query_row(
                "SELECT count(*) FROM (SELECT m.provider,m.method,m.model FROM session_model_usage m JOIN session_turns t ON t.session_id=m.session_id AND t.number=m.turn_number WHERE m.session_id=?1 GROUP BY m.provider,m.method,m.model)",
                [session_id], |r| r.get(0),
            )?;
            let (subagent_reports, subagent_error_reports, subagent_cancelled): (i64, i64, i64) = db.query_row(
                "SELECT coalesce(sum(status='completed'),0),coalesce(sum(status='failed'),0),coalesce(sum(status='cancelled'),0) FROM session_child_turns WHERE session_id=?1",
                [session_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
            )?;
            Ok(Totals {
                turns: u64::try_from(turns)?,
                turn_duration_ms: u64::try_from(turn_duration_ms)?,
                longest_turn_ms: u64::try_from(longest_turn_ms)?,
                tool_calls: u64::try_from(tool_calls)?,
                tool_errors: u64::try_from(tool_errors)?,
                distinct_tools: u64::try_from(distinct_tools)?,
                model_calls: u64::try_from(model_calls)?,
                model_duration_ms: u64::try_from(model_duration_ms)?,
                longest_model_call_ms: u64::try_from(longest_model_call_ms)?,
                distinct_models: u64::try_from(distinct_models)?,
                subagent_reports: u64::try_from(subagent_reports)?,
                subagent_error_reports: u64::try_from(subagent_error_reports)?,
                subagent_cancelled: u64::try_from(subagent_cancelled)?,
            })
        })
    }

    pub fn session_metric_events(
        &self,
        session_id: &str,
        after: u64,
        limit: u32,
    ) -> Result<EventPage> {
        ensure!((1..=256).contains(&limit), "invalid metric page size");
        self.with_connection(|db| {
            let mut statement = db.prepare(
                "SELECT id,at_ms,kind,role,value FROM session_metric_events WHERE session_id=?1 AND id>?2 ORDER BY id LIMIT ?3",
            )?;
            let rows = statement.query_map(params![session_id, i64::try_from(after)?, i64::from(limit) + 1], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?))
            })?.collect::<rusqlite::Result<Vec<_>>>()?;
            let has_more = rows.len() > limit as usize;
            let events = rows.into_iter().take(limit as usize).map(|(id,at_ms,kind,role,value)| {
                Ok(Event { id: u64::try_from(id)?, at_ms: u64::try_from(at_ms)?, kind, role, value: u64::try_from(value)? })
            }).collect::<Result<Vec<_>>>()?;
            let committed: i64 = db.query_row(
                "SELECT count(*) FROM session_metric_events WHERE session_id=?1 AND kind='turn.committed'",
                [session_id], |r| r.get(0),
            )?;
            let total: i64 = db.query_row(
                "SELECT count(*) FROM session_turns WHERE session_id=?1",
                [session_id], |r| r.get(0),
            )?;
            Ok(EventPage {
                next_id: events.last().map_or(after, |item| item.id),
                events,
                has_more,
                complete_from_start: committed == total,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TurnActivity, TurnMetadata};

    #[test]
    fn committed_metrics_are_paged_and_legacy_totals_remain_queryable() {
        let root =
            std::env::temp_dir().join(format!("beale-metrics-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        let session = SessionRow {
            id: uuid::Uuid::new_v4().to_string(),
            workspace_id: uuid::Uuid::new_v4().to_string(),
            title: "Example session".into(),
            created_at_ms: 1_000,
            last_message_at_ms: 2_000,
            agent_name: String::new(),
        };
        let turn = TurnRow {
            number: 1,
            provider: 1,
            method: 2,
            model: "model-example".into(),
            prompt: "Inspect synthetic fixtures".into(),
            answer: "Example result".into(),
            duration_ms: 400,
            internal_prompt: false,
        };
        let tools = [ToolCallRow {
            id: uuid::Uuid::new_v4().to_string(),
            turn_number: 1,
            ordinal: 0,
            name: "example_tool".into(),
            summary: "Example call".into(),
            arguments: "{}".into(),
            output: "Example error".into(),
            is_error: true,
            agent_role: "main".into(),
            created_at_ms: 1_600,
        }];
        let models = [ModelUsageRow {
            agent_id: "agent-example".into(),
            role: "main".into(),
            provider: 1,
            method: 2,
            model: "model-example".into(),
            input_tokens: Some(10),
            output_tokens: Some(4),
            cache_read_tokens: None,
            work_elapsed_ms: Some(200),
            duration_ms: 120,
            observed_at_ms: 1_400,
        }];
        let children = [
            ChildTurnRow {
                agent_id: "child-example".into(),
                role: "worker".into(),
                task: "Inspect synthetic fixture".into(),
                result: "Example report".into(),
                is_error: false,
                status: "completed".into(),
                messages_json: "[]".into(),
                reasoning_json: "[]".into(),
                completed_at_ms: 1_800,
            },
            ChildTurnRow {
                agent_id: "child-cancelled-example".into(),
                role: "worker".into(),
                task: "Inspect another synthetic fixture".into(),
                result: String::new(),
                is_error: false,
                status: "cancelled".into(),
                messages_json: "[]".into(),
                reasoning_json: "[]".into(),
                completed_at_ms: 1_850,
            },
        ];
        db.append_turn_with_metadata(
            &session,
            &turn,
            true,
            TurnActivity {
                tools: &tools,
                reasoning: &[],
                commentary: &[],
            },
            None,
            TurnMetadata {
                model_usage: Some(&models),
                child_turns: &children,
                ..Default::default()
            },
        )
        .unwrap();
        let totals = db.session_metric_totals(&session.id).unwrap();
        assert_eq!(totals.turns, 1);
        assert_eq!(totals.turn_duration_ms, 400);
        assert_eq!(totals.tool_errors, 1);
        assert_eq!(totals.model_duration_ms, 120);
        assert_eq!(totals.subagent_reports, 1);
        assert_eq!(totals.subagent_error_reports, 0);
        assert_eq!(totals.subagent_cancelled, 1);
        let first = db.session_metric_events(&session.id, 0, 2).unwrap();
        assert!(first.has_more && first.complete_from_start);
        assert_eq!(
            first
                .events
                .iter()
                .map(|event| event.kind.as_str())
                .collect::<Vec<_>>(),
            ["turn.committed", "turn.duration_ms"]
        );
        let second = db
            .session_metric_events(&session.id, first.next_id, 2)
            .unwrap();
        assert_eq!(second.events.len(), 2);
        let timeline = db.session_metric_events(&session.id, 0, 32).unwrap();
        assert!(
            timeline
                .events
                .iter()
                .any(|event| event.kind == "model.input_tokens" && event.value == 10)
        );
        assert!(
            timeline
                .events
                .iter()
                .any(|event| event.kind == "model.output_tokens" && event.value == 4)
        );
        assert!(
            timeline
                .events
                .iter()
                .any(|event| event.kind == "subagent.cancelled" && event.value == 1)
        );
        db.with_connection(|connection| {
            connection.execute(
                "DELETE FROM session_metric_events WHERE session_id=?1",
                [&session.id],
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(db.session_metric_totals(&session.id).unwrap(), totals);
        assert!(
            !db.session_metric_events(&session.id, 0, 2)
                .unwrap()
                .complete_from_start
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
