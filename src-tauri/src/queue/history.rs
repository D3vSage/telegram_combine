//! Retention and restart policy, independent of how workers acquire slots.
use super::{TaskInfo, TaskStatus};

const MAX_HISTORY: usize = 50;

pub(super) fn load(path: &std::path::Path) -> Vec<TaskInfo> {
    let mut tasks: Vec<TaskInfo> = crate::persistence::load(path, "history").unwrap_or_else(|_| {
        crate::persistence::warn("history");
        Vec::new()
    });
    for task in &mut tasks {
        if task.status.active() {
            task.run.interrupted = true;
            task.run.paused = false;
            task.status = TaskStatus::Failed
        }
    }
    trim(&mut tasks);
    tasks
}
pub(super) fn trim(tasks: &mut Vec<TaskInfo>) {
    let mut discard = tasks
        .iter()
        .filter(|t| !t.status.active())
        .count()
        .saturating_sub(MAX_HISTORY);
    tasks.retain(|t| {
        if !t.status.active() && discard > 0 {
            discard -= 1;
            false
        } else {
            true
        }
    });
}

pub(super) fn save(path: &std::path::Path, tasks: Vec<TaskInfo>) -> std::io::Result<()> {
    crate::persistence::save(path, &tasks, "history")
}
