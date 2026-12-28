use super::*;
use beale_contracts::swarm::status::{self, Request};

#[tokio::test]
async fn failure_preview_keeps_the_actual_review_cause_and_guides_invalid_parent_reads() {
    let f = Fixture::new().await;
    let child = f.child(&f.root, "failure-preview-example");
    let mut run = f.service.get(&f.root.lease.assignment_id).unwrap();
    let agent = run.agents.iter_mut().find(|a| a.id == child.id).unwrap();
    agent.status = AgentStatus::Failed;
    agent.outcome = Some(swarm::Outcome {
        ending: Ending::ReviewUnavailable,
        answer: beale_agent_loop::answers::review_unavailable(
            "Review unavailable: OpenAI rejected the request (HTTP 403). The cause is unclassified. The tool was not run.",
        ),
    });
    let request = serde_json::from_value(json!({"agent_id":child.id})).unwrap();
    let page = f
        .service
        .status_page(&run, &f.root.agent_id, request, &Default::default())
        .unwrap();
    assert!(
        page["agents"][0]["outcome"]["answer"]
            .as_str()
            .unwrap()
            .contains("HTTP 403")
    );
    let request = serde_json::from_value(json!({"agent_id":f.root.agent_id})).unwrap();
    let error = f
        .service
        .status_page(&run, &child.id, request, &Default::default())
        .unwrap_err();
    assert!(error.to_string().contains("Omit agent_id"));
}

#[tokio::test]
async fn thousand_agent_status_pages_keep_counts_cursors_and_full_text() {
    let f = Fixture::new().await;
    let mut run = f.service.get(&f.root.lease.assignment_id).unwrap();
    let root = run.agents[0].clone();
    for index in 1..1000 {
        let mut agent = root.clone();
        agent.id = format!("agent-example-{index:04}");
        agent.assignment_id = format!("assignment-example-{index:04}");
        agent.parent_id = Some(root.id.clone());
        agent.task = "Synthetic example-secret-value 界 ".repeat(500);
        agent.status = if index % 2 == 0 {
            AgentStatus::Completed
        } else {
            AgentStatus::Queued
        };
        agent.outcome = Some(Outcome {
            ending: Ending::Answer,
            answer: "Synthetic long answer 界 \" ".repeat(1500),
        });
        run.agents.push(agent);
    }
    let redactor = beale_tools::Redactor::new(["example-secret-value".into()]);
    let mut request: Request = serde_json::from_value(json!({"limit":25})).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    loop {
        let page = f
            .service
            .status_page(&run, &root.id, request.clone(), &redactor)
            .unwrap();
        let encoded = serde_json::to_string(&page).unwrap();
        assert!(encoded.len() <= status::MAX_PAGE_BYTES);
        assert!(!encoded.contains("example-secret-value"));
        assert_eq!(page["total_agents"], 1000);
        assert_eq!(page["counts"]["completed"], 499);
        for row in page["agents"].as_array().unwrap() {
            assert!(seen.insert(row["id"].as_str().unwrap().to_string()));
            if row["id"] != root.id {
                assert_eq!(row["details_truncated"], true);
            }
        }
        if !page["has_more"].as_bool().unwrap() {
            break;
        }
        let next = page["next_after_agent_id"].as_str().unwrap().to_string();
        assert_ne!(request.after_agent_id.as_deref(), Some(next.as_str()));
        request.after_agent_id = Some(next);
    }
    assert_eq!(seen.len(), 1000);

    let mut request: Request =
        serde_json::from_value(json!({"agent_id":run.agents[1].id,"field":"task","page_bytes":37}))
            .unwrap();
    let mut text = String::new();
    loop {
        let page = f
            .service
            .status_page(&run, &root.id, request.clone(), &redactor)
            .unwrap();
        text.push_str(page["text"].as_str().unwrap());
        match page["next_offset"].as_u64() {
            Some(n) => request.offset = n as usize,
            None => break,
        }
    }
    assert_eq!(text, redactor.redact(&run.agents[1].task));

    run.agents[1].outcome.as_mut().unwrap().answer = "\"".repeat(20_000);
    let request = serde_json::from_value(
        json!({"agent_id":run.agents[1].id,"field":"answer","page_bytes":4096}),
    )
    .unwrap();
    let page = f
        .service
        .status_page(&run, &root.id, request, &redactor)
        .unwrap();
    assert!(serde_json::to_vec(&page).unwrap().len() <= status::MAX_PAGE_BYTES);
    assert!(page["text"].as_str().unwrap().len() < 4096);
    assert!(page["next_offset"].as_u64().unwrap() > 0);

    // Filters apply after the stable cursor, even when that cursor changes status.
    let cursor = run.agents[1].id.clone();
    run.agents[1].status = AgentStatus::Completed;
    let request: Request =
        serde_json::from_value(json!({"after_agent_id":cursor,"statuses":["queued"]})).unwrap();
    let page = f
        .service
        .status_page(&run, &root.id, request, &redactor)
        .unwrap();
    assert_eq!(page["counts"]["completed"], 500);
    assert_eq!(page["matched_agents"], 499);
    assert!(
        page["agents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["status"] == "queued")
    );
    let invalid = |value| {
        f.service.status_page(
            &run,
            &root.id,
            serde_json::from_value(value).unwrap(),
            &redactor,
        )
    };
    assert!(invalid(json!({"after_agent_id":"absent-example"})).is_err());
    assert!(invalid(json!({"field":"task","after_agent_id":cursor})).is_err());
    assert!(invalid(json!({"statuses":["queued","queued"]})).is_err());
    let request = serde_json::from_value(json!({"agent_id":root.id,"field":"answer"})).unwrap();
    assert!(
        f.service
            .status_page(&run, &run.agents[1].id, request, &redactor)
            .is_err()
    );
    let request =
        serde_json::from_value(json!({"agent_id":run.agents[2].id,"field":"steering"})).unwrap();
    assert!(
        f.service
            .status_page(&run, &root.id, request, &redactor)
            .is_err()
    );
}
