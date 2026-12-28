use super::*;
use crate::flow::{Flow, Lineage};
use beale_contracts::swarm::{
    BoardPost, BoardRead, MAX_BOARD_MESSAGE_BYTES, MAX_BOARD_PAGE, activity as activity_contract,
    board,
};
use std::sync::Arc;

#[test]
fn migration_restores_cancelled_child_status_from_saved_run() {
    let path = std::env::temp_dir().join(format!("beale-swarm-example-{}", Uuid::new_v4()));
    let _cleanup = Cleanup(path.clone());
    let db = HostDatabase::open(&path).unwrap();
    db.migrate_schema(crate::FEATURE_ID, &MIGRATIONS[..16])
        .unwrap();
    db.with_connection(|connection| {
        connection.execute_batch(
            "INSERT INTO workspaces(id,name,directory,ordinal) VALUES('workspace-example','Example','example-directory',0);
             INSERT INTO sessions(id,workspace_id,title,created_at_ms) VALUES('session-example','workspace-example','Example',1);
             INSERT INTO session_turns(session_id,number,provider,method,model,prompt,answer) VALUES('session-example',1,1,1,'model-example','Example','Example');
             INSERT INTO session_child_turns(session_id,parent_turn,agent_id,role,task,result,is_error,messages_json,reasoning_json,completed_at_ms)
             VALUES('session-example',1,'child-example','worker','Example task','',1,'[]','[]',2);
             INSERT INTO swarm_runs(id,workspace_id,session_id,document,initial,host_config)
             VALUES('run-example','workspace-example','session-example',
               '{\"agents\":[{\"id\":\"child-example\",\"status\":\"cancelled\"}]}','{}','{}');",
        )?;
        Ok(())
    })
    .unwrap();
    migrate(&db).unwrap();
    migrate(&db).unwrap();
    let child = db.session_children("session-example").unwrap();
    assert_eq!(child.len(), 1);
    assert_eq!(child[0].status, "cancelled");
    assert!(!child[0].is_error);
}

struct Fixture {
    path: std::path::PathBuf,
    store: Store,
    _cleanup: Cleanup,
}

