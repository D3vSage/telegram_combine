//! Persisted task metadata and the public Tauri status vocabulary.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskInfo {
    pub id: String,
    pub kind: String,
    pub description: String,
    pub status: TaskStatus,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Copy)]
pub enum TaskStatus {
    Queued,
    Running,
    Stopping,
    Finished,
    Done,
    Partial,
    Failed,
    Stopped,
}
impl TaskStatus {
    pub(super) fn active(self) -> bool {
        matches!(self, Self::Running | Self::Queued | Self::Stopping)
    }
    pub fn totals(ok: u32, errors: u32) -> Self {
        if ok == 0 {
            Self::Failed
        } else if errors == 0 {
            Self::Done
        } else {
            Self::Partial
        }
    }
}
