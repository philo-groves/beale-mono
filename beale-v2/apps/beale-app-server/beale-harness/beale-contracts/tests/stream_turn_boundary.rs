use beale_contracts::v1::{SessionDetail, SessionStreamEvent, SessionStreamKind};
use prost::Message;
#[test]
fn committed_and_live_turn_boundaries_roundtrip() {
    let event = SessionStreamEvent {
        kind: SessionStreamKind::TurnCompleted as i32,
        turn_number: 3,
        detail: Some(SessionDetail {
            committed_turn_number: 2,
            time_limit_minutes: 90,
            time_limit_soft_ms: 5_401_000,
            swarm_max_agents: 0,
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(
        SessionStreamEvent::decode(event.encode_to_vec().as_slice()).unwrap(),
        event
    );
    assert!(beale_contracts::session_stream_frame(&event).is_some());
}
