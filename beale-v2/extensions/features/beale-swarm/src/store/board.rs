use super::*;
use beale_contracts::swarm::{
    BoardMessage, BoardPage, BoardPost, BoardRead, MAX_BOARD_MESSAGE_BYTES, MAX_BOARD_PAGE,
    MessageChannel, MessagePriority, board as board_contract,
};
use beale_contracts::tool_error::ToolError;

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

struct PreviousMessage {
    priority: String,
    sequence: i64,
    recipient: Option<String>,
    reply: Option<i64>,
    message: String,
    old_channel: String,
    old_resource: Option<String>,
}

pub(super) const PRIORITY_MIGRATION: &str = "
ALTER TABLE swarm_board_messages ADD COLUMN priority TEXT NOT NULL DEFAULT 'standard' CHECK(priority IN ('standard','urgent'));
CREATE INDEX swarm_board_urgent ON swarm_board_messages(priority,sequence);
";

impl Store {
    pub fn board_cursor(&self) -> Result<u64> {
        self.db.with_connection(|db| {
            let sequence: i64 = db.query_row(
                "SELECT COALESCE(MAX(sequence),0) FROM swarm_board_messages",
                [],
                |row| row.get(0),
            )?;
            Ok(u64::try_from(sequence)?)
        })
    }