#[test]
fn operator_conversations_filter_both_directions_before_pagination_and_separate_broadcasts() {
    let fixture = Fixture::new();
    fixture.running("root-example");
    let child = fixture.child("root-example", "child-conversation-example");
    let other = fixture.child("root-example", "other-conversation-example");
    let post = |sender: &str, recipient: Option<&str>, operation: &str, channel| {
        fixture
            .store
            .board_post_channel(
                "run-example",
                sender,
                operation,
                channel,
                None,
                &BoardPost {
                    priority: Default::default(),
                    message: "Synthetic coordination".into(),
                    recipient_agent_id: recipient.map(str::to_owned),
                    reply_to_sequence: None,
                },
            )
            .unwrap()
    };
    let first = post(
        "root-example",
        Some(&child.id),
        "pair-first-example",
        MessageChannel::Session,
    );
    let second = post(
        &child.id,
        Some("root-example"),
        "pair-second-example",
        MessageChannel::Session,
    );
    for index in 0..60 {
        post(
            "root-example",
            Some(&other.id),
            &format!("other-message-example-{index}"),
            MessageChannel::Session,
        );
    }
    let broadcast = post(
        "root-example",
        None,
        "broadcast-example",
        MessageChannel::Session,
    );
    post(
        "root-example",
        None,
        "workspace-lesson-example",
        MessageChannel::Workspace,
    );
    let mut request = board::Request {
        participants: Some(["root-example".into(), child.id.clone()]),
        broadcast_only: false,
        version: board::VERSION,
        workspace_id: "workspace-example".into(),
        session_id: "session-example".into(),
        channel: MessageChannel::Session,
        before_sequence: None,
        after_sequence: None,
        limit: 1,
    };
    let page = fixture.store.board_session_page(&request).unwrap();
    page.validate(&request).unwrap();
    assert_eq!(page.entries[0].note.sequence, second.sequence);
    assert!(page.has_more);
    assert!(page.entries[0].posted_at_ms > 0);
    request.before_sequence = Some(second.sequence);
    let older = fixture.store.board_session_page(&request).unwrap();
    assert_eq!(older.entries[0].note.sequence, first.sequence);
    request.before_sequence = None;
    request.after_sequence = Some(first.sequence);
    assert_eq!(
        fixture.store.board_session_page(&request).unwrap().entries[0]
            .note
            .sequence,
        second.sequence
    );
    request.participants = None;
    request.after_sequence = None;
    request.broadcast_only = true;
    let broadcasts = fixture.store.board_session_page(&request).unwrap();
    assert_eq!(broadcasts.entries.len(), 1);
    assert_eq!(broadcasts.entries[0].note.sequence, broadcast.sequence);
    let (conversations, truncated) = fixture
        .store
        .session_conversations("workspace-example", "session-example")
        .unwrap();
    assert!(!truncated);
    assert_eq!(conversations.len(), 2);
    assert!(
        conversations
            .iter()
            .any(|conversation| conversation.message_count == 2
                && conversation.last_sequence == second.sequence)
    );
    assert!(
        fixture
            .store
            .session_conversations("workspace-other-example", "session-example")
            .unwrap()
            .0
            .is_empty()
    );
}
struct Cleanup(std::path::PathBuf);
#[test]
fn session_main_identity_combines_turn_conversations_before_paging_without_rewriting_runs() {
    let fixture = Fixture::new();
    let template = fixture.store.get("run-example").unwrap();
    let coordinator = "coordinator-example";
    let roots = ["root-example", "main-middle-example", "main-latest-example"];
    let mut sequences = Vec::new();
    for (index, root_id) in roots.iter().enumerate() {
        let mut run = template.clone();
        run.id = if index == 0 {
            "run-example".into()
        } else {
            format!("run-turn-example-{index}")
        };
        run.root_agent_id = (*root_id).into();
        run.agents[0].id = (*root_id).into();
        run.agents[0].assignment_id = format!("assignment-turn-example-{index}");
        run.agents[0].role = "main".into();
        run.agents[0].status = AgentStatus::Running;
        let mut peer = run.agents[0].clone();
        peer.id = coordinator.into();
        peer.assignment_id = format!("assignment-coordinator-example-{index}");
        peer.role = "orchestrator".into();
        peer.parent_id = Some((*root_id).into());
        run.agents.push(peer);
        fixture.store.db.with_connection(|db| {
            let encoded = serde_json::to_string(&run)?;
            db.execute("INSERT INTO swarm_runs(id,workspace_id,session_id,document,initial,host_config) VALUES(?1,?2,?3,?4,?4,'{}') ON CONFLICT(id) DO UPDATE SET document=excluded.document,initial=excluded.initial", params![run.id, run.workspace_id, run.session_id, encoded])?;
            Ok(())
        }).unwrap();
        for (sender, recipient) in [(*root_id, coordinator), (coordinator, *root_id)] {
            let note = fixture
                .store
                .board_post(
                    &run.id,
                    sender,
                    "message-example",
                    &BoardPost {
                        priority: Default::default(),
                        message: "Synthetic turn coordination".into(),
                        recipient_agent_id: Some(recipient.into()),
                        reply_to_sequence: None,
                    },
                )
                .unwrap();
            assert_eq!(note.from_agent_id, sender);
            sequences.push(note.sequence);
        }
        assert_eq!(fixture.store.get(&run.id).unwrap().root_agent_id, *root_id);
    }
    let (conversations, truncated) = fixture
        .store
        .session_conversations("workspace-example", "session-example")
        .unwrap();
    assert!(!truncated);
    assert_eq!(conversations.len(), 1);
    assert_eq!(conversations[0].message_count, 6);
    assert_eq!(conversations[0].last_sequence, sequences[5]);
    assert_eq!(
        [
            conversations[0].agent_a.as_str(),
            conversations[0].agent_b.as_str()
        ],
        [coordinator, roots[0]]
    );
    let mut request = board::Request {
        participants: Some([roots[0].into(), coordinator.into()]),
        broadcast_only: false,
        version: board::VERSION,
        workspace_id: "workspace-example".into(),
        session_id: "session-example".into(),
        channel: MessageChannel::Session,
        before_sequence: None,
        after_sequence: None,
        limit: 2,
    };
    let mut collected = Vec::new();
    loop {
        let page = fixture.store.board_session_page(&request).unwrap();
        page.validate(&request).unwrap();
        collected.extend(page.entries.iter().map(|entry| entry.note.sequence));
        if !page.has_more {
            break;
        }
        request.before_sequence = Some(page.entries[0].note.sequence);
    }
    collected.sort();
    assert_eq!(collected, sequences);
    request.before_sequence = None;
    request.after_sequence = Some(sequences[3]);
    let latest = fixture.store.board_session_page(&request).unwrap();
    latest.validate(&request).unwrap();
    assert_eq!(
        latest
            .entries
            .iter()
            .map(|entry| entry.note.sequence)
            .collect::<Vec<_>>(),
        sequences[4..]
    );
    // A client holding the old root ID still receives an exact, valid pair page.
    request.participants = Some([roots[2].into(), coordinator.into()]);
    let historical = fixture.store.board_session_page(&request).unwrap();
    historical.validate(&request).unwrap();
    assert_eq!(historical.entries[0].note.from_agent_id, roots[2]);
    request.workspace_id = "workspace-other-example".into();
    assert!(
        fixture
            .store
            .board_session_page(&request)
            .unwrap()
            .entries
            .is_empty()
    );
    let raw = fixture
        .store
        .board_read(
            "run-turn-example-2",
            coordinator,
            &BoardRead {
                after_sequence: sequences[3],
                limit: 20,
            },
        )
        .unwrap();
    assert!(
        raw.messages
            .iter()
            .any(|message| message.sequence == sequences[4] && message.from_agent_id == roots[2])
    );
    let workspace_note = fixture
        .store
        .board_post_channel(
            "run-turn-example-2",
            roots[2],
            "workspace-note-example",
            MessageChannel::Workspace,
            None,
            &BoardPost {
                priority: Default::default(),
                message: "Synthetic reusable note".into(),
                recipient_agent_id: None,
                reply_to_sequence: None,
            },
        )
        .unwrap();
    request.workspace_id = "workspace-example".into();
    request.participants = None;
    request.channel = MessageChannel::Workspace;
    request.after_sequence = None;
    request.broadcast_only = true;
    let workspace = fixture.store.board_session_page(&request).unwrap();
    workspace.validate(&request).unwrap();
    assert_eq!(workspace.entries.len(), 1);
    assert_eq!(workspace.entries[0].note.from_agent_id, roots[2]);
    assert_eq!(workspace.entries[0].note.sequence, workspace_note.sequence);
}
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("beale-swarm-example-{}", Uuid::new_v4()));
        let store = Store::open(HostDatabase::open(&path).unwrap(), Registry::default()).unwrap();
        let run = Run {
            schema_version: SCHEMA_VERSION,
            id: "run-example".into(),
            workspace_id: "workspace-example".into(),
            session_id: "session-example".into(),
            flow: FlowId::lineage(),
            revision: 0,
            root_agent_id: "root-example".into(),
            agents: vec![Agent {
                purpose: beale_contracts::runner::Purpose::Discovery,
                allow_subdelegation: true,
                id: "root-example".into(),
                assignment_id: "assignment-example".into(),
                parent_id: None,
                role: "lead".into(),
                task: "Example root task".into(),
                status: AgentStatus::Queued,
                cancel_requested: false,
                outcome: None,
            }],
        };
        store
            .start(
                run,
                &serde_json::json!({"private_profile":"example-profile"}),
            )
            .unwrap();
        Self {
            _cleanup: Cleanup(path.clone()),
            path,
            store,
        }
    }
    fn running(&self, id: &str) {
        self.store.plan("run-example").unwrap();
        self.store.observe("run-example", id, None, false).unwrap();
    }
    fn child(&self, parent: &str, op: &str) -> Agent {
        self.store
            .delegate(
                "run-example",
                parent,
                op,
                &Delegate {
                    purpose: beale_contracts::runner::Purpose::Discovery,
                    allow_subdelegation: true,
                    role: "worker".into(),
                    task: "Independent example task".into(),
                },
            )
            .unwrap()
    }
    fn finish(&self, id: &str) {
        self.store
            .observe(
                "run-example",
                id,
                Some(Outcome {
                    ending: Ending::Answer,
                    answer: "Synthetic result".into(),
                }),
                false,
            )
            .unwrap();
    }
}

