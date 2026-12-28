use super::*;

#[test]
fn phase_accounting_is_monotonic_and_restart_does_not_count_downtime() {
    let path = std::env::temp_dir().join(format!("beale-timing-example-{}", uuid::Uuid::new_v4()));
    let db = HostDatabase::open(&path).unwrap();
    migrate(&db).unwrap();
    db.with_connection(|db| {
        assert!(read_on(db, "agent-example", None, 1, 10, true)?.is_none());
        transition(
            db,
            "agent-example",
            "operation-example",
            1,
            Some(Phase::ReviewQueue),
            100,
        )?;
        transition(
            db,
            "agent-example",
            "operation-example",
            1,
            Some(Phase::ReviewQueue),
            150,
        )?;
        transition(
            db,
            "agent-example",
            "operation-example",
            1,
            Some(Phase::AutoReview),
            200,
        )?;
        transition(
            db,
            "agent-example",
            "operation-example",
            1,
            Some(Phase::Inspection),
            250,
        )?;
        transition(
            db,
            "agent-example",
            "operation-example",
            1,
            Some(Phase::Inspection),
            240,
        )?;
        let live = read_on(db, "agent-example", None, 1, 300, true)?.unwrap();
        assert_eq!(live.elapsed_ms[&Phase::ReviewQueue], 100);
        assert_eq!(live.elapsed_ms[&Phase::AutoReview], 50);
        assert_eq!(live.elapsed_ms[&Phase::Inspection], 50);
        assert_eq!(live.current_phase, Some(Phase::Inspection));
        let stale = read_on(db, "agent-example", None, 2, 900, true)?.unwrap();
        assert_eq!(stale.elapsed_ms[&Phase::Inspection], 0);
        assert!(stale.interrupted);
        assert!(stale.current_phase.is_none());
        transition(
            db,
            "agent-example",
            "operation-example",
            1,
            Some(Phase::Inspection),
            275,
        )?;
        interrupt_on(db, Some("agent-example"))?;
        let stopped = read_on(db, "agent-example", None, 1, 50_000, true)?.unwrap();
        assert_eq!(stopped.elapsed_ms[&Phase::Inspection], 25);
        assert!(stopped.interrupted);
        assert!(stopped.current_phase.is_none());
        transition(
            db,
            "agent-example",
            "operation-example",
            2,
            Some(Phase::Guardian),
            60_000,
        )?;
        // A late old-epoch callback cannot close or change the new interval.
        transition(db, "agent-example", "operation-example", 1, None, 65_000)?;
        transition(db, "agent-example", "operation-example", 2, None, 60_020)?;
        let final_value = read_on(
            db,
            "agent-example",
            Some("operation-example"),
            2,
            100_000,
            false,
        )?
        .unwrap();
        assert_eq!(final_value.elapsed_ms[&Phase::Guardian], 20);
        assert_eq!(final_value.elapsed_ms.values().sum::<u64>(), 195);
        Ok(())
    })
    .unwrap();
    drop(db);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn provider_backoff_and_tool_phases_accumulate_without_query_side_effects() {
    let path = std::env::temp_dir().join(format!("beale-timing-example-{}", uuid::Uuid::new_v4()));
    let db = HostDatabase::open(&path).unwrap();
    migrate(&db).unwrap();
    db.with_connection(|db| {
        transition(
            db,
            "agent-example",
            "infer-example",
            1,
            Some(Phase::ProviderBackoff),
            100,
        )?;
        close_on(db, "agent-example", Some(Phase::ProviderBackoff), 125)?;
        transition(
            db,
            "agent-example",
            "infer-example",
            1,
            Some(Phase::ProviderInference),
            125,
        )?;
        transition(db, "agent-example", "infer-example", 1, None, 150)?;
        for (phase, start) in [
            (Phase::ReviewBackoff, 150),
            (Phase::WorkspaceQueue, 175),
            (Phase::ToolExecution, 200),
            (Phase::OperatorWait, 225),
            (Phase::CoordinationWait, 250),
        ] {
            transition(db, "agent-example", "tool-example", 1, Some(phase), start)?;
        }
        let before = read_on(db, "agent-example", None, 1, 275, true)?.unwrap();
        let again = read_on(db, "agent-example", None, 1, 275, true)?.unwrap();
        assert_eq!(before, again);
        assert_eq!(before.elapsed_ms.values().sum::<u64>(), 175);
        assert!(before.elapsed_ms.values().all(|n| *n == 25));
        close_on(db, "agent-example", None, 275)?;
        assert_eq!(
            read_on(db, "agent-example", None, 1, 10_000, false)?
                .unwrap()
                .elapsed_ms,
            before.elapsed_ms
        );
        Ok(())
    })
    .unwrap();
    drop(db);
    std::fs::remove_dir_all(path).unwrap();
}
