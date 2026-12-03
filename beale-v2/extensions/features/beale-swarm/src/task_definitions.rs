use crate::{TASK_COMPLETE, TASK_CREATE, TASK_INVALIDATE, TASK_LIST, TASK_QUEUE, TASK_STATUS};
use serde_json::{Value, json};

pub(super) fn definitions() -> Vec<Value> {
    let mut tools = vec![
        json!({"type":"function","name":TASK_CREATE,"description":"Create a planned action in this workspace. Does not queue or dispatch it. Keep the returned ID for swarm_task_queue; do not create a duplicate after a lost response.","parameters":{"type":"object","properties":{
            "description":{"type":"string","minLength":1,"maxLength":240},
            "instructions":{"type":"string","minLength":1,"maxLength":16384},
            "invalidation_condition":{"type":"string","minLength":1,"maxLength":4096},
            "completion_criteria":{"type":"string","minLength":1,"maxLength":4096},
            "priority":{"type":"string","enum":["urgent","high","normal","low"]},
            "purpose":{"type":"string","enum":["discovery","validation"]},
            "depends_on":{"type":"array","items":{"type":"string","minLength":1,"maxLength":128},"maxItems":64,"uniqueItems":true}
        },"required":["description","instructions","invalidation_condition","completion_criteria","priority","purpose","depends_on"],"additionalProperties":false}}),
        json!({"type":"function","name":TASK_QUEUE,"description":"Admit a planned or known failed/cancelled task as your child in this run. Atomically queues its task, attempt and agent; the harness owns dispatch and capacity retries. Use the latest task revision. Never replace an uncertain attempt.","parameters":{"type":"object","properties":{
            "task_id":{"type":"string","minLength":1,"maxLength":128},
            "expected_revision":{"type":"integer","minimum":0},
            "role":{"type":"string","minLength":1,"maxLength":80}
        },"required":["task_id","expected_revision","role"],"additionalProperties":false}}),
        json!({"type":"function","name":TASK_STATUS,"description":"Inspect one task across runs, including its decision and attempts with recorded agent reports. Use swarm_task_list to browse tasks. after_id is empty for the first page, then next_after_id from the prior page. Pages use stable ID order, not chronology. Use a new call for a fresh observation.","parameters":{"type":"object","properties":{
            "task_id":{"type":"string","minLength":1,"maxLength":128},
            "after_id":{"type":"string","maxLength":128},
            "limit":{"type":"integer","minimum":1,"maximum":5}
        },"required":["task_id","after_id","limit"],"additionalProperties":false}}),
        json!({"type":"function","name":TASK_COMPLETE,"description":"Record completion at the observed revision after a known completed attempt satisfies its criteria. Include supporting record references where available. This does not establish domain conclusions. Decisions are final once reconciled.","parameters":{"type":"object","properties":{
            "task_id":{"type":"string","minLength":1,"maxLength":128},
            "expected_revision":{"type":"integer","minimum":0},
            "reason":{"type":"string","minLength":1,"maxLength":4096},
            "evidence_refs":{"type":"array","items":{"type":"string","minLength":1,"maxLength":512},"maxItems":32}
        },"required":["task_id","expected_revision","reason","evidence_refs"],"additionalProperties":false}}),
    ];
    let mut list = tools[2].clone();
    list["name"] = json!(TASK_LIST);
    list["description"] = json!(
        "List tasks in this workspace across runs. Follow next_after_id with after_id to page; use swarm_task_status for a selected task's attempts and decision."
    );
    list["parameters"]["properties"]
        .as_object_mut()
        .unwrap()
        .remove("task_id");
    list["parameters"]["required"] = json!(["after_id", "limit"]);
    let mut invalidate = tools[3].clone();
    invalidate["name"] = json!(TASK_INVALIDATE);
    invalidate["description"] = json!(
        "Invalidate a task when its recorded invalidation condition is supported. Include a reason and supporting references. Active work is cancelled by the harness and remains blocked until uncertain execution is reconciled. This does not establish a domain conclusion."
    );
    tools.extend([list, invalidate]);
    tools
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskList {
    after_id: String,
    limit: u32,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskAssessment {
    task_id: String,
    expected_revision: u64,
    reason: String,
    evidence_refs: Vec<String>,
}
pub fn task_list(args: Value) -> anyhow::Result<beale_contracts::swarm::tasks::TaskQuery> {
    let request: TaskList = serde_json::from_value(args)?;
    let query = beale_contracts::swarm::tasks::TaskQuery {
        task_id: String::new(),
        after_id: request.after_id,
        limit: request.limit,
    };
    query.validate().map_err(anyhow::Error::msg)?;
    Ok(query)
}
pub fn task_assessment(
    name: &str,
    args: Value,
) -> anyhow::Result<beale_contracts::swarm::tasks::DecideTask> {
    use beale_contracts::swarm::tasks::{DecideTask, DecisionKind};
    let request: TaskAssessment = serde_json::from_value(args)?;
    let decision = match name {
        TASK_COMPLETE => DecisionKind::Complete,
        TASK_INVALIDATE => DecisionKind::Invalidate,
        _ => anyhow::bail!("unknown task assessment tool"),
    };
    let result = DecideTask {
        task_id: request.task_id,
        expected_revision: request.expected_revision,
        decision,
        reason: request.reason,
        evidence_refs: request.evidence_refs,
    };
    result.validate().map_err(anyhow::Error::msg)?;
    Ok(result)
}