#[test]
fn operator_activity_records_coordination_once_and_scopes_pages() {
    let fixture = Fixture::new();
    fixture.running("root-example");
    let child = fixture.child("root-example", "delegate-example");
    fixture
        .store
        .delegate(
            "run-example",
            "root-example",
            "delegate-example",
            &Delegate {
                purpose: beale_contracts::runner::Purpose::Discovery,
                allow_subdelegation: true,
                role: "worker".into(),
                task: "Independent example task".into(),
            },
        )
        .unwrap();
    fixture
        .store
        .board_post(
            "run-example",
            "root-example",
            "message-example",
            &BoardPost {
                priority: Default::default(),
                message: "Coordinate the example review".into(),
                recipient_agent_id: Some(child.id.clone()),
                reply_to_sequence: None,
            },
        )
        .unwrap();
    fixture
        .store
        .cancel("run-example", "root-example", &child.id)
        .unwrap();
    fixture
        .store
        .cancel("run-example", "root-example", &child.id)
        .unwrap();
    let mut request = activity_contract::Request {
        version: activity_contract::VERSION,
        workspace_id: "workspace-example".into(),
        session_id: "session-example".into(),
        after_sequence: None,
        limit: 2,
    };
    let latest = fixture.store.activity_session_page(&request).unwrap();
    latest.validate(&request).unwrap();
    assert_eq!(latest.entries.len(), 2);
    assert!(latest.has_more);
    assert_eq!(latest.entries[0].kind, activity::Kind::Message);
    assert_eq!(
        latest.entries[1].kind,
        activity::Kind::CancellationRequested
    );
    request.after_sequence = Some(latest.entries[0].sequence);
    let newer = fixture.store.activity_session_page(&request).unwrap();
    assert_eq!(newer.entries.len(), 1);
    assert_eq!(newer.entries[0].kind, activity::Kind::CancellationRequested);
    request.session_id = "session-other".into();
    assert!(
        fixture
            .store
            .activity_session_page(&request)
            .unwrap()
            .entries
            .is_empty()
    );
}

#[test]
fn board_messages_are_run_scoped_private_paged_and_idempotent() {
    let fixture = Fixture::new();
    fixture.running("root-example");
    let alice = fixture.child("root-example", "delegate-alice-example");
    let bob = fixture.child("root-example", "delegate-bob-example");
    let public = BoardPost {
        priority: Default::default(),
        message: "Review the shared example boundary".into(),
        recipient_agent_id: None,
        reply_to_sequence: None,
    };
    let first = fixture
        .store
        .board_post(
            "run-example",
            "root-example",
            "board-public-example",
            &public,
        )
        .unwrap();
    assert_eq!(first.sequence, 1);
    assert_eq!(first.from_role, "lead");
    for invalid in [
        BoardPost {
            priority: Default::default(),
            message: String::new(),
            recipient_agent_id: None,
            reply_to_sequence: None,
        },
        BoardPost {
            priority: Default::default(),
            message: "x".repeat(MAX_BOARD_MESSAGE_BYTES + 1),
            recipient_agent_id: None,
            reply_to_sequence: None,
        },
        BoardPost {
            priority: Default::default(),
            message: "Example".into(),
            recipient_agent_id: Some("outside-example".into()),
            reply_to_sequence: None,
        },
    ] {
        assert!(
            fixture
                .store
                .board_post(
                    "run-example",
                    "root-example",
                    "board-invalid-example",
                    &invalid
                )
                .is_err()
        );
    }
    assert_eq!(
        fixture
            .store
            .board_post(
                "run-example",
                "root-example",
                "board-public-example",
                &public
            )
            .unwrap(),
        first
    );
    let direct = BoardPost {
        priority: Default::default(),
        message: "Please inspect the example parser".into(),
        recipient_agent_id: Some(alice.id.clone()),
        reply_to_sequence: Some(first.sequence),
    };
    let second = fixture
        .store
        .board_post(
            "run-example",
            "root-example",
            "board-direct-example",
            &direct,
        )
        .unwrap();
    assert_eq!(second.sequence, 2);
    assert!(
        fixture
            .store
            .board_post(
                "run-example",
                "root-example",
                "board-public-reply-example",
                &BoardPost {
                    priority: Default::default(),
                    message: "A public summary cannot link a private message".into(),
                    recipient_agent_id: None,
                    reply_to_sequence: Some(second.sequence),
                }
            )
            .is_err()
    );
    assert!(
        fixture
            .store
            .board_post(
                "run-example",
                "root-example",
                "board-direct-example",
                &public
            )
            .unwrap_err()
            .to_string()
            .contains("identity conflict")
    );
    assert!(
        fixture
            .store
            .board_post(
                "run-example",
                &bob.id,
                "board-hidden-reply-example",
                &BoardPost {
                    priority: Default::default(),
                    message: "I cannot see that message".into(),
                    recipient_agent_id: None,
                    reply_to_sequence: Some(second.sequence),
                }
            )
            .unwrap_err()
            .to_string()
            .contains("reply is unavailable")
    );
    let third = fixture
        .store
        .board_post(
            "run-example",
            &alice.id,
            "board-reply-example",
            &BoardPost {
                priority: Default::default(),
                message: "I am checking the example parser".into(),
                recipient_agent_id: Some("root-example".into()),
                reply_to_sequence: Some(second.sequence),
            },
        )
        .unwrap();
    assert_eq!(third.sequence, 3);
    let page = |agent_id: &str, after_sequence, limit| {
        fixture
            .store
            .board_read(
                "run-example",
                agent_id,
                &BoardRead {
                    after_sequence,
                    limit,
                },
            )
            .unwrap()
    };
    let alice_first = page(&alice.id, 0, 1);
    assert_eq!(alice_first.messages, vec![first.clone()]);
    assert_eq!(alice_first.next_sequence, 1);
    assert!(alice_first.has_more);
    assert_eq!(
        page(&alice.id, 1, 2).messages,
        vec![second.clone(), third.clone()]
    );
    assert_eq!(page(&bob.id, 0, 50).messages, vec![first.clone()]);
    assert_eq!(
        page("root-example", 0, 50).messages,
        vec![first, second, third]
    );
    assert!(
        fixture
            .store
            .board_read(
                "run-example",
                "outside-example",
                &BoardRead {
                    after_sequence: 0,
                    limit: 1
                }
            )
            .is_err()
    );
    assert!(
        fixture
            .store
            .board_post(
                "run-example",
                "outside-example",
                "outside-post-example",
                &public
            )
            .is_err()
    );
    assert!(
        fixture
            .store
            .board_read(
                "run-example",
                &alice.id,
                &BoardRead {
                    after_sequence: 0,
                    limit: MAX_BOARD_PAGE + 1
                }
            )
            .is_err()
    );
    let reopened = Store::open(
        HostDatabase::open(&fixture.path).unwrap(),
        Registry::default(),
    )
    .unwrap();
    assert_eq!(
        reopened
            .board_read(
                "run-example",
                &alice.id,
                &BoardRead {
                    after_sequence: 0,
                    limit: 50
                }
            )
            .unwrap()
            .messages
            .len(),
        3
    );
}

