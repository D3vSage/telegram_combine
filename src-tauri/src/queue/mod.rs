pub mod validate;

mod history;
mod task;

use history::{load, trim};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
};
pub use task::{Checks, Run, TaskInfo, TaskStatus};
use tokio::sync::Notify;

struct Control {
    token: Arc<AtomicBool>,
}
#[derive(Default)]
struct State {
    tasks: Vec<TaskInfo>,
    active: HashMap<String, Control>,
}

#[derive(Clone)]
pub struct TaskQueue {
    capacity: usize,
    changed: Arc<Notify>,
    state: Arc<Mutex<State>>,
    writer: Arc<tokio::sync::Mutex<()>>,
    writes: Arc<AtomicUsize>,
    path: PathBuf,
}

pub struct Registration {
    queue: TaskQueue,
    id: String,
    pub token: Arc<AtomicBool>,
}
impl State {
    fn active_task(&mut self, id: &str) -> Option<&mut TaskInfo> {
        self.tasks
            .iter_mut()
            .rev()
            .find(|t| t.id == id && t.status.active())
    }
    fn set_status(&mut self, id: &str, status: TaskStatus) {
        if let Some(task) = self.tasks.iter_mut().rev().find(|task| task.id == id) {
            task.status = status;
        }
    }
}

impl Registration {
    async fn acquire(&mut self) -> bool {
        loop {
            let notified = self.queue.changed.notified();
            {
                let mut state = self.queue.state.lock().unwrap();
                if !self.token.load(Ordering::Acquire) {
                    return false;
                }
                let occupied = state
                    .tasks
                    .iter()
                    .filter(|t| t.status.active() && t.run.started > 0)
                    .count();
                // Stable FIFO order within each priority. A paused waiter holds no slot.
                let next = state
                    .tasks
                    .iter()
                    .filter(|t| t.status == TaskStatus::Queued && !t.run.paused)
                    .min_by_key(|t| std::cmp::Reverse(t.run.priority));
                if occupied < self.queue.capacity && next.is_some_and(|t| t.id == self.id) {
                    let t = state.active_task(&self.id).unwrap();
                    t.run.started = chrono::Utc::now().timestamp_millis();
                    t.status = TaskStatus::Running;
                    drop(state);
                    self.queue.changed.notify_waiters();
                    self.queue.persist();
                    return true;
                }
            }
            notified.await;
        }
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
            capacity: concurrency.max(1),
            changed: Default::default(),
            state: Arc::new(Mutex::new(State {
                tasks,
                ..Default::default()
            })),
            writer: Default::default(),
            writes: Default::default(),
            path,
        }
    }
    pub(crate) fn restore_guard(&self) -> Result<impl Drop + '_, String> {
        let guard = self.state.lock().unwrap();
        if !guard.active.is_empty() || self.writes.load(Ordering::Acquire) > 0 {
            return Err("Queue busy".into());
        }
        Ok(guard)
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
        mut run: Run,
    ) -> Result<Registration, String> {
        let mut state = self.state.lock().unwrap();
        if state.active.contains_key(&id) {
            return Err("Task already active".into());
        }
        let token = Arc::new(AtomicBool::new(true));

        let ids: std::collections::HashSet<_> = run.accounts.iter().collect();
        if ids.len() != run.accounts.len() {
            return Err("Duplicate account".into());
        }
        if state
            .tasks
            .iter()
            .any(|t| t.status.active() && t.run.accounts.iter().any(|id| ids.contains(id)))
        {
            return Err("Аккаунт уже занят другой задачей / Account already busy".into());
        }
        run.key = uuid::Uuid::new_v4().to_string();
        run.created = chrono::Utc::now().timestamp_millis();

        state.active.insert(
            id.clone(),
            Control {
                token: token.clone(),
            },
        );
        state.tasks.push(TaskInfo {
            id: id.clone(),
            kind,
            description,
            status: TaskStatus::Queued,
            run,
        });
        drop(state);
        self.persist();
        Ok(Registration {
            queue: self.clone(),
            id,
            token,
        })
    }

    #[cfg(test)]
    pub async fn register_task(
        &self,
        id: String,
        kind: String,
        description: String,
    ) -> Result<Registration, String> {
        self.register_for(&[], None, id, kind, description).await
    }
    pub async fn register_for(
        &self,
        accounts: &[String],
        project: Option<String>,
        id: String,
        kind: String,
        description: String,
    ) -> Result<Registration, String> {
        let mut job = self.reserve(
            id,
            kind,
            description,
            Run {
                accounts: accounts.to_vec(),
                project: project.unwrap_or_default(),
                ..Default::default()
            },
        )?;
        if !job.acquire().await {
            return Err("Task cancelled".into());
        }
        Ok(job)
    }

    pub fn enqueue<F, Fut>(
        &self,
        run: Run,
        id: String,
        kind: String,
        description: String,
        work: F,
    ) -> Result<(), String>
    where
        F: FnOnce(Arc<AtomicBool>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = TaskStatus> + Send + 'static,
    {
        let mut job = self.reserve(id, kind, description, run)?;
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
        state.set_status(id, if stopped { TaskStatus::Stopped } else { status });
        let task = state.tasks.iter_mut().rev().find(|t| t.id == id).unwrap();
        task.run.pause(false);
        task.run.ended = chrono::Utc::now().timestamp_millis();
        if task.status == TaskStatus::Done
            && matches!(task.kind.as_str(), "link_checker" | "global_search")
            && (task.run.errors > 0 || task.run.processed < task.run.total)
        {
            task.status = if task.run.processed > task.run.errors {
                TaskStatus::Partial
            } else {
                TaskStatus::Failed
            };
        }
        let finished = task.clone();
        trim(&mut state.tasks);
        drop(state);
        self.changed.notify_waiters();
        crate::operations::completed(&self.path, finished);
        self.persist();
    }
    fn persist(&self) {
        if self.writes.fetch_add(1, Ordering::AcqRel) > 0 {
            return;
        }
        let queue = self.clone();
        tokio::spawn(async move {
            // Snapshot under the writer lock so a delayed write cannot restore stale history.
            let _guard = queue.writer.lock().await;
            loop {
                let pending = queue.writes.load(Ordering::Acquire);
                let tasks = queue.get_tasks().await;
                let path = queue.path.clone();
                if !matches!(
                    tokio::task::spawn_blocking(move || history::save(&path, tasks)).await,
                    Ok(Ok(()))
                ) {
                    crate::persistence::warn("write");
                }
                if queue.writes.fetch_sub(pending, Ordering::AcqRel) == pending {
                    break;
                }
            }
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
        self.stop_run(id, None)
    }
    fn stop_run(&self, id: &str, key: Option<String>) -> bool {
        let mut state = self.state.lock().unwrap();
        if key.is_some_and(|k| state.active_task(id).is_none_or(|t| t.run.key != k)) {
            return false;
        }
        let Some(control) = state.active.get(id) else {
            return false;
        };
        control.token.store(false, Ordering::Release);
        self.changed.notify_waiters();
        state.set_status(id, TaskStatus::Stopping);
        true
    }

    pub async fn catalog(
        &self,
        id: &str,
        rows: Vec<crate::operations::PublicChannel>,
    ) -> Result<(), String> {
        let (project, key, source) = {
            let mut state = self.state.lock().unwrap();
            let t = state.active_task(id).ok_or("Task closed")?;
            (t.run.project.clone(), t.run.key.clone(), t.kind.clone())
        };
        crate::operations::catalog(project, key, source, rows).await
    }
    pub async fn checkpoint(&self, id: &str) -> bool {
        let since = tokio::time::Instant::now();
        loop {
            let notified = self.changed.notified();
            let (paused, delay) = {
                let mut state = self.state.lock().unwrap();
                let Some(t) = state.active_task(id) else {
                    return false;
                };
                if t.status == TaskStatus::Stopping {
                    return false;
                }
                (
                    t.run.paused,
                    std::time::Duration::from_secs(t.run.extra_delay.min(60)),
                )
            };
            if paused {
                notified.await;
                continue;
            }
            if since.elapsed() >= delay {
                return true;
            }
            tokio::select! {
                _=notified=>{},
                _=tokio::time::sleep_until(since+delay)=>{},
            }
        }
    }
    pub fn update(&self, id: &str, f: impl FnOnce(&mut Run)) {
        let mut state = self.state.lock().unwrap();
        if let Some(task) = state.active_task(id) {
            f(&mut task.run);
            if task.run.processed % 10 == 0 || task.run.processed == task.run.total {
                drop(state);
                self.persist()
            }
        }
    }
    pub fn record_check(&self, id: &str, item: String, error: Option<String>) {
        self.update(id, |r| {
            if let Some(c) = &mut r.checks {
                if let Some(msg) = error {
                    c.failures.insert(item.clone(), msg);
                }
                c.completed.insert(item);
                r.processed = c.completed.len();
                r.errors = c.failures.len();
            }
        })
    }
    fn adjust(
        &self,
        key: &str,
        pause: Option<bool>,
        priority: Option<i8>,
        extra_delay: Option<u64>,
    ) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        let t = state
            .tasks
            .iter_mut()
            .find(|t| {
                t.run.key == key && matches!(t.status, TaskStatus::Queued | TaskStatus::Running)
            })
            .ok_or("Task no longer active")?;
        if t.status == TaskStatus::Running
            && (priority.is_some()
                || !matches!(
                    t.kind.as_str(),
                    "validate" | "proxy_validate" | "link_checker" | "global_search"
                ))
        {
            return Err("Operation unsupported at this stage".into());
        }
        if let Some(v) = extra_delay {
            if !matches!(
                t.kind.as_str(),
                "validate" | "proxy_validate" | "link_checker" | "global_search"
            ) {
                return Err("Delay unsupported".into());
            }
            t.run.extra_delay = v.min(60);
        }
        if let Some(v) = pause {
            t.run.pause(v)
        }
        if let Some(v) = priority {
            t.run.priority = v.clamp(-1, 1)
        }
        drop(state);
        self.changed.notify_waiters();
        self.persist();
        Ok(())
    }
    // Dashboard polls only these four fields. Avoid cloning per-item retry sets.
    pub fn summaries(&self) -> Vec<TaskInfo> {
        let state = self.state.lock().unwrap();
        state
            .tasks
            .iter()
            .map(|t| TaskInfo {
                id: t.id.clone(),
                kind: t.kind.clone(),
                description: t.description.clone(),
                status: t.status,
                run: Run::default(),
            })
            .collect()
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

#[tauri::command]
pub async fn adjust_task(
    key: String,
    pause: Option<bool>,
    priority: Option<i8>,
    extra_delay: Option<u64>,
    queue: tauri::State<'_, TaskQueue>,
) -> Result<(), String> {
    queue.adjust(&key, pause, priority, extra_delay)
}

#[tauri::command]
pub async fn stop_task(
    key: Option<String>,
    task_id: String,
    queue: tauri::State<'_, TaskQueue>,
) -> Result<bool, String> {
    Ok(queue.stop_run(&task_id, key))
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
            Run::default(),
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
        let mut tasks: Vec<_> = (0..55)
            .map(|id| TaskInfo {
                id: id.to_string(),
                kind: "local".into(),
                description: String::new(),
                run: Run::default(),
                status: match id {
                    0 => TaskStatus::Stopping,
                    1 => TaskStatus::Queued,
                    2 => TaskStatus::Running,
                    _ => TaskStatus::Partial,
                },
            })
            .collect();
        trim(&mut tasks);
        assert_eq!(tasks.len(), 53);
        assert!(tasks[..3].iter().all(|task| task.status.active()));
        assert_eq!(tasks[3].id, "5");
        assert_eq!(tasks.last().unwrap().id, "54");
    }

    #[test]
    fn task_status_wire_values_and_outcomes_are_stable() {
        use TaskStatus::*;
        let states = [
            Queued, Running, Stopping, Finished, Done, Partial, Failed, Stopped,
        ];
        let wire =
            r#"["Queued","Running","Stopping","Finished","Done","Partial","Failed","Stopped"]"#;
        assert_eq!(serde_json::to_string(&states).unwrap(), wire);
        assert_eq!(
            serde_json::from_str::<Vec<TaskStatus>>(wire).unwrap(),
            states
        );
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
        assert_eq!(
            q.get_tasks().await.last().unwrap().status,
            TaskStatus::Stopping
        );
        drop(second);
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while q.active_count() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let tasks = load(&q.path);
        assert_eq!(tasks[0].status, TaskStatus::Done);
        assert_eq!(tasks[1].status, TaskStatus::Stopped);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod control_tests {
    use super::*;
    #[tokio::test]
    async fn pause_priority_busy_and_stop_at_checkpoint() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let q = TaskQueue::at(1, dir.join("tasks.json"));
        let run = Run {
            accounts: vec!["A".into()],
            ..Default::default()
        };
        let mut first = q
            .reserve("a".into(), "validate".into(), "".into(), run.clone())
            .unwrap();
        assert!(q
            .reserve("b".into(), "validate".into(), "".into(), run)
            .is_err());
        let mut second = q
            .reserve("b".into(), "validate".into(), "".into(), Run::default())
            .unwrap();
        let key = q.get_tasks().await[1].run.key.clone();
        q.adjust(&key, None, Some(1), None).unwrap();
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(2), second.acquire())
                .await
                .unwrap()
        );
        q.adjust(&key, Some(true), None, None).unwrap();
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(10), q.checkpoint("b"))
                .await
                .is_err()
        );
        q.adjust(&key, Some(false), None, None).unwrap();
        assert!(q.checkpoint("b").await);
        q.adjust(&key, None, None, Some(5)).unwrap();
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(10), q.checkpoint("b"))
                .await
                .is_err()
        );
        q.adjust(&key, None, None, Some(0)).unwrap();
        assert!(q.checkpoint("b").await);
        assert!(!q.stop_run("b", Some("stale".into())));
        q.adjust(&key, Some(true), None, None).unwrap();
        assert!(q.stop_task("b").await);
        assert!(!q.checkpoint("b").await);
        drop(second);
        assert!(first.acquire().await);
        drop(first);
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while q.active_count() > 0 {
                tokio::task::yield_now().await
            }
        })
        .await
        .unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