    /// Only newly posted urgent messages visible to this agent may interrupt a wait.
    pub fn urgent_after(
        &self,
        run_id: &str,
        agent_id: &str,
        resource_key: Option<&str>,
        after_sequence: u64,
    ) -> Result<Vec<beale_contracts::swarm::sleep::MessageDelivery>> {
        self.db.with_connection(|db| {
            let run=read(db,run_id)?;
            ensure!(run.agent(agent_id).is_some(),"message recipient is outside Swarm");
            let mut statement=db.prepare("SELECT m.channel,m.sequence,m.from_agent_id,m.from_role,m.recipient_agent_id,m.reply_to_sequence,m.message
                FROM swarm_board_messages m JOIN swarm_runs r ON r.id=m.run_id
                WHERE m.sequence>?1 AND m.priority='urgent' AND m.from_agent_id<>?2
                  AND (m.recipient_agent_id IS NULL OR m.recipient_agent_id=?2)
                  AND ((m.channel='session' AND r.session_id=?3 AND r.workspace_id=?4)
                    OR (m.channel='workspace' AND r.workspace_id=?4)
                    OR (m.channel='shout' AND m.resource_key=?5 AND m.posted_at_ms>=unixepoch('now')*1000-600000))
                ORDER BY m.sequence LIMIT 20")?;
            let rows=statement.query_map(params![i64::try_from(after_sequence)?,agent_id,run.session_id,run.workspace_id,resource_key],|row|Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?,row.get::<_,Option<String>>(4)?,row.get::<_,Option<i64>>(5)?,row.get::<_,String>(6)?)))?.collect::<std::result::Result<Vec<_>,_>>()?;
            rows.into_iter().map(|(channel,sequence,from_agent_id,from_role,recipient_agent_id,reply_to_sequence,message)|Ok(beale_contracts::swarm::sleep::MessageDelivery {
                channel:serde_json::from_value(serde_json::Value::String(channel))?,
                note:BoardMessage {priority:MessagePriority::Urgent,sequence:u64::try_from(sequence)?,from_agent_id,from_role,recipient_agent_id,reply_to_sequence:reply_to_sequence.map(u64::try_from).transpose()?,message}
            })).collect()
        })
    }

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
        ensure!(
            identifier(operation_id),
            ToolError::invalid("Invalid message operation identity.")
        );
        ensure!(
            text(&post.message, MAX_BOARD_MESSAGE_BYTES),
            ToolError::invalid(
                "Message must contain 1–4096 UTF-8 bytes. Shorten it or publish a report and send its verified reference."
            )
        );
        if let Some(recipient) = &post.recipient_agent_id {
            ensure!(
                identifier(recipient),
                ToolError::invalid(
                    "Invalid recipient ID. Copy the complete agent ID from swarm_status."
                )
            );
        }
        ensure!(
            channel == MessageChannel::Session
                || (post.recipient_agent_id.is_none() && post.reply_to_sequence.is_none()),
            ToolError::invalid(
                "Workspace and Shout messages must be broadcasts without a reply link. Use Session for a directed conversation."
            )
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
            let previous: Option<PreviousMessage> = tx
                .query_row(
                    "SELECT sequence,recipient_agent_id,reply_to_sequence,message,channel,resource_key,priority FROM swarm_board_messages WHERE run_id=?1 AND from_agent_id=?2 AND operation_id=?3",
                    params![run_id, from_agent_id, operation_id],
                    |row| Ok(PreviousMessage { sequence: row.get(0)?, recipient: row.get(1)?, reply: row.get(2)?, message: row.get(3)?, old_channel: row.get(4)?, old_resource: row.get(5)?, priority:row.get(6)? }),
                )
                .optional()?;
            if let Some(PreviousMessage { sequence, recipient, reply, message, old_channel, old_resource, priority }) = previous {
                ensure!(
                    recipient == post.recipient_agent_id && reply == reply_to && message == post.message
                        && old_channel == channel.key() && old_resource.as_deref() == resource_key && priority == post.priority.key(),
                    ToolError::conflict("Message operation identity conflict: the identity was reused with different content. The existing message remains unchanged.")
                );
                return Ok(BoardMessage {
                    priority: post.priority,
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
                ToolError::rejected("Message author is no longer active. No message was sent.")
            );
            if let Some(recipient) = &post.recipient_agent_id {
                ensure!(
                    run.agent(recipient)
                        .is_some_and(|agent| !agent.status.terminal() && !agent.cancel_requested),
                    ToolError::rejected("Message recipient is unknown, stopped, cancelled, or completed. No message was sent; inspect swarm_status before choosing an active recipient.")
                );
            }
            if let Some(sequence) = reply_to {
                let referenced: Option<(String, Option<String>)> = tx
                    .query_row(
                        "SELECT m.from_agent_id,m.recipient_agent_id FROM swarm_board_messages m JOIN swarm_runs r ON r.id=m.run_id WHERE r.workspace_id=?1 AND r.session_id=?2 AND m.channel='session' AND m.sequence=?3",
                        params![run.workspace_id, run.session_id, sequence],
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
                    ToolError::rejected("The reply is unavailable or outside this Session conversation. Read the referenced note and preserve its sender/recipient pair. Forwarding to another participant requires a new message without a reply link.")
                );
            }
            tx.execute(
                "INSERT INTO swarm_board_messages(run_id,from_agent_id,from_role,recipient_agent_id,reply_to_sequence,operation_id,message,channel,resource_key,posted_at_ms,priority) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,unixepoch('now')*1000,?10)",
                params![run_id, from_agent_id, author.role, post.recipient_agent_id, reply_to, operation_id, post.message, channel.key(), resource_key,post.priority.key()],
            )?;
            let sequence = u64::try_from(tx.last_insert_rowid())?;
            super::activity::record(&tx, run_id, beale_contracts::swarm::activity::Kind::Message, from_agent_id, post.recipient_agent_id.as_deref(), &post.message)?;
            tx.commit()?;
            Ok(BoardMessage {
                priority: post.priority,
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
                "SELECT m.sequence,m.from_agent_id,m.from_role,m.recipient_agent_id,m.reply_to_sequence,m.message,m.priority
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
                        row.get::<_, String>(6)?,
                    ))
                },
            )?.collect::<std::result::Result<Vec<_>, _>>()?;
            let has_more = rows.len() > read_request.limit;
            let mut messages = rows.into_iter().take(read_request.limit).map(|(sequence,from_agent_id,from_role,recipient_agent_id,reply_to_sequence,message,priority)| {
                Ok(BoardMessage {
                    priority:MessagePriority::from_key(&priority).context("invalid message priority")?,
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
                "SELECT sequence,from_agent_id,from_role,message,priority FROM swarm_board_messages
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
                        row.get::<_, String>(4)?,
                    ))
                })?
                .map(|entry| {
                    let (sequence, from_agent_id, from_role, message, priority) = entry?;
                    Ok(BoardMessage {
                        priority: MessagePriority::from_key(&priority)
                            .context("invalid message priority")?,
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
            "SELECT m.sequence,m.run_id,m.from_agent_id,m.from_role,m.recipient_agent_id,m.reply_to_sequence,m.message,m.priority,m.posted_at_ms
             FROM swarm_board_messages m JOIN swarm_runs r ON r.id=m.run_id
             WHERE r.workspace_id=?1 AND (?5='workspace' OR r.session_id=?2)
               AND m.channel=?5 AND m.sequence {comparator} ?3
               AND (?6 IS NULL OR (m.from_agent_id IN (SELECT value FROM json_each(?6)) AND m.recipient_agent_id IN (SELECT value FROM json_each(?7))) OR (m.from_agent_id IN (SELECT value FROM json_each(?7)) AND m.recipient_agent_id IN (SELECT value FROM json_each(?6))))
               AND (?8=0 OR m.recipient_agent_id IS NULL)
             ORDER BY m.sequence {direction} LIMIT ?4"
        );
        self.db.with_connection(|db| {
            let identity = if request.channel == MessageChannel::Session {
                super::SessionIdentity::read(db, &request.workspace_id, &request.session_id)?
            } else {
                super::SessionIdentity::default()
            };
            let participants = request
                .participants
                .as_ref()
                .map(|pair| -> Result<_> {
                    Ok([
                        serde_json::to_string(&identity.aliases(&pair[0]))?,
                        serde_json::to_string(&identity.aliases(&pair[1]))?,
                    ])
                })
                .transpose()?;
            let mut statement = db.prepare(&sql)?;
            let rows = statement
                .query_map(
                    params![
                        request.workspace_id,
                        request.session_id,
                        i64::try_from(cursor)?,
                        i64::try_from(request.limit + 1)?,
                        request.channel.key(),
                        participants.as_ref().map(|pair| pair[0].as_str()),
                        participants.as_ref().map(|pair| pair[1].as_str()),
                        request.broadcast_only,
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
                            row.get::<_, String>(7)?,
                            row.get::<_, i64>(8)?,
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
                        priority,
                        posted_at_ms,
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
                            posted_at_ms: u64::try_from(posted_at_ms)?,
                            run_id,
                            recipient_role,
                            note: BoardMessage {
                                priority: MessagePriority::from_key(&priority)
                                    .context("invalid message priority")?,
                                sequence: u64::try_from(sequence)?,
                                from_agent_id: identity
                                    .participant(&from_agent_id, request.participants.as_ref()),
                                from_role,
                                recipient_agent_id: recipient_agent_id.as_deref().map(
                                    |recipient| {
                                        identity
                                            .participant(recipient, request.participants.as_ref())
                                    },
                                ),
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

    pub fn session_conversations(
        &self,
        workspace_id: &str,
        session_id: &str,
    ) -> Result<(Vec<beale_contracts::swarm::execution::Conversation>, bool)> {
        self.db.with_connection(|db| {
            let identity = super::SessionIdentity::read(db, workspace_id, session_id)?;
            let mains = serde_json::to_string(identity.main_agents())?;
            let main = identity.main_agents().first();
            let mut query = db.prepare("WITH messages AS (SELECT
                CASE WHEN m.from_agent_id IN (SELECT value FROM json_each(?3)) THEN ?4 ELSE m.from_agent_id END AS sender,
                CASE WHEN m.recipient_agent_id IN (SELECT value FROM json_each(?3)) THEN ?4 ELSE m.recipient_agent_id END AS recipient,
                m.sequence
                FROM swarm_board_messages m JOIN swarm_runs r ON r.id=m.run_id
                WHERE r.workspace_id=?1 AND r.session_id=?2 AND m.channel='session'
                  AND m.recipient_agent_id IS NOT NULL)
                SELECT CASE WHEN sender < recipient THEN sender ELSE recipient END AS agent_a,
                CASE WHEN sender < recipient THEN recipient ELSE sender END AS agent_b,
                COUNT(*), MAX(sequence) FROM messages WHERE sender<>recipient
                GROUP BY agent_a,agent_b ORDER BY MAX(sequence) DESC LIMIT 8193")?;
            let rows = query.query_map(params![workspace_id,session_id,mains,main], |row| {
                Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,i64>(2)?,row.get::<_,i64>(3)?))
            })?.collect::<std::result::Result<Vec<_>,_>>()?;
            let truncated = rows.len() > 8192;
            let conversations = rows.into_iter().take(8192).map(|(agent_a,agent_b,count,last)| {
                Ok(beale_contracts::swarm::execution::Conversation {agent_a,agent_b,message_count:u64::try_from(count)?,last_sequence:u64::try_from(last)?})
            }).collect::<Result<Vec<_>>>()?;
            Ok((conversations,truncated))
        })
    }
}
