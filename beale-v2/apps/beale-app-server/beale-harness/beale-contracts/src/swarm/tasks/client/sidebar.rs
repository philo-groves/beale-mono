//! Read-only registered-workspace task summaries and exact status counts.
use super::*;
pub const PATH: &str = "/v1/swarm/tasks/sidebar";
pub const MAX_BYTES: usize = 64 * 1024;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    #[default]
    Queued,
    Working,
    Waiting,
    Done,
}
impl Filter {
    pub const ALL: [Self; 4] = [Self::Queued, Self::Working, Self::Waiting, Self::Done];
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Working => "Working",
            Self::Waiting => "Waiting",
            Self::Done => "Done",
        }
    }
    pub fn includes(self, status: TaskStatus) -> bool {
        self == Self::from(status)
    }
}
impl From<TaskStatus> for Filter {
    fn from(status: TaskStatus) -> Self {
        match status {
            TaskStatus::Planned | TaskStatus::Queued => Self::Queued,
            TaskStatus::Running => Self::Working,
            TaskStatus::Blocked => Self::Waiting,
            TaskStatus::Completed
            | TaskStatus::Failed
            | TaskStatus::Cancelled
            | TaskStatus::Invalidated => Self::Done,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    pub queued: u64,
    pub working: u64,
    pub waiting: u64,
    pub done: u64,
}
impl Counts {
    pub fn get(&self, filter: Filter) -> u64 {
        match filter {
            Filter::Queued => self.queued,
            Filter::Working => self.working,
            Filter::Waiting => self.waiting,
            Filter::Done => self.done,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cursor {
    pub created_at_ms: u64,
    pub id: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub filter: Filter,
    pub after: Option<Cursor>,
    pub limit: u32,
}
impl Request {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != VERSION
            || !(1..=50).contains(&self.limit)
            || self.after.as_ref().is_some_and(|cursor| {
                !identifier(&cursor.id) || cursor.created_at_ms > i64::MAX as u64
            })
        {
            return Err("invalid sidebar query");
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub id: String,
    pub workspace_id: String,
    pub description: String,
    pub status: TaskStatus,
    pub created_at_ms: u64,
}
impl Summary {
    pub fn cursor(&self) -> Cursor {
        Cursor {
            created_at_ms: self.created_at_ms,
            id: self.id.clone(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub version: u32,
    pub counts: Counts,
    pub tasks: Vec<Summary>,
    pub next: Option<Cursor>,
}
pub fn follows(item: &Cursor, previous: &Cursor) -> bool {
    item.created_at_ms < previous.created_at_ms
        || (item.created_at_ms == previous.created_at_ms && item.id > previous.id)
}
impl Response {
    pub fn validate(&self, request: &Request) -> Result<(), &'static str> {
        request.validate()?;
        if self.version != VERSION
            || self.tasks.len() > request.limit as usize
            || self.tasks.len() as u64 > self.counts.get(request.filter)
        {
            return Err("invalid sidebar response");
        }
        let mut previous = request.after.clone();
        for task in &self.tasks {
            if !identifier(&task.id)
                || !identifier(&task.workspace_id)
                || !text(&task.description, 240)
                || !request.filter.includes(task.status)
                || previous
                    .as_ref()
                    .is_some_and(|previous| !follows(&task.cursor(), previous))
            {
                return Err("invalid task summary");
            }
            previous = Some(task.cursor());
        }
        if self
            .next
            .as_ref()
            .is_some_and(|next| self.tasks.last().map(Summary::cursor).as_ref() != Some(next))
        {
            return Err("invalid sidebar cursor");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn buckets_cover_every_persisted_status_without_losing_failed_or_invalidated_tasks() {
        for (status, expected) in [
            (TaskStatus::Planned, Filter::Queued),
            (TaskStatus::Queued, Filter::Queued),
            (TaskStatus::Running, Filter::Working),
            (TaskStatus::Blocked, Filter::Waiting),
            (TaskStatus::Completed, Filter::Done),
            (TaskStatus::Failed, Filter::Done),
            (TaskStatus::Cancelled, Filter::Done),
            (TaskStatus::Invalidated, Filter::Done),
        ] {
            assert_eq!(Filter::from(status), expected);
            assert_eq!(
                Filter::ALL
                    .iter()
                    .filter(|filter| filter.includes(status))
                    .count(),
                1
            );
        }
    }
    #[test]
    fn sidebar_decoder_rejects_wrong_bucket_stale_cursor_and_unsupported_version() {
        let mut request = Request {
            version: VERSION,
            filter: Filter::Queued,
            after: Some(Cursor {
                created_at_ms: 100,
                id: "task-a".into(),
            }),
            limit: 30,
        };
        let mut response = Response {
            version: VERSION,
            counts: Counts {
                queued: 1,
                ..Default::default()
            },
            tasks: vec![Summary {
                id: "task-b".into(),
                workspace_id: "workspace-example".into(),
                description: "Example task".into(),
                status: TaskStatus::Queued,
                created_at_ms: 100,
            }],
            next: None,
        };
        assert!(response.validate(&request).is_ok());
        response.tasks[0].id = "task-a".into();
        assert!(response.validate(&request).is_err());
        response.tasks[0].id = "task-b".into();
        response.tasks[0].status = TaskStatus::Blocked;
        assert!(response.validate(&request).is_err());
        request.version += 1;
        assert!(request.validate().is_err());
    }
}
