use super::*;
use beale_contracts::swarm::{
    BoardMessage, BoardPage, BoardPost, BoardRead, MAX_BOARD_MESSAGE_BYTES, MAX_BOARD_PAGE,
    board as board_contract,
};

pub(super) const MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_board_messages(
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id TEXT NOT NULL,
    from_agent_id TEXT NOT NULL,
    from_role TEXT NOT NULL,
    recipient_agent_id TEXT,
    reply_to_sequence INTEGER,
    operation_id TEXT NOT NULL,
    message TEXT NOT NULL,
    UNIQUE(run_id, from_agent_id, operation_id)
);
CREATE INDEX IF NOT EXISTS swarm_board_run_sequence ON swarm_board_messages(run_id, sequence);
";

impl Store {
    pub fn board_post(
        &self,
        run_id: &str,
        from_agent_id: &str,
        operation_id: &str,
        post: &BoardPost,
    ) -> Result<BoardMessage> {
        ensure!(identifier(operation_id), "invalid board operation identity");
        ensure!(
            text(&post.message, MAX_BOARD_MESSAGE_BYTES),
            "invalid board message"
        );
        if let Some(recipient) = &post.recipient_agent_id {
            ensure!(identifier(recipient), "invalid board recipient");
        }
        let reply_to = post.reply_to_sequence.map(i64::try_from).transpose()?;
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let run = read(&tx, run_id)?;
            let author = run.agent(from_agent_id).context("board author is outside Swarm")?;
            let previous: Option<(i64, Option<String>, Option<i64>, String)> = tx
                .query_row(
                    "SELECT sequence,recipient_agent_id,reply_to_sequence,message FROM swarm_board_messages WHERE run_id=?1 AND from_agent_id=?2 AND operation_id=?3",
                    params![run_id, from_agent_id, operation_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()?;
            if let Some((sequence, recipient, reply, message)) = previous {
                ensure!(
                    recipient == post.recipient_agent_id && reply == reply_to && message == post.message,
                    "board operation identity conflict"
                );
                return Ok(BoardMessage {
                    sequence: u64::try_from(sequence)?,
                    from_agent_id: from_agent_id.to_owned(),
                    from_role: author.role.clone(),
                    recipient_agent_id: recipient,
                    reply_to_sequence: reply.map(u64::try_from).transpose()?,
                    message,
                });
            }
            ensure!(
                !author.status.terminal() && !author.cancel_requested,
                "board author is no longer active"
            );
            if let Some(recipient) = &post.recipient_agent_id {
                ensure!(
                    run.agent(recipient)
                        .is_some_and(|agent| !agent.status.terminal() && !agent.cancel_requested),
                    "board recipient is unavailable"
                );
            }
            if let Some(sequence) = reply_to {
                let referenced: Option<(String, Option<String>)> = tx
                    .query_row(
                        "SELECT from_agent_id,recipient_agent_id FROM swarm_board_messages WHERE run_id=?1 AND sequence=?2",
                        params![run_id, sequence],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                ensure!(
                    referenced.is_some_and(|(sender, recipient)| {
                        match recipient {
                            None => true,
                            Some(recipient) if sender == from_agent_id => {
                                post.recipient_agent_id.as_deref() == Some(recipient.as_str())
                            }
                            Some(recipient) if recipient == from_agent_id => {
                                post.recipient_agent_id.as_deref() == Some(sender.as_str())
                            }
                            Some(_) => false,
                        }
                    }),
                    "board reply is unavailable"
                );
            }
            tx.execute(
                "INSERT INTO swarm_board_messages(run_id,from_agent_id,from_role,recipient_agent_id,reply_to_sequence,operation_id,message) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![run_id, from_agent_id, author.role, post.recipient_agent_id, reply_to, operation_id, post.message],
            )?;
            let sequence = u64::try_from(tx.last_insert_rowid())?;
            super::activity::record(&tx, run_id, beale_contracts::swarm::activity::Kind::Message, from_agent_id, post.recipient_agent_id.as_deref(), &post.message)?;
            tx.commit()?;
            Ok(BoardMessage {
                sequence,
                from_agent_id: from_agent_id.to_owned(),
                from_role: author.role.clone(),
                recipient_agent_id: post.recipient_agent_id.clone(),
                reply_to_sequence: post.reply_to_sequence,
                message: post.message.clone(),
            })
        })
    }

    pub fn board_read(
        &self,
        run_id: &str,
        agent_id: &str,
        read_request: &BoardRead,
    ) -> Result<BoardPage> {
        ensure!(
            (1..=MAX_BOARD_PAGE).contains(&read_request.limit),
            "invalid board page limit"
        );
        let after = i64::try_from(read_request.after_sequence)?;
        self.db.with_connection(|db| {
            let member: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM swarm_members WHERE run_id=?1 AND agent_id=?2)",
                params![run_id, agent_id],
                |row| row.get(0),
            )?;
            ensure!(member, "board reader is outside Swarm");
            let mut statement = db.prepare(
                "SELECT sequence,from_agent_id,from_role,recipient_agent_id,reply_to_sequence,message
                 FROM swarm_board_messages
                 WHERE run_id=?1 AND sequence>?2
                   AND (recipient_agent_id IS NULL OR recipient_agent_id=?3 OR from_agent_id=?3)
                 ORDER BY sequence LIMIT ?4",
            )?;
            let rows = statement.query_map(
                params![run_id, after, agent_id, i64::try_from(read_request.limit + 1)?],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?, row.get::<_, Option<i64>>(4)?,
                        row.get::<_, String>(5)?,
                    ))
                },
            )?.collect::<std::result::Result<Vec<_>, _>>()?;
            let has_more = rows.len() > read_request.limit;
            let messages = rows.into_iter().take(read_request.limit).map(|(sequence,from_agent_id,from_role,recipient_agent_id,reply_to_sequence,message)| {
                Ok(BoardMessage {
                    sequence: u64::try_from(sequence)?,
                    from_agent_id,
                    from_role,
                    recipient_agent_id,
                    reply_to_sequence: reply_to_sequence.map(u64::try_from).transpose()?,
                    message,
                })
            }).collect::<Result<Vec<_>>>()?;
            let next_sequence = messages.last().map_or(read_request.after_sequence, |message| message.sequence);
            Ok(BoardPage { messages, next_sequence, has_more })
        })
    }

    pub fn board_session_page(
        &self,
        request: &board_contract::Request,
    ) -> Result<board_contract::Response> {
        request.validate().map_err(anyhow::Error::msg)?;
        let descending = request.after_sequence.is_none();
        let cursor = request
            .before_sequence
            .or(request.after_sequence)
            .unwrap_or(0);
        let comparator = if request.before_sequence.is_some() {
            "<"
        } else if request.after_sequence.is_some() {
            ">"
        } else {
            ">="
        };
        let direction = if descending { "DESC" } else { "ASC" };
        let sql = format!(
            "SELECT m.sequence,m.run_id,m.from_agent_id,m.from_role,m.recipient_agent_id,m.reply_to_sequence,m.message
             FROM swarm_board_messages m JOIN swarm_runs r ON r.id=m.run_id
             WHERE r.workspace_id=?1 AND r.session_id=?2 AND m.sequence {comparator} ?3
             ORDER BY m.sequence {direction} LIMIT ?4"
        );
        self.db.with_connection(|db| {
            let mut statement = db.prepare(&sql)?;
            let rows = statement
                .query_map(
                    params![
                        request.workspace_id,
                        request.session_id,
                        i64::try_from(cursor)?,
                        i64::try_from(request.limit + 1)?
                    ],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, Option<String>>(4)?,
                            row.get::<_, Option<i64>>(5)?,
                            row.get::<_, String>(6)?,
                        ))
                    },
                )?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let has_more = rows.len() > request.limit;
            let mut entries = rows
                .into_iter()
                .take(request.limit)
                .map(
                    |(
                        sequence,
                        run_id,
                        from_agent_id,
                        from_role,
                        recipient_agent_id,
                        reply_to_sequence,
                        message,
                    )| {
                        Ok(board_contract::Entry {
                            run_id,
                            note: BoardMessage {
                                sequence: u64::try_from(sequence)?,
                                from_agent_id,
                                from_role,
                                recipient_agent_id,
                                reply_to_sequence: reply_to_sequence
                                    .map(u64::try_from)
                                    .transpose()?,
                                message,
                            },
                        })
                    },
                )
                .collect::<Result<Vec<_>>>()?;
            if descending {
                entries.reverse();
            }
            Ok(board_contract::Response {
                version: board_contract::VERSION,
                workspace_id: request.workspace_id.clone(),
                session_id: request.session_id.clone(),
                entries,
                has_more,
            })
        })
    }
}