#[test]
fn urgent_delivery_respects_recipients_channels_and_sleep_cursors() {
    let fixture = Fixture::new();
    fixture.running("root-example");
    let alice = fixture.child("root-example", "alice-example");
    let bob = fixture.child("root-example", "bob-example");
    let after = fixture.store.board_cursor().unwrap();
    let mut post = BoardPost {
        priority: MessagePriority::Standard,
        message: "Synthetic priority notice".into(),
        recipient_agent_id: Some(alice.id.clone()),
        reply_to_sequence: None,
    };
    fixture
        .store
        .board_post("run-example", "root-example", "standard-example", &post)
        .unwrap();
    assert!(
        fixture
            .store
            .urgent_after("run-example", &alice.id, None, after)
            .unwrap()
            .is_empty()
    );
    post.priority = MessagePriority::Urgent;
    let urgent = fixture
        .store
        .board_post("run-example", "root-example", "urgent-example", &post)
        .unwrap();
    assert_eq!(urgent.priority, MessagePriority::Urgent);
    assert_eq!(
        fixture
            .store
            .board_post("run-example", "root-example", "urgent-example", &post)
            .unwrap(),
        urgent
    );
    post.priority = MessagePriority::Standard;
    assert!(
        fixture
            .store
            .board_post("run-example", "root-example", "urgent-example", &post)
            .is_err()
    );
    let delivery = fixture
        .store
        .urgent_after("run-example", &alice.id, None, after)
        .unwrap();
    assert_eq!(delivery.len(), 1);
    assert_eq!(delivery[0].note, urgent);
    assert!(
        fixture
            .store
            .urgent_after("run-example", &bob.id, None, after)
            .unwrap()
            .is_empty()
    );
    assert!(
        fixture
            .store
            .urgent_after("run-example", "root-example", None, after)
            .unwrap()
            .is_empty()
    );
    assert!(
        fixture
            .store
            .urgent_after("run-example", &alice.id, None, urgent.sequence)
            .unwrap()
            .is_empty()
    );
    post.priority = MessagePriority::Urgent;
    post.recipient_agent_id = None;
    fixture
        .store
        .board_post("run-example", "root-example", "broadcast-example", &post)
        .unwrap();
    assert_eq!(
        fixture
            .store
            .urgent_after("run-example", &bob.id, None, after)
            .unwrap()
            .len(),
        1
    );
    fixture
        .store
        .board_post_channel(
            "run-example",
            "root-example",
            "shout-example",
            MessageChannel::Shout,
            Some("resource-example"),
            &post,
        )
        .unwrap();
    let cursor = urgent.sequence + 1;
    assert!(
        fixture
            .store
            .urgent_after(
                "run-example",
                &alice.id,
                Some("other-resource-example"),
                cursor
            )
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        fixture
            .store
            .urgent_after("run-example", &alice.id, Some("resource-example"), cursor)
            .unwrap()[0]
            .channel,
        MessageChannel::Shout
    );
    let page = fixture
        .store
        .board_read(
            "run-example",
            &alice.id,
            &BoardRead {
                after_sequence: 0,
                limit: 10,
            },
        )
        .unwrap();
    assert_eq!(page.messages[0].priority, MessagePriority::Standard);
    assert_eq!(page.messages[1].priority, MessagePriority::Urgent);
}

#[test]
fn priority_migration_preserves_existing_messages_as_standard() {
    let root = std::env::temp_dir().join(format!("beale-priority-example-{}", Uuid::new_v4()));
    let _cleanup = Cleanup(root.clone());
    let db = HostDatabase::open(&root).unwrap();
    db.migrate_schema(crate::FEATURE_ID, &MIGRATIONS[..21])
        .unwrap();
    db.with_connection(|db| {db.execute("INSERT INTO swarm_board_messages(run_id,from_agent_id,from_role,operation_id,message) VALUES('run-example','agent-example','worker','operation-example','Synthetic older message')",[])?;Ok(())}).unwrap();
    migrate(&db).unwrap();
    migrate(&db).unwrap();
    let row: (String, String) = db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT priority,message FROM swarm_board_messages",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(row, ("standard".into(), "Synthetic older message".into()));
}

#[test]
fn message_channels_follow_workspace_session_and_resource_boundaries() {
    let fixture = Fixture::new();
    let original = fixture.store.get("run-example").unwrap();
    for (run_id, session_id, workspace_id) in [
        (
            "run-same-session-example",
            "session-example",
            "workspace-example",
        ),
        (
            "run-next-session-example",
            "session-next-example",
            "workspace-example",
        ),
        (
            "run-other-workspace-example",
            "session-other-example",
            "workspace-other-example",
        ),
    ] {
        let mut run = original.clone();
        run.id = run_id.into();
        run.session_id = session_id.into();
        run.workspace_id = workspace_id.into();
        run.revision = 0;
        run.root_agent_id = format!("root-{run_id}");
        run.agents[0].id = run.root_agent_id.clone();
        run.agents[0].assignment_id = format!("assignment-{run_id}");
        fixture.store.start(run, &serde_json::json!({})).unwrap();
    }
    fixture.running("root-example");
    let post = BoardPost {
        priority: MessagePriority::Urgent,
        message: "Synthetic coordination note".into(),
        recipient_agent_id: None,
        reply_to_sequence: None,
    };
    for channel in [
        MessageChannel::Workspace,
        MessageChannel::Session,
        MessageChannel::Shout,
    ] {
        fixture
            .store
            .board_post_channel(
                "run-example",
                "root-example",
                channel.key(),
                channel,
                (channel == MessageChannel::Shout).then_some("vm-example"),
                &post,
            )
            .unwrap();
    }
    let read = BoardRead {
        after_sequence: 0,
        limit: 10,
    };
    assert_eq!(
        fixture
            .store
            .urgent_after(
                "run-same-session-example",
                "root-run-same-session-example",
                Some("vm-example"),
                0
            )
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        fixture
            .store
            .urgent_after(
                "run-next-session-example",
                "root-run-next-session-example",
                Some("vm-example"),
                0
            )
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        fixture
            .store
            .urgent_after(
                "run-other-workspace-example",
                "root-run-other-workspace-example",
                Some("vm-example"),
                0
            )
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        fixture
            .store
            .urgent_after(
                "run-other-workspace-example",
                "root-run-other-workspace-example",
                Some("vm-other-example"),
                0
            )
            .unwrap()
            .len(),
        0
    );
    let page = |run: &str, channel, resource| {
        fixture
            .store
            .board_read_channel(run, &format!("root-{run}"), channel, resource, &read)
            .unwrap()
            .messages
            .len()
    };
    assert_eq!(
        fixture
            .store
            .board_read_channel(
                "run-example",
                "root-example",
                MessageChannel::Workspace,
                None,
                &read
            )
            .unwrap()
            .messages
            .len(),
        1
    );
    assert_eq!(
        page("run-same-session-example", MessageChannel::Workspace, None),
        1
    );
    assert_eq!(
        page("run-next-session-example", MessageChannel::Workspace, None),
        1
    );
    assert_eq!(
        page(
            "run-other-workspace-example",
            MessageChannel::Workspace,
            None
        ),
        0
    );
    assert_eq!(
        page("run-same-session-example", MessageChannel::Session, None),
        1
    );
    assert_eq!(
        page("run-next-session-example", MessageChannel::Session, None),
        0
    );
    assert_eq!(
        page(
            "run-same-session-example",
            MessageChannel::Shout,
            Some("vm-example")
        ),
        1
    );
    assert_eq!(
        page(
            "run-other-workspace-example",
            MessageChannel::Shout,
            Some("vm-example")
        ),
        1
    );
    assert_eq!(
        page(
            "run-same-session-example",
            MessageChannel::Shout,
            Some("vm-other-example")
        ),
        0
    );
    assert!(
        fixture
            .store
            .board_post_channel(
                "run-example",
                "root-example",
                "invalid-workspace-example",
                MessageChannel::Workspace,
                None,
                &BoardPost {
                    priority: Default::default(),
                    recipient_agent_id: Some("root-example".into()),
                    ..post
                }
            )
            .is_err()
    );
}

