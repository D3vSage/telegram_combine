//! Persisted task metadata and the public Tauri status vocabulary.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskInfo {
    pub id: String,
    pub kind: String,
    pub description: String,
    #[serde(default)]
    pub run: Run,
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
    pub(crate) fn active(self) -> bool {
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

/// Extra fields are optional for profiles created before P3. Times use UTC milliseconds.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    pub key: String,
    pub project: String,
    pub accounts: Vec<String>,
    pub created: i64,
    pub started: i64,
    pub ended: i64,
    pub priority: i8,
    pub extra_delay: u64,
    pub paused: bool,
    pub paused_at: i64,
    pub paused_ms: i64,
    pub total: usize,
    pub processed: usize,
    pub errors: usize,
    pub interrupted: bool,
    pub checks: Option<Checks>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Checks {
    pub ids: Vec<String>,
    pub threads: usize,
    pub restrictions: bool,
    pub two_fa: bool,
    pub aging: bool,
    pub completed: std::collections::BTreeSet<String>,
    pub failures: std::collections::BTreeMap<String, String>,
}

impl Run {
    pub fn pause(&mut self, pause: bool) {
        if self.paused == pause {
            return;
        }
        let now = chrono::Utc::now().timestamp_millis();
        if pause {
            self.paused_at = now
        } else if self.started > 0 {
            self.paused_ms += (now - self.paused_at).max(0)
        }
        self.paused = pause;
    }
}
