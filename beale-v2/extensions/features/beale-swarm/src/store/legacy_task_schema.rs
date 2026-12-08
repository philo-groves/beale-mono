// Historical schema steps remain in order so existing Swarm databases can migrate.

pub(super) const TASKS: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_records(
 workspace_id TEXT NOT NULL, id TEXT NOT NULL UNIQUE, document TEXT NOT NULL CHECK(json_valid(document)),
 PRIMARY KEY(workspace_id,id));
CREATE TABLE IF NOT EXISTS swarm_task_dependencies(
 workspace_id TEXT NOT NULL, task_id TEXT NOT NULL, depends_on TEXT NOT NULL,
 PRIMARY KEY(workspace_id,task_id,depends_on), CHECK(task_id<>depends_on),
 FOREIGN KEY(workspace_id,task_id) REFERENCES swarm_task_records(workspace_id,id),
 FOREIGN KEY(workspace_id,depends_on) REFERENCES swarm_task_records(workspace_id,id));
CREATE TABLE IF NOT EXISTS swarm_task_create_receipts(
 workspace_id TEXT NOT NULL, operation_id TEXT NOT NULL, request TEXT NOT NULL, task_id TEXT NOT NULL,
 PRIMARY KEY(workspace_id,operation_id),
 FOREIGN KEY(workspace_id,task_id) REFERENCES swarm_task_records(workspace_id,id));
CREATE TABLE IF NOT EXISTS swarm_task_attempts(
 id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, task_id TEXT NOT NULL,
 run_id TEXT NOT NULL, agent_id TEXT NOT NULL, assignment_id TEXT NOT NULL UNIQUE,
 status TEXT NOT NULL CHECK(status IN ('queued','dispatching','running','uncertain','completed','failed','cancelled')),
 document TEXT NOT NULL CHECK(json_valid(document))
 CHECK(coalesce(json_extract(document,'$.id')=id AND json_extract(document,'$.task_id')=task_id
 AND json_extract(document,'$.run_id')=run_id AND json_extract(document,'$.agent_id')=agent_id
 AND json_extract(document,'$.assignment_id')=assignment_id AND json_extract(document,'$.status')=status,0)),
 UNIQUE(run_id,agent_id),
 FOREIGN KEY(workspace_id,task_id) REFERENCES swarm_task_records(workspace_id,id),
 FOREIGN KEY(run_id,agent_id) REFERENCES swarm_members(run_id,agent_id),
 FOREIGN KEY(assignment_id) REFERENCES swarm_members(assignment_id));
CREATE UNIQUE INDEX IF NOT EXISTS swarm_task_active_attempt ON swarm_task_attempts(task_id)
 WHERE status IN ('queued','dispatching','running','uncertain');
CREATE INDEX IF NOT EXISTS swarm_task_queue ON swarm_task_attempts(status,task_id);
CREATE TRIGGER IF NOT EXISTS swarm_task_attempt_owner BEFORE INSERT ON swarm_task_attempts
 WHEN NOT EXISTS(SELECT 1 FROM swarm_runs r JOIN swarm_members m ON m.run_id=r.id
 WHERE r.id=NEW.run_id AND r.workspace_id=NEW.workspace_id AND m.agent_id=NEW.agent_id AND m.assignment_id=NEW.assignment_id)
 BEGIN SELECT RAISE(ABORT,'task attempt ownership mismatch'); END;
CREATE TRIGGER IF NOT EXISTS swarm_task_attempt_identity BEFORE UPDATE ON swarm_task_attempts
 WHEN NEW.id<>OLD.id OR NEW.workspace_id<>OLD.workspace_id OR NEW.task_id<>OLD.task_id
 OR NEW.run_id<>OLD.run_id OR NEW.agent_id<>OLD.agent_id OR NEW.assignment_id<>OLD.assignment_id
 OR json_extract(NEW.document,'$.spec') IS NOT json_extract(OLD.document,'$.spec')
 OR json_extract(NEW.document,'$.task_revision') IS NOT json_extract(OLD.document,'$.task_revision')
 BEGIN SELECT RAISE(ABORT,'task attempt identity and plan are immutable'); END;
";

pub(super) const QUEUE: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_queue_receipts(
 run_id TEXT NOT NULL, parent_agent_id TEXT NOT NULL, operation_id TEXT NOT NULL,
 request TEXT NOT NULL, attempt_id TEXT NOT NULL,
 PRIMARY KEY(run_id,parent_agent_id,operation_id),
 FOREIGN KEY(attempt_id) REFERENCES swarm_task_attempts(id));
CREATE INDEX IF NOT EXISTS swarm_task_admission_time ON swarm_task_attempts(json_extract(document,'$.queued_at_ms'));
";

pub(super) const TOOLS: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_decisions(
 task_id TEXT PRIMARY KEY, run_id TEXT NOT NULL, agent_id TEXT NOT NULL,
 operation_id TEXT NOT NULL, request TEXT NOT NULL, document TEXT NOT NULL CHECK(json_valid(document)),
 UNIQUE(run_id,agent_id,operation_id),
 FOREIGN KEY(task_id) REFERENCES swarm_task_records(id),
 FOREIGN KEY(run_id,agent_id) REFERENCES swarm_members(run_id,agent_id));