#[test]
fn session_replies_cross_runs_but_preserve_pair_channel_and_workspace_boundaries() {
    use beale_contracts::tool_error::{ToolError, ToolErrorCode};
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "thread-child-example");
    let initial = f
        .store
        .board_post(
            "run-example",
            "root-example",
            "thread-original-example",
            &BoardPost {
                priority: Default::default(),
                message: "Synthetic public question".into(),
                recipient_agent_id: None,
                reply_to_sequence: None,
            },
        )
        .unwrap();
    let private = f
        .store
        .board_post(
            "run-example",
            "root-example",
            "thread-private-example",
            &BoardPost {
                recipient_agent_id: Some(child.id),
                ..BoardPost {
                    priority: Default::default(),
                    message: "Synthetic private question".into(),
                    recipient_agent_id: None,
                    reply_to_sequence: None,
                }
            },
        )
        .unwrap();
    let template = f.store.get("run-example").unwrap();
    let next_run = |id: &str, workspace: &str, session: &str| {
        let mut next = template.clone();
        next.id = id.into();
        next.workspace_id = workspace.into();
        next.session_id = session.into();
        next.revision = 0;
        next.agents.truncate(1);
        next.root_agent_id = format!("{id}-root");
        next.agents[0].id = next.root_agent_id.clone();
        next.agents[0].assignment_id = format!("{id}-assignment");
        next.agents[0].status = AgentStatus::Queued;
        let author = next.root_agent_id.clone();
        f.store
            .start(
                next,
                &serde_json::json!({"private_profile":"example-profile"}),
            )
            .unwrap();
        author
    };
    let author = next_run(
        "thread-next-example",
        "workspace-example",
        "session-example",
    );
    let reply = BoardPost {
        priority: Default::default(),
        message: "Synthetic reply".into(),
        recipient_agent_id: None,
        reply_to_sequence: Some(initial.sequence),
    };
    let posted = f
        .store
        .board_post(
            "thread-next-example",
            &author,
            "thread-reply-example",
            &reply,
        )
        .unwrap();
    assert_eq!(posted.reply_to_sequence, Some(initial.sequence));
    let error = f
        .store
        .board_post(
            "thread-next-example",
            &author,
            "thread-forward-example",
            &BoardPost {
                reply_to_sequence: Some(private.sequence),
                ..reply.clone()
            },
        )
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<ToolError>().unwrap().code,
        ToolErrorCode::Rejected
    );
    for (run, workspace, session) in [
        (
            "thread-other-session",
            "workspace-example",
            "session-other-example",
        ),
        (
            "thread-other-workspace",
            "workspace-other-example",
            "session-example",
        ),
    ] {
        let author = next_run(run, workspace, session);
        assert!(
            f.store
                .board_post(run, &author, "thread-cross-scope-example", &reply)
                .unwrap_err()
                .is::<ToolError>()
        );
    }
    let public = f
        .store
        .board_post_channel(
            "thread-next-example",
            &author,
            "thread-workspace-example",
            MessageChannel::Workspace,
            None,
            &BoardPost {
                reply_to_sequence: None,
                ..reply.clone()
            },
        )
        .unwrap();
    assert!(
        f.store
            .board_post(
                "thread-next-example",
                &author,
                "thread-channel-example",
                &BoardPost {
                    reply_to_sequence: Some(public.sequence),
                    ..reply.clone()
                }
            )
            .unwrap_err()
            .is::<ToolError>()
    );
    assert!(
        f.store
            .board_post(
                "thread-next-example",
                &author,
                "thread-missing-recipient-example",
                &BoardPost {
                    recipient_agent_id: Some("outside-example".into()),
                    reply_to_sequence: None,
                    ..reply
                }
            )
            .unwrap_err()
            .is::<ToolError>()
    );
}

