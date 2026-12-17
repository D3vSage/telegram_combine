pub mod validate;

use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};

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
    fn active(self) -> bool {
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
const MAX_HISTORY: usize = 50;
struct Control {
    token: Arc<AtomicBool>,
    wake: Arc<Notify>,
}
#[derive(Default)]
struct State {
    tasks: Vec<TaskInfo>,
    active: HashMap<String, Control>,
}

#[derive(Clone)]
pub struct TaskQueue {
    semaphore: Arc<Semaphore>,
    state: Arc<Mutex<State>>,
    writer: Arc<tokio::sync::Mutex<()>>,
    writes: Arc<AtomicUsize>,
    path: PathBuf,
}

pub struct Registration {
    queue: TaskQueue,
    id: String,
    pub token: Arc<AtomicBool>,
    wake: Arc<Notify>,
    permit: Option<OwnedSemaphorePermit>,
}
impl Registration {
    async fn acquire(&mut self) -> bool {
        let permit = tokio::select! {
        biased;
        _=self.wake.notified()=>return false,
        permit=self.queue.semaphore.clone().acquire_owned()=>permit.expect("queue semaphore remains open")
        };
        let mut state = self.queue.state.lock().unwrap();
        if !self.token.load(Ordering::Acquire) {
            return false;
        }
        self.permit = Some(permit);
        if let Some(t) = state.tasks.iter_mut().rev().find(|t| t.id == self.id) {
            t.status = TaskStatus::Running
        }
        true
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        // Also release the slot and close history on early return, panic or aborted future.
        self.queue
            .close(&self.id, Some(&self.token), TaskStatus::Failed);
    }
}

impl TaskQueue {
    pub fn new(concurrency: usize) -> Self {
        Self::at(
            concurrency,
            crate::profile::root().join("task_history.json"),
        )
    }
    fn at(concurrency: usize, path: PathBuf) -> Self {
        let tasks = load(&path);
        Self {
            semaphore: Arc::new(Semaphore::new(concurrency.max(1))),
            state: Arc::new(Mutex::new(State {
                tasks,
                ..Default::default()
            })),
            writer: Default::default(),
            writes: Default::default(),
            path,
        }
    }
    pub async fn reload_history(&self) {
        let tasks = load(&self.path);
        let mut state = self.state.lock().unwrap();
        if state.tasks.is_empty() {
            state.tasks = tasks
        }
    }
    fn reserve(
        &self,
        id: String,
        kind: String,
        description: String,
    ) -> Result<Registration, String> {
        let mut state = self.state.lock().unwrap();
        if state.active.contains_key(&id) {
            return Err("Task already active".into());
        }
        let token = Arc::new(AtomicBool::new(true));
        let wake = Arc::new(Notify::new());
        state.active.insert(
            id.clone(),
            Control {
                token: token.clone(),
                wake: wake.clone(),
            },
        );
        state.tasks.push(TaskInfo {
            id: id.clone(),
            kind,
            description,
            status: TaskStatus::Queued,
        });
        Ok(Registration {
            queue: self.clone(),
            id,
            token,
            wake,
            permit: None,
        })
    }

    pub async fn register_task(
        &self,
        id: String,
        kind: String,
        description: String,
    ) -> Result<Registration, String> {
        let mut job = self.reserve(id, kind, description)?;
        if !job.acquire().await {
            return Err("Task cancelled".into());
        }
        Ok(job)
    }

    pub fn enqueue<F, Fut>(
        &self,
        id: String,
        kind: String,
        description: String,
        work: F,
    ) -> Result<(), String>
    where
        F: FnOnce(Arc<AtomicBool>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = TaskStatus> + Send + 'static,
    {
        let mut job = self.reserve(id, kind, description)?;
        tokio::spawn(async move {
            if job.acquire().await {
                let status = work(job.token.clone()).await;
                job.queue.finish_status(&job.id, status).await;
            }
        });
        Ok(())
    }

    fn close(&self, id: &str, owner: Option<&Arc<AtomicBool>>, status: TaskStatus) {
        let mut state = self.state.lock().unwrap();
        let Some(control) = state.active.get(id) else {
            return;
        };
        if owner.is_some_and(|t| !Arc::ptr_eq(t, &control.token)) {
            return;
        }
        let stopped = !control.token.load(Ordering::Acquire);
        state.active.remove(id);
        if let Some(t) = state.tasks.iter_mut().rev().find(|t| t.id == id) {
            t.status = if stopped { TaskStatus::Stopped } else { status };
        }
        trim(&mut state.tasks);
        self.writes.fetch_add(1, Ordering::Release);
        drop(state);
        let queue = self.clone();
        tokio::spawn(async move {
            // Snapshot under the writer lock so a delayed write cannot restore stale history.
            let _guard = queue.writer.lock().await;
            let tasks = queue.get_tasks().await;
            let path = queue.path.clone();
            if !matches!(
                tokio::task::spawn_blocking(move || crate::persistence::save(
                    &path, &tasks, "history"
                ))
                .await,
                Ok(Ok(()))
            ) {
                crate::persistence::warn("write");
            }
            queue.writes.fetch_sub(1, Ordering::Release);
        });
    }
    pub async fn finish_status(&self, id: &str, status: TaskStatus) {
        self.close(id, None, status)
    }
    pub async fn finish_task(&self, id: &str, success: bool) {
        self.finish_status(
            id,
            if success {
                TaskStatus::Done
            } else {
                TaskStatus::Failed
            },
        )
        .await
    }
    pub async fn stop_task(&self, id: &str) -> bool {
        let mut state = self.state.lock().unwrap();
        let Some(control) = state.active.get(id) else {
            return false;
        };
        control.token.store(false, Ordering::Release);
        control.wake.notify_one();
        if let Some(t) = state.tasks.iter_mut().rev().find(|t| t.id == id) {
            t.status = TaskStatus::Stopping
        }
        true
    }
    pub async fn get_tasks(&self) -> Vec<TaskInfo> {
        self.state.lock().unwrap().tasks.clone()
    }
    pub fn counts(&self) -> (u32, u32) {
        let state = self.state.lock().unwrap();
        let queued = state
            .tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Queued)
            .count();
        (queued as u32, (state.active.len() - queued) as u32)
    }
    pub fn active_count(&self) -> u32 {
        let state = self.state.lock().unwrap();
        state.active.len() as u32 + u32::from(self.writes.load(Ordering::Acquire) > 0)
    }
}

fn load(path: &std::path::Path) -> Vec<TaskInfo> {
    let mut tasks: Vec<TaskInfo> = crate::persistence::load(path, "history").unwrap_or_else(|_| {
        crate::persistence::warn("history");
        Vec::new()
    });
    for task in &mut tasks {
        if task.status.active() {
            task.status = TaskStatus::Failed
        }
    }
    trim(&mut tasks);
    tasks
}
fn trim(tasks: &mut Vec<TaskInfo>) {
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

#[tauri::command]
pub async fn stop_task(
    task_id: String,
    queue: tauri::State<'_, TaskQueue>,
) -> Result<bool, String> {
    Ok(queue.stop_task(&task_id).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restart_closes_interrupted_tasks_and_keeps_old_history_format() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("history.json");
        std::fs::write(&path,r#"[{"id":"a","kind":"x","description":"old","status":"Running"},{"id":"b","kind":"x","description":"old","status":"Done"}]"#).unwrap();
        let history = load(&path);
        assert_eq!(history[0].status, TaskStatus::Failed);
        assert_eq!(history[1].status, TaskStatus::Done);
        std::fs::remove_dir_all(root).unwrap()
    }
    #[tokio::test]
    async fn shared_limit_cancellation_and_id_reuse() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let q = TaskQueue::at(1, root.join("history.json"));
        let first = q
            .register_task("one".into(), "test".into(), "first".into())
            .await
            .unwrap();
        let called = Arc::new(AtomicBool::new(false));
        let flag = called.clone();
        q.enqueue(
            "two".into(),
            "test".into(),
            "queued".into(),
            move |_| async move {
                flag.store(true, Ordering::Release);
                TaskStatus::Done
            },
        )
        .unwrap();
        assert_eq!(q.counts(), (1, 1));
        assert!(q.stop_task("two").await);
        assert!(q.stop_task("one").await);
        assert!(!first.token.load(Ordering::Acquire));
        drop(first);
        let next = q
            .register_task("one".into(), "test".into(), "again".into())
            .await
            .unwrap();
        q.finish_status("one", TaskStatus::totals(1, 1)).await;
        drop(next);
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while q.active_count() > 0 {
                tokio::task::yield_now().await
            }
        })
        .await
        .unwrap();
        assert!(!called.load(Ordering::Acquire));
        assert_eq!(
            load(&q.path).iter().map(|t| t.status).collect::<Vec<_>>(),
            [
                TaskStatus::Stopped,
                TaskStatus::Stopped,
                TaskStatus::Partial
            ]
        );
        std::fs::remove_dir_all(root).unwrap()
    }

    #[test]
    fn history_keeps_active_rows_and_only_the_latest_fifty_results() {
        let mut tasks: Vec<_> = (0..55).map(|id| TaskInfo {
            id: id.to_string(),
            kind: "local".into(),
            description: String::new(),
            status: match id {
                0 => TaskStatus::Stopping,
                1 => TaskStatus::Queued,
                2 => TaskStatus::Running,
                _ => TaskStatus::Partial,
            },
        }).collect();
        trim(&mut tasks);
        assert_eq!(tasks.len(), 53);
        assert!(tasks[..3].iter().all(|task| task.status.active()));
        assert_eq!(tasks[3].id, "5");
        assert_eq!(tasks.last().unwrap().id, "54");
    }

    #[test]
    fn task_status_wire_values_and_outcomes_are_stable() {
        use TaskStatus::*;
        let states = [Queued, Running, Stopping, Finished, Done, Partial, Failed, Stopped];
        let wire = r#"["Queued","Running","Stopping","Finished","Done","Partial","Failed","Stopped"]"#;
        assert_eq!(serde_json::to_string(&states).unwrap(), wire);
        assert_eq!(serde_json::from_str::<Vec<TaskStatus>>(wire).unwrap(), states);
        assert_eq!(TaskStatus::totals(0, 0), Failed);
        assert_eq!(TaskStatus::totals(0, 2), Failed);
        assert_eq!(TaskStatus::totals(1, 2), Partial);
        assert_eq!(TaskStatus::totals(2, 0), Done);
    }

    #[tokio::test]
    async fn stale_handle_cannot_finish_a_reused_id() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let q = TaskQueue::at(2, dir.join("history.json"));
        let start = || q.register_task("test".into(), "local".into(), String::new());
        let first = start().await.unwrap();
        assert!(start().await.is_err());
        q.finish_task("test", true).await;
        let second = start().await.unwrap();
        drop(first);
        assert_eq!(q.counts(), (0, 1));
        assert!(q.stop_task("test").await);
        assert_eq!(q.get_tasks().await.last().unwrap().status, TaskStatus::Stopping);
        drop(second);
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while q.active_count() != 0 { tokio::task::yield_now().await; }
        }).await.unwrap();
        let tasks = load(&q.path);
        assert_eq!(tasks[0].status, TaskStatus::Done);
        assert_eq!(tasks[1].status, TaskStatus::Stopped);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
