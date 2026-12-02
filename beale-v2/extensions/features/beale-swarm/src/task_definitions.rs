use crate::{TASK_CREATE, TASK_DECIDE, TASK_QUEUE, TASK_STATUS};
use serde_json::{Value, json};

pub(super) fn definitions() -> Vec<Value> {
    vec![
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
        json!({"type":"function","name":TASK_STATUS,"description":"Inspect tasks in this workspace across runs. Empty task_id lists tasks; otherwise returns the task, decision and attempts with recorded agent reports. after_id is empty for the first page, then next_after_id from the prior page. Pages use stable ID order, not chronology. Use a new call for a fresh observation.","parameters":{"type":"object","properties":{
            "task_id":{"type":"string","maxLength":128},
            "after_id":{"type":"string","maxLength":128},
            "limit":{"type":"integer","minimum":1,"maximum":5}
        },"required":["task_id","after_id","limit"],"additionalProperties":false}}),
        json!({"type":"function","name":TASK_DECIDE,"description":"Record an explicit completion or invalidation assessment at the observed revision. Complete requires a known completed attempt and assessment of its criteria. Invalidate requests harness cancellation of active work, retaining uncertainty until reconciled. Include supporting record references where available. This does not verify vulnerability claims. Decisions are final once reconciled.","parameters":{"type":"object","properties":{
            "task_id":{"type":"string","minLength":1,"maxLength":128},
            "expected_revision":{"type":"integer","minimum":0},
            "decision":{"type":"string","enum":["complete","invalidate"]},
            "reason":{"type":"string","minLength":1,"maxLength":4096},
            "evidence_refs":{"type":"array","items":{"type":"string","minLength":1,"maxLength":512},"maxItems":32}
        },"required":["task_id","expected_revision","decision","reason","evidence_refs"],"additionalProperties":false}}),
    ]
}