#[test]
fn operator_board_pages_join_session_runs_without_crossing_sessions() {
    let fixture = Fixture::new();
    for index in 0..3 {
        fixture
            .store
            .board_post(
                "run-example",
                "root-example",
                &format!("post-example-{index}"),
                &BoardPost {
                    priority: Default::default(),
                    message: format!("Synthetic note {index}"),
                    recipient_agent_id: None,
                    reply_to_sequence: None,
                },
            )
            .unwrap();
    }
    let mut next = fixture.store.get("run-example").unwrap();
    next.id = "run-next-example".into();
    next.revision = 0;
    next.root_agent_id = "root-next-example".into();
    next.agents[0].id = next.root_agent_id.clone();
    next.agents[0].assignment_id = "assignment-next-example".into();
    fixture
        .store
        .start(
            next,
            &serde_json::json!({"private_profile":"example-profile"}),
        )
        .unwrap();
    fixture
        .store
        .board_post(
            "run-next-example",
            "root-next-example",
            "post-next-example",
            &BoardPost {
                priority: Default::default(),
                message: "Synthetic continuation".into(),
                recipient_agent_id: None,
                reply_to_sequence: None,
            },
        )
        .unwrap();
    let mut request = board::Request {
        participants: None,
        broadcast_only: false,
        channel: MessageChannel::Session,
        version: board::VERSION,
        workspace_id: "workspace-example".into(),
        session_id: "session-example".into(),
        before_sequence: None,
        after_sequence: None,
        limit: 2,
    };
    let latest = fixture.store.board_session_page(&request).unwrap();
    latest.validate(&request).unwrap();
    assert_eq!(
        latest
            .entries
            .iter()
            .map(|entry| entry.note.sequence)
            .collect::<Vec<_>>(),
        [3, 4]
    );
    assert_eq!(latest.entries[1].run_id, "run-next-example");
    assert!(latest.has_more);
    request.before_sequence = Some(3);
    let older = fixture.store.board_session_page(&request).unwrap();
    assert_eq!(
        older
            .entries
            .iter()
            .map(|entry| entry.note.sequence)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(!older.has_more);
    request.before_sequence = None;
    request.after_sequence = Some(2);
    let newer = fixture.store.board_session_page(&request).unwrap();
    assert_eq!(
        newer
            .entries
            .iter()
            .map(|entry| entry.note.sequence)
            .collect::<Vec<_>>(),
        [3, 4]
    );
    request.after_sequence = None;
    request.session_id = "session-other".into();
    assert!(
        fixture
            .store
            .board_session_page(&request)
            .unwrap()
            .entries
            .is_empty()
    );
}

#[test]
fn operator_board_includes_direct_recipient_role() {
    let fixture = Fixture::new();
    fixture.running("root-example");
    let recipient = fixture.child("root-example", "recipient-example");
    fixture
        .store
        .board_post(
            "run-example",
            "root-example",
            "direct-example",
            &BoardPost {
                priority: Default::default(),
                message: "Synthetic task request".into(),
                recipient_agent_id: Some(recipient.id),
                reply_to_sequence: None,
            },
        )
        .unwrap();
    let request = board::Request {
        participants: None,
        broadcast_only: false,
        version: board::VERSION,
        workspace_id: "workspace-example".into(),
        session_id: "session-example".into(),
        channel: MessageChannel::Session,
        before_sequence: None,
        after_sequence: None,
        limit: 10,
    };
    let page = fixture.store.board_session_page(&request).unwrap();
    page.validate(&request).unwrap();
    assert_eq!(page.entries[0].recipient_role.as_deref(), Some("worker"));
}

#[test]
fn retired_assessor_is_cancelled_before_dispatch() {
    let fixture = Fixture::new();
    fixture.running("root-example");
    let assessor = fixture
        .store
        .delegate(
            "run-example",
            "root-example",
            "retired-assessor-example",
            &Delegate {
                purpose: beale_contracts::runner::Purpose::Discovery,
                allow_subdelegation: false,
                role: "task-assessor".into(),
                task: "Review a synthetic result".into(),
            },
        )
        .unwrap();
    let directives = fixture.store.plan("run-example").unwrap();
    assert_eq!(directives, vec![Directive::Stop(assessor.id.clone())]);
    assert!(
        fixture
            .store
            .get("run-example")
            .unwrap()
            .agent(&assessor.id)
            .unwrap()
            .cancel_requested
    );
}

#[test]
fn legacy_task_attempt_is_cancelled_before_dispatch() {
    let fixture = Fixture::new();
    fixture.running("root-example");
    let worker = fixture.child("root-example", "legacy-worker-example");
    fixture.store.db.with_connection(|db| {
        db.execute("INSERT INTO swarm_task_records(workspace_id,id,document) VALUES('workspace-example','task-example','{}')", [])?;
        db.execute(
            "INSERT INTO swarm_task_attempts(id,workspace_id,task_id,run_id,agent_id,assignment_id,status,document) VALUES('attempt-example','workspace-example','task-example','run-example',?1,?2,'queued',?3)",
            params![worker.id, worker.assignment_id, serde_json::json!({
                "id":"attempt-example", "task_id":"task-example", "run_id":"run-example",
                "agent_id":worker.id, "assignment_id":worker.assignment_id, "status":"queued"
            }).to_string()],
        )?;
        Ok(())
    }).unwrap();
    let directives = fixture.store.plan("run-example").unwrap();
    assert_eq!(directives, vec![Directive::Stop(worker.id.clone())]);
    assert!(
        fixture
            .store
            .get("run-example")
            .unwrap()
            .agent(&worker.id)
            .unwrap()
            .cancel_requested
    );
}

#[test]
fn metric_samples_follow_committed_lineage_revisions_and_page_by_cursor() {
    let f = Fixture::new();
    let initial = metrics::session_metrics(&f.store.db, "session-example", None, 0, 1)
        .unwrap()
        .unwrap();
    assert_eq!(initial.run_count, 1);
    assert_eq!(initial.current.queued, 1);
    assert_eq!(initial.samples[0].revision, 0);
    assert!(initial.history_complete);
    assert!(!initial.has_more);

    f.running("root-example");
    let first = metrics::session_metrics(&f.store.db, "session-example", Some("run-example"), 0, 1)
        .unwrap()
        .unwrap();
    assert!(first.has_more);
    assert_eq!(first.samples[0].revision, 0);
    let second = metrics::session_metrics(
        &f.store.db,
        "session-example",
        Some("run-example"),
        first.next_id,
        1,
    )
    .unwrap()
    .unwrap();
    assert_eq!(second.samples[0].revision, 1);
    assert_eq!(second.current.running, 1);
    assert_eq!(second.sampled_peak_running, 1);
    assert!(
        metrics::session_metrics(&f.store.db, "session-example", Some("run-other"), 0, 1)
            .unwrap()
            .is_none()
    );

    f.store
        .db
        .with_connection(|db| {
            db.execute(
                "DELETE FROM swarm_metric_samples WHERE run_id='run-example' AND revision=0",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let legacy = metrics::session_metrics(&f.store.db, "session-example", None, 0, 1)
        .unwrap()
        .unwrap();
    assert_eq!(legacy.current.running, 1);
    assert!(!legacy.history_complete);
}

#[test]
fn nested_lineage_scopes_results_and_joins_descendants() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "delegate-example");
    f.running(&child.id);
    let grandchild = f.child(&child.id, "nested-example");
    f.running(&grandchild.id);
    assert!(
        f.store
            .view("run-example", &child.id, "root-example")
            .is_err()
    );
    assert_eq!(
        f.store
            .view("run-example", &child.id, &child.id)
            .unwrap()
            .len(),
        2
    );
    f.finish("root-example");
    f.finish(&child.id);
    f.store.plan("run-example").unwrap();
    assert!(!f.store.get("run-example").unwrap().finished());
    f.finish(&grandchild.id);
    for _ in 0..3 {
        f.store.plan("run-example").unwrap();
    }
    assert!(
        f.store
            .get("run-example")
            .unwrap()
            .agents
            .iter()
            .all(|a| a.status == AgentStatus::Completed)
    );
}
#[test]
fn review_child_cannot_start_subreviews_without_an_explicit_grant() {
    let f = Fixture::new();
    f.running("root-example");
    let request: Delegate = serde_json::from_value(serde_json::json!({
        "role": "Example reviewer",
        "task": "Review synthetic evidence and report directly",
        "purpose": "discovery"
    }))
    .unwrap();
    assert!(!request.allow_subdelegation);
    let reviewer = f
        .store
        .delegate("run-example", "root-example", "review-example", &request)
        .unwrap();
    f.running(&reviewer.id);
    let reopened = Store::open(HostDatabase::open(&f.path).unwrap(), Registry::default()).unwrap();
    assert!(
        !reopened
            .get("run-example")
            .unwrap()
            .agent(&reviewer.id)
            .unwrap()
            .allow_subdelegation
    );
    let error = reopened
        .delegate("run-example", &reviewer.id, "subreview-example", &request)
        .unwrap_err();
    assert!(error.to_string().contains("cannot delegate further"));
    assert_eq!(reopened.get("run-example").unwrap().agents.len(), 2);
    let coordinator = f
        .store
        .delegate(
            "run-example",
            "root-example",
            "coordinator-example",
            &Delegate {
                role: "coordinator".into(),
                task: "Coordinate independent synthetic checks".into(),
                allow_subdelegation: true,
                ..request
            },
        )
        .unwrap();
    f.running(&coordinator.id);
    f.store
        .delegate(
            "run-example",
            &coordinator.id,
            "worker-example",
            &Delegate {
                role: "worker".into(),
                task: "Inspect one synthetic file".into(),
                purpose: beale_contracts::runner::Purpose::Discovery,
                allow_subdelegation: false,
            },
        )
        .unwrap();
}
#[test]
fn lost_delegation_ack_and_restart_keep_one_child_and_reject_conflicts() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "delegate-example");
    let reopened = Store::open(HostDatabase::open(&f.path).unwrap(), Registry::default()).unwrap();
    let request = Delegate {
        purpose: beale_contracts::runner::Purpose::Discovery,
        allow_subdelegation: true,
        role: "worker".into(),
        task: "Independent example task".into(),
    };
    assert_eq!(
        reopened
            .delegate("run-example", "root-example", "delegate-example", &request)
            .unwrap(),
        child
    );
    assert!(
        reopened
            .delegate(
                "run-example",
                "root-example",
                "delegate-example",
                &Delegate {
                    purpose: beale_contracts::runner::Purpose::Discovery,
                    task: "Different task".into(),
                    ..request
                }
            )
            .is_err()
    );
    let plan = reopened.plan("run-example").unwrap();
    assert_eq!(plan, vec![Directive::Dispatch(child.id.clone())]);
    assert_eq!(reopened.plan("run-example").unwrap(), plan);
    assert_eq!(reopened.get("run-example").unwrap().agents.len(), 2);
}
#[test]
fn cancellation_preserves_unknown_execution_and_prevents_new_children() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "delegate-example");
    f.running(&child.id);
    f.store
        .observe("run-example", &child.id, None, true)
        .unwrap();
    f.store
        .cancel("run-example", "root-example", "root-example")
        .unwrap();
    assert!(
        f.store
            .delegate(
                "run-example",
                &child.id,
                "late-example",
                &Delegate {
                    purpose: beale_contracts::runner::Purpose::Discovery,
                    allow_subdelegation: true,
                    role: "worker".into(),
                    task: "Late task".into()
                }
            )
            .is_err()
    );
    f.store.plan("run-example").unwrap();
    assert_eq!(
        f.store
            .get("run-example")
            .unwrap()
            .agent(&child.id)
            .unwrap()
            .status,
        AgentStatus::Uncertain
    );
    assert!(f.store.not_dispatched("run-example", &child.id).is_err());
    f.finish("root-example");
    f.store.plan("run-example").unwrap();
    assert!(!f.store.get("run-example").unwrap().finished());
    f.store
        .observe(
            "run-example",
            &child.id,
            Some(Outcome {
                ending: Ending::Stopped,
                answer: "Confirmed termination".into(),
            }),
            false,
        )
        .unwrap();
    for _ in 0..2 {
        f.store.plan("run-example").unwrap();
    }
    assert!(
        f.store
            .get("run-example")
            .unwrap()
            .agents
            .iter()
            .all(|a| a.status == AgentStatus::Cancelled)
    );
}
struct Deferred;
impl Flow for Deferred {
    fn id(&self) -> FlowId {
        FlowId {
            name: "example-deferred".into(),
            version: 1,
        }
    }
    fn admit(&self, run: &Run, parent: &Agent, request: &Delegate) -> Result<()> {
        Lineage.admit(run, parent, request)
    }
    fn plan(&self, _: &Run) -> Result<Vec<Directive>> {
        Ok(vec![])
    }
}
#[test]
fn flow_versions_are_pinned_and_alternate_policy_needs_no_store_changes() {
    let f = Fixture::new();
    let mut registry = Registry::default();
    registry.register(Arc::new(Deferred)).unwrap();
    assert!(registry.register(Arc::new(Deferred)).is_err());
    let store = Store::open(HostDatabase::open(&f.path).unwrap(), registry).unwrap();
    let mut run = f.store.get("run-example").unwrap();
    run.id = "deferred-example".into();
    run.flow = Deferred.id();
    run.agents[0].assignment_id = "deferred-assignment".into();
    store.start(run, &serde_json::json!({})).unwrap();
    assert!(store.plan("deferred-example").unwrap().is_empty());
    assert!(f.store.plan("deferred-example").is_err());
    assert_eq!(
        store.get("deferred-example").unwrap().agents[0].status,
        AgentStatus::Queued
    );
}
#[test]
fn concurrent_duplicate_delegation_is_atomic() {
    let f = Fixture::new();
    f.running("root-example");
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let store = f.store.clone();
            std::thread::spawn(move || {
                store
                    .delegate(
                        "run-example",
                        "root-example",
                        "same-operation",
                        &Delegate {
                            purpose: beale_contracts::runner::Purpose::Discovery,
                            allow_subdelegation: true,
                            role: "worker".into(),
                            task: "Example task".into(),
                        },
                    )
                    .unwrap()
                    .id
            })
        })
        .collect();
    let ids: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert!(ids.iter().all(|id| id == &ids[0]));
    assert_eq!(f.store.get("run-example").unwrap().agents.len(), 2);
}
#[test]
fn failed_children_propagate_without_rewriting_parent_answer() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "delegate-example");
    f.running(&child.id);
    f.finish("root-example");
    f.store
        .observe(
            "run-example",
            &child.id,
            Some(Outcome {
                ending: Ending::Interrupted,
                answer: "Example failure".into(),
            }),
            false,
        )
        .unwrap();
    for _ in 0..2 {
        f.store.plan("run-example").unwrap();
    }
    let run = f.store.get("run-example").unwrap();
    assert_eq!(run.agents[0].status, AgentStatus::Failed);
    assert_eq!(
        run.agents[0].outcome.as_ref().unwrap().answer,
        "Synthetic result"
    );
}

