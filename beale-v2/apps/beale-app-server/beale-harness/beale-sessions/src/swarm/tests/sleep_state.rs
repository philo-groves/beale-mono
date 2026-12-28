use super::*;

#[tokio::test]
async fn scheduler_yield_wakes_waits_but_never_authorizes_sleep_commands() {
    let (f, root, coordinator) = super::goal::fixture().await;
    for assignment in [&root, &coordinator] {
        f.service
            .journal
            .control(&assignment.lease, Control::Yield)
            .unwrap();
        f.service.validate_sleep(assignment).unwrap();
        let event = f.service.coordination_event(assignment).unwrap().unwrap();
        assert_eq!(event["event"], "execution_yield_requested");
        let error = f.service.validate_sleep_commands(assignment).unwrap_err();
        assert!(error.to_string().contains("yielding"));
    }
}

#[tokio::test]
async fn stopped_reconfigured_and_stale_sleep_states_keep_distinct_safe_errors() {
    for control in [Control::Stop, Control::Reconfigure] {
        let (f, root, _) = super::goal::fixture().await;
        f.service.journal.control(&root.lease, control).unwrap();
        let error = f.service.coordination_event(&root).unwrap_err();
        assert!(error.downcast_ref::<SleepStateError>().is_some());
        assert!(error.to_string().contains(if control == Control::Stop {
            "was stopped"
        } else {
            "was reconfigured"
        }));
        assert!(f.service.validate_sleep_commands(&root).is_err());
    }
    let (f, mut root, _) = super::goal::fixture().await;
    root.config_revision += 1;
    assert!(
        f.service
            .validate_sleep(&root)
            .unwrap_err()
            .to_string()
            .contains("stale")
    );
    root.config_revision -= 1;
    let mut expired = root.clone();
    expired.lease_expires_at_ms = 0;
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_assignments SET document=?2 WHERE id=?1",
                params![root.lease.assignment_id, serde_json::to_string(&expired)?],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(
        f.service
            .validate_sleep(&root)
            .unwrap_err()
            .to_string()
            .contains("lease expired")
    );
}
