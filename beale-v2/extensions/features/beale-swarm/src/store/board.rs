use super::*;
use beale_contracts::swarm::{
    BoardMessage, BoardPage, BoardPost, BoardRead, MAX_BOARD_MESSAGE_BYTES, MAX_BOARD_PAGE,
    MessageChannel, board as board_contract,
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

pub(super) const CHANNEL_MIGRATION: &str = "
ALTER TABLE swarm_board_messages ADD COLUMN channel TEXT NOT NULL DEFAULT 'session';
ALTER TABLE swarm_board_messages ADD COLUMN resource_key TEXT;
ALTER TABLE swarm_board_messages ADD COLUMN posted_at_ms INTEGER NOT NULL DEFAULT 0;
CREATE INDEX IF NOT EXISTS swarm_board_channel_run ON swarm_board_messages(channel,run_id,sequence);
CREATE INDEX IF NOT EXISTS swarm_board_shout_resource ON swarm_board_messages(channel,resource_key,sequence);
";

impl Store {
    pub fn board_post(
        &self,
        run_id: &str,
        from_agent_id: &str,
        operation_id: &str,
        post: &BoardPost,
    ) -> Result<BoardMessage> {
        self.board_post_channel(
            run_id,
            from_agent_id,
            operation_id,
            MessageChannel::Session,
            None,
            post,
        )
    }

    pub fn board_post_channel(
        &self,
        run_id: &str,
        from_agent_id: &str,
        operation_id: &str,
        channel: MessageChannel,
        resource_key: Option<&str>,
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
        ensure!(
            channel == MessageChannel::Session
                || (post.recipient_agent_id.is_none() && post.reply_to_sequence.is_none()),
            "workspace and shout messages must be broadcast without a reply link"
        );
        ensure!(
            (channel == MessageChannel::Shout) == resource_key.is_some(),
            "invalid Shout resource"
        );
        let reply_to = post.reply_to_sequence.map(i64::try_from).transpose()?;
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let run = read(&tx, run_id)?;
            let author = run.agent(from_agent_id).context("board author is outside Swarm")?;
            let previous: Option<(i64, Option<String>, Option<i64>, String, String, Option<String>)> = tx
                .query_row(
                    "SELECT sequence,recipient_agent_id,reply_to_sequence,message,channel,resource_key FROM swarm_board_messages WHERE run_id=?1 AND from_agent_id=?2 AND operation_id=?3",
                    params![run_id, from_agent_id, operation_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
                )
                .optional()?;
            if let Some((sequence, recipient, reply, message, old_channel, old_resource)) = previous {
                ensure!(
                    recipient == post.recipient_agent_id && reply == reply_to && message == post.message
                        && old_channel == channel.key() && old_resource.as_deref() == resource_key,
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
                "INSERT INTO swarm_board_messages(run_id,from_agent_id,from_role,recipient_agent_id,reply_to_sequence,operation_id,message,channel,resource_key,posted_at_ms) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,unixepoch('now')*1000)",
                params![run_id, from_agent_id, author.role, post.recipient_agent_id, reply_to, operation_id, post.message, channel.key(), resource_key],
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
        self.board_read_channel(
            run_id,
            agent_id,
            MessageChannel::Session,
            None,
            read_request,
        )
    }

    pub fn board_read_channel(
        &self,
        run_id: &str,
        agent_id: &str,
        channel: MessageChannel,
        resource_key: Option<&str>,
        read_request: &BoardRead,
    ) -> Result<BoardPage> {
        ensure!(
            (1..=MAX_BOARD_PAGE).contains(&read_request.limit),
            "invalid board page limit"
        );
        ensure!(
            (channel == MessageChannel::Shout) == resource_key.is_some(),
            "invalid Shout resource"
        );
        let after = i64::try_from(read_request.after_sequence)?;
        self.db.with_connection(|db| {
            let run = read(db, run_id)?;
            ensure!(run.agent(agent_id).is_some(), "board reader is outside Swarm");
            let scope = match channel {
                MessageChannel::Workspace => run.workspace_id.as_str(),
                MessageChannel::Session => run.session_id.as_str(),
                MessageChannel::Shout => resource_key.context("Shout resource missing")?,
            };
            let scope_column = match channel {
                MessageChannel::Workspace => "r.workspace_id",
                MessageChannel::Session => "r.session_id",
                MessageChannel::Shout => "m.resource_key",
            };
            let latest = channel == MessageChannel::Shout && after == 0;
            let direction = if latest { "DESC" } else { "ASC" };
            let sql = format!(
                "SELECT m.sequence,m.from_agent_id,m.from_role,m.recipient_agent_id,m.reply_to_sequence,m.message
                 FROM swarm_board_messages m JOIN swarm_runs r ON r.id=m.run_id
                 WHERE m.channel=?1 AND {scope_column}=?2 AND m.sequence>?3
                   AND (m.channel!='shout' OR m.posted_at_ms>=unixepoch('now')*1000-600000)
                   AND (m.recipient_agent_id IS NULL OR m.recipient_agent_id=?4 OR m.from_agent_id=?4)
                 ORDER BY m.sequence {direction} LIMIT ?5"
            );
            let mut statement = db.prepare(&sql)?;
            let rows = statement.query_map(
                params![channel.key(), scope, after, agent_id, i64::try_from(read_request.limit + 1)?],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?, row.get::<_, Option<i64>>(4)?,
                        row.get::<_, String>(5)?,
                    ))
                },
            )?.collect::<std::result::Result<Vec<_>, _>>()?;
            let has_more = rows.len() > read_request.limit;
            let mut messages = rows.into_iter().take(read_request.limit).map(|(sequence,from_agent_id,from_role,recipient_agent_id,reply_to_sequence,message)| {
                Ok(BoardMessage {
                    sequence: u64::try_from(sequence)?,
                    from_agent_id,
                    from_role,
                    recipient_agent_id,
                    reply_to_sequence: reply_to_sequence.map(u64::try_from).transpose()?,
                    message,
                })
            }).collect::<Result<Vec<_>>>()?;
            if latest {
                messages.reverse();
            }
            let next_sequence = messages.last().map_or(read_request.after_sequence, |message| message.sequence);
            Ok(BoardPage { messages, next_sequence, has_more })
        })
    }

    pub fn recent_shouts(
        &self,
        resource_key: &str,
        recipient_agent_id: &str,
    ) -> Result<Vec<BoardMessage>> {
        ensure!(
            identifier(recipient_agent_id) && !resource_key.is_empty() && resource_key.len() <= 512,
            "invalid Shout recipient or resource"
        );
        self.db.with_connection(|db| {
            let mut statement = db.prepare(
                "SELECT sequence,from_agent_id,from_role,message FROM swarm_board_messages
                 WHERE channel='shout' AND resource_key=?1 AND from_agent_id<>?2
                   AND posted_at_ms>=unixepoch('now')*1000-600000
                 ORDER BY sequence DESC LIMIT 20",
            )?;
            let mut messages = statement
                .query_map(params![resource_key, recipient_agent_id], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                })?
                .map(|entry| {
                    let (sequence, from_agent_id, from_role, message) = entry?;
                    Ok(BoardMessage {
                        sequence: u64::try_from(sequence)?,
                        from_agent_id,
                        from_role,
                        recipient_agent_id: None,
                        reply_to_sequence: None,
                        message,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            messages.reverse();
            Ok(messages)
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
             WHERE r.workspace_id=?1 AND (?5='workspace' OR r.session_id=?2)
               AND m.channel=?5 AND m.sequence {comparator} ?3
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
                        i64::try_from(request.limit + 1)?,
                        request.channel.key()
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
                        let recipient_role = recipient_agent_id
                            .as_deref()
                            .map(|recipient| {
                                read(db, &run_id)?
                                    .agent(recipient)
                                    .map(|agent| agent.role.clone())
                                    .context("board recipient is missing from its run")
                            })
                            .transpose()?;
                        Ok(board_contract::Entry {
                            run_id,
                            recipient_role,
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