// Product schema from the removed Swarms implementation, with synthetic rows.
const REMOVED_SWARMS: &str = "
CREATE TABLE swarm_scans(id TEXT PRIMARY KEY, document TEXT NOT NULL);
CREATE TABLE swarm_receipts(scan_id TEXT NOT NULL REFERENCES swarm_scans(id), actor TEXT NOT NULL,
 operation_id TEXT NOT NULL, content TEXT NOT NULL, result TEXT NOT NULL,
 PRIMARY KEY(scan_id, actor, operation_id));
INSERT INTO swarm_scans VALUES('scan-example','{}');
INSERT INTO swarm_receipts VALUES('scan-example','actor-example','operation-example','Example input','Example result');
";

#[test]
fn removed_swarms_receipts_do_not_collide_with_new_lineage_or_change() {
    let path =
        std::env::temp_dir().join(format!("beale-swarm-migration-example-{}", Uuid::new_v4()));
    let _cleanup = Cleanup(path.clone());
    let db = HostDatabase::open(&path).unwrap();
    db.migrate_schema("swarms", &[REMOVED_SWARMS]).unwrap();
    for _ in 0..2 {
        Store::open(db.clone(), Registry::default()).unwrap();
    }
    assert_eq!(
        db.schema_version(crate::FEATURE_ID).unwrap(),
        MIGRATIONS.len() as i64
    );
    assert_eq!(db.schema_version("swarms").unwrap(), 1);
    db.with_connection(|connection| {
        let row: (String, String) = connection.query_row(
            "SELECT content,result FROM swarm_receipts WHERE scan_id='scan-example'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(row, ("Example input".into(), "Example result".into()));
        let count: i64 =
            connection.query_row("SELECT count(*) FROM swarm_lineage_receipts", [], |r| {
                r.get(0)
            })?;
        assert_eq!(count, 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn schema_one_upgrade_preserves_lineage_and_delegation_replay() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "delegate-example");
    let before = f.store.get("run-example").unwrap();
    f.store
        .db
        .with_connection(|connection| {
            connection.execute_batch(
                "DROP INDEX swarm_board_urgent; ALTER TABLE swarm_board_messages DROP COLUMN priority;
            DROP INDEX swarm_board_channel_run; DROP INDEX swarm_board_shout_resource;
            ALTER TABLE swarm_board_messages DROP COLUMN channel;
            ALTER TABLE swarm_board_messages DROP COLUMN resource_key;
            ALTER TABLE swarm_board_messages DROP COLUMN posted_at_ms;
            ALTER TABLE swarm_lineage_receipts RENAME TO swarm_receipts;
            UPDATE schema_versions SET version=1 WHERE owner='beale-swarm';",
            )?;
            Ok(())
        })
        .unwrap();
    for _ in 0..2 {
        let store = Store::open(HostDatabase::open(&f.path).unwrap(), Registry::default()).unwrap();
        assert_eq!(store.get("run-example").unwrap(), before);
        let replay = store
            .delegate(
                "run-example",
                "root-example",
                "delegate-example",
                &Delegate {
                    purpose: beale_contracts::runner::Purpose::Discovery,
                    allow_subdelegation: true,
                    role: "worker".into(),
                    task: "Independent example task".into(),
                },
            )
            .unwrap();
        assert_eq!(replay, child);
        assert_eq!(
            store.db.schema_version(crate::FEATURE_ID).unwrap(),
            MIGRATIONS.len() as i64
        );
    }
}

#[test]
fn legacy_purpose_migration_preserves_inherited_validation_and_receipt_replay() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "delegate-example");
    f.store.db.with_connection(|db| {
        db.execute_batch("DROP INDEX swarm_board_urgent; ALTER TABLE swarm_board_messages DROP COLUMN priority;
          DROP INDEX swarm_board_channel_run; DROP INDEX swarm_board_shout_resource;
          ALTER TABLE swarm_board_messages DROP COLUMN channel;
          ALTER TABLE swarm_board_messages DROP COLUMN resource_key;
          ALTER TABLE swarm_board_messages DROP COLUMN posted_at_ms;
          UPDATE swarm_runs SET host_config=json_set(host_config,'$.root',json('{\"purpose\":\"validation\"}')),
          document=json_set(document,'$.schema_version',1,'$.agents',json((SELECT json_group_array(json_remove(value,'$.purpose')) FROM json_each(document,'$.agents')))),
          initial=json_set(initial,'$.schema_version',1,'$.agents',json((SELECT json_group_array(json_remove(value,'$.purpose')) FROM json_each(initial,'$.agents'))));
          UPDATE swarm_lineage_receipts SET request=json_remove(request,'$.purpose');
          UPDATE schema_versions SET version=2 WHERE owner='beale-swarm';")?;Ok(())
    }).unwrap();
    let upgraded = Store::open(f.store.db.clone(), Registry::default()).unwrap();
    let run = upgraded.get("run-example").unwrap();
    assert_eq!(run.schema_version, 2);
    assert!(
        run.agents
            .iter()
            .all(|a| a.purpose == beale_contracts::runner::Purpose::Validation)
    );
    let replay = upgraded
        .delegate(
            "run-example",
            "root-example",
            "delegate-example",
            &Delegate {
                role: "worker".into(),
                task: "Independent example task".into(),
                purpose: beale_contracts::runner::Purpose::Validation,
                allow_subdelegation: true,
            },
        )
        .unwrap();
    assert_eq!(replay.id, child.id);
}

#[test]
fn incompatible_claimed_schema_one_is_left_unchanged() {
    let path = std::env::temp_dir().join(format!(
        "beale-swarm-invalid-schema-example-{}",
        Uuid::new_v4()
    ));
    let _cleanup = Cleanup(path.clone());
    let db = HostDatabase::open(&path).unwrap();
    db.migrate_schema(crate::FEATURE_ID, &[REMOVED_SWARMS])
        .unwrap();
    assert!(Store::open(db.clone(), Registry::default()).is_err());
    assert_eq!(db.schema_version(crate::FEATURE_ID).unwrap(), 1);
    db.with_connection(|connection| {
        let old: i64 =
            connection.query_row("SELECT count(*) FROM swarm_receipts", [], |r| r.get(0))?;
        let new: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='swarm_lineage_receipts')",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(old, 1);
        assert!(!new);
        Ok(())
    })
    .unwrap();
}

mod holds;