";

pub(super) const OPERATOR: &str = "
CREATE TABLE IF NOT EXISTS swarm_manual_tasks(task_id TEXT PRIMARY KEY, run_id TEXT NOT NULL UNIQUE, session_id TEXT NOT NULL UNIQUE,
 agent_id TEXT NOT NULL UNIQUE, attempt_id TEXT NOT NULL UNIQUE, queued_at_ms INTEGER NOT NULL,
 template TEXT, started INTEGER NOT NULL DEFAULT 0, retry_after_ms INTEGER NOT NULL DEFAULT 0,
 FOREIGN KEY(task_id) REFERENCES swarm_task_records(id));
";

pub(super) const COMPUTE: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_compute(task_id TEXT PRIMARY KEY REFERENCES swarm_task_records(id), cluster_id TEXT);
UPDATE swarm_task_create_receipts SET request=json_set(request,'$.cluster_id',NULL)
 WHERE json_type(request)='object' AND json_type(request,'$.queue') IS NOT NULL AND json_type(request,'$.cluster_id') IS NULL;
INSERT OR IGNORE INTO swarm_task_compute(task_id,cluster_id)
 SELECT task_id,json_extract(request,'$.cluster_id') FROM swarm_task_create_receipts
 WHERE json_type(request)='object' AND json_type(request,'$.queue') IS NOT NULL;
";

pub(super) const REQUEUE: &str = "
CREATE TABLE IF NOT EXISTS swarm_manual_task_history(
 task_id TEXT NOT NULL,run_id TEXT NOT NULL,session_id TEXT NOT NULL,agent_id TEXT NOT NULL,attempt_id TEXT PRIMARY KEY,
 queued_at_ms INTEGER NOT NULL,template TEXT,started INTEGER NOT NULL,retry_after_ms INTEGER NOT NULL,archived_at_ms INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS swarm_task_creation_attempts(task_id TEXT PRIMARY KEY,attempt_id TEXT NOT NULL);
INSERT OR IGNORE INTO swarm_task_creation_attempts
 SELECT m.task_id,m.attempt_id FROM swarm_manual_tasks m JOIN swarm_task_create_receipts r ON r.task_id=m.task_id
 WHERE json_type(r.request)='object' AND json_extract(r.request,'$.queue')=1;
CREATE TABLE IF NOT EXISTS swarm_task_requeue_receipts(workspace_id TEXT NOT NULL,operation_id TEXT NOT NULL,document TEXT NOT NULL,PRIMARY KEY(workspace_id,operation_id));
";

pub(super) const ASSESSMENTS: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_assessments(
 source_attempt_id TEXT PRIMARY KEY REFERENCES swarm_task_attempts(id),
 task_id TEXT NOT NULL UNIQUE REFERENCES swarm_task_records(id));
";

pub(super) const CONTINUATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_continuations(
 source_assignment_id TEXT PRIMARY KEY,
 run_id TEXT NOT NULL, agent_id TEXT NOT NULL,
 attempt_id TEXT NOT NULL, next_assignment_id TEXT NOT NULL UNIQUE,
 request_sha256 TEXT NOT NULL, document TEXT NOT NULL CHECK(json_valid(document)));
DROP TRIGGER IF EXISTS swarm_task_attempt_identity;
CREATE TRIGGER swarm_task_attempt_identity BEFORE UPDATE ON swarm_task_attempts
 WHEN NEW.id<>OLD.id OR NEW.workspace_id<>OLD.workspace_id OR NEW.task_id<>OLD.task_id
 OR NEW.run_id<>OLD.run_id OR NEW.agent_id<>OLD.agent_id
 OR (NEW.assignment_id<>OLD.assignment_id AND NOT EXISTS(
   SELECT 1 FROM swarm_task_continuations c WHERE c.source_assignment_id=OLD.assignment_id
   AND c.next_assignment_id=NEW.assignment_id AND c.attempt_id=OLD.id
   AND c.run_id=OLD.run_id AND c.agent_id=OLD.agent_id))
 OR json_extract(NEW.document,'$.spec') IS NOT json_extract(OLD.document,'$.spec')
 OR json_extract(NEW.document,'$.task_revision') IS NOT json_extract(OLD.document,'$.task_revision')
 BEGIN SELECT RAISE(ABORT,'task attempt identity and plan are immutable'); END;
";

pub(super) const ASSESSOR: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_assessors(
 source_assignment_id TEXT NOT NULL,
 ordinal INTEGER NOT NULL CHECK(ordinal BETWEEN 1 AND 3),
 attempt_id TEXT NOT NULL REFERENCES swarm_task_attempts(id),
 run_id TEXT NOT NULL, worker_agent_id TEXT NOT NULL,
 assessor_agent_id TEXT NOT NULL UNIQUE, assessor_assignment_id TEXT NOT NULL UNIQUE,
 PRIMARY KEY(source_assignment_id,ordinal),
 FOREIGN KEY(run_id,worker_agent_id) REFERENCES swarm_members(run_id,agent_id),
 FOREIGN KEY(run_id,assessor_agent_id) REFERENCES swarm_members(run_id,agent_id));
";
