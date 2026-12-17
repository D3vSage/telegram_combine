//! Project-scoped public discovery data and compact terminal statistics.
//! The queue remains the only source of active state and retry inputs.
use crate::queue::{TaskInfo, TaskQueue};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub mod backup;
pub mod export;
pub mod notify;

fn open(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(8))?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS channels(project TEXT, id TEXT, body TEXT NOT NULL, PRIMARY KEY(project,id));
    CREATE TABLE IF NOT EXISTS sightings(project TEXT, id TEXT, run TEXT, source TEXT, seen INTEGER, PRIMARY KEY(project,id,run));
    CREATE TABLE IF NOT EXISTS stats(run TEXT PRIMARY KEY, created INTEGER, body TEXT NOT NULL);")?;
    Ok(db)
}
fn database() -> rusqlite::Result<Connection> {
    open(&crate::profile::root().join("operations.sqlite"))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicChannel {
    id: String,
    username: String,
    title: String,
    members: i64,
    broadcast: bool,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    tags: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    topic: String,
}
impl PublicChannel {
    pub fn new(id: i64, name: &str, title: &str, members: i64, broadcast: bool) -> Self {
        Self {
            id: id.to_string(),
            username: name.to_owned(),
            title: title.to_owned(),
            members,
            broadcast,
            notes: String::new(),
            tags: String::new(),
            language: String::new(),
            topic: String::new(),
        }
    }
}
fn valid(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn insert(
    db: &mut Connection,
    project: &str,
    key: &str,
    source: &str,
    rows: Vec<PublicChannel>,
) -> Result<(), String> {
    let tx = db.transaction().map_err(db_error)?;
    let now = chrono::Utc::now().timestamp_millis();
    for row in rows {
        if !valid(&row.username) {
            continue;
        }
        let json = serde_json::to_string(&row).unwrap();
        tx.execute("INSERT INTO channels VALUES(?1,?2,?3) ON CONFLICT(project,id) DO UPDATE SET body=json_set(channels.body,'$.username',?4,'$.members',?5,'$.title',?6,'$.broadcast',json(?7))",
        params![project,row.id,json,row.username,row.members,row.title,row.broadcast.to_string()]).map_err(db_error)?;
        tx.execute(
            "INSERT OR REPLACE INTO sightings VALUES(?1,?2,?3,?4,?5)",
            params![project, row.id, key, source, now],
        )
        .map_err(db_error)?;
    }
    tx.commit().map_err(db_error)
}

fn db_error(_: rusqlite::Error) -> String {
    "Local database error".into()
}
pub async fn catalog(
    project: String,
    key: String,
    source: String,
    rows: Vec<PublicChannel>,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        insert(
            &mut database().map_err(db_error)?,
            &project,
            &key,
            &source,
            rows,
        )
    })
    .await
    .map_err(|_| "Worker failed")?
}

#[tauri::command]
pub async fn channels(project: String) -> Result<Vec<serde_json::Value>, String> {
    tokio::task::spawn_blocking(move||{
        let db=database().map_err(db_error)?;
        let mut stmt=db.prepare("SELECT json_set(c.body,'$.seen',max(s.seen),'$.runs',json_group_array(s.run),'$.sources',json_group_array(DISTINCT s.source)) FROM channels c JOIN sightings s USING(project,id) WHERE c.project=? GROUP BY c.id ORDER BY max(s.seen) DESC").map_err(db_error)?;
        let mut result=vec![];
        let mut rows=stmt.query([project]).map_err(db_error)?;
        while let Some(row)=rows.next().map_err(db_error)?{
            result.push(serde_json::from_str(&row.get::<_,String>(0).map_err(db_error)?).map_err(|_|"Channel data")?)
        }
        Ok(result)
    }).await.map_err(|_|"Worker failed")?
}

#[tauri::command]
pub fn annotate_channel(project: String, channel: PublicChannel) -> Result<(), String> {
    let n=database().map_err(db_error)?.execute("UPDATE channels SET body=json_set(body,'$.notes',?1,'$.tags',?2,'$.topic',?3,'$.language',?4) WHERE project=?5 AND id=?6",params![channel.notes,channel.tags,channel.topic,channel.language,project,channel.id]).map_err(db_error)?;
    if n == 0 {
        return Err("Channel not found".into());
    }
    Ok(())
}

pub fn completed(path: &Path, mut task: TaskInfo) {
    if path != crate::profile::root().join("task_history.json") {
        return;
    }
    notify::event(&task);
    tokio::task::spawn_blocking(move || {
        let mut reasons = std::collections::BTreeMap::new();
        if let Some(checks) = task.run.checks.take() {
            for reason in checks.failures.values() {
                *reasons.entry(reason.clone()).or_insert(0usize) += 1;
            }
        }
        let mut body = serde_json::to_value(&task).unwrap();
        body["reasons"] = serde_json::json!(reasons);
        if database().and_then(|db|{
            db.execute("INSERT OR REPLACE INTO stats VALUES(?1,?2,?3)",params![task.run.key,task.run.created,body.to_string()])?;
            db.execute("DELETE FROM stats WHERE run IN(SELECT run FROM stats ORDER BY created DESC LIMIT -1 OFFSET 5000)",[])
        }).is_err(){crate::persistence::warn("write")}
    });
}
#[tauri::command]
pub async fn statistics(account: Option<String>) -> Result<Vec<serde_json::Value>, String> {
    tokio::task::spawn_blocking(move||{
        let db=database().map_err(db_error)?;
        let mut stmt=db.prepare("SELECT body FROM stats WHERE ?1 IS NULL OR EXISTS (SELECT 1 FROM json_each(stats.body,'$.run.accounts') WHERE value=?1) ORDER BY created DESC").map_err(db_error)?;
        let mut rows=stmt.query([account]).map_err(db_error)?;
        let mut result=vec![];
        while let Some(row)=rows.next().map_err(db_error)?{
            result.push(serde_json::from_str(&row.get::<_,String>(0).map_err(db_error)?).map_err(|_|"Report data")?)
        }
        Ok(result)
    }).await.map_err(|_|"Worker failed")?
}

#[derive(Serialize, Default)]
pub struct Review {
    missing: usize,
    busy: usize,
    duplicates: usize,
    lines: usize,
    issues: Vec<String>,
}
#[tauri::command]
pub async fn preflight(
    command: String,
    paths: Vec<String>,
    ids: Vec<String>,
    input: Option<String>,
    output: Option<String>,
    queue: tauri::State<'_, TaskQueue>,
) -> Result<Review, String> {
    let active = queue.get_tasks().await;
    tokio::task::spawn_blocking(move || {
        let mut review = Review::default();
        if paths.iter().any(|path| !Path::new(path).exists()) {
            review.issues.push("input".into())
        }
        let storage = crate::accounts::commands::get_storage_pub();
        let busy: std::collections::HashSet<_> = active
            .iter()
            .filter(|t| t.status.active())
            .flat_map(|t| &t.run.accounts)
            .collect();
        for id in ids {
            if busy.contains(&id) {
                review.busy += 1
            }
            if id.contains(['/', '\\', ':'])
                || !storage.json_path(&id).is_file()
                || !storage.session_path(&id).is_file()
            {
                review.missing += 1
            }
        }
        if let Some(ref path) = input {
            match std::fs::read_to_string(path) {
                Ok(s) => {
                    let mut unique = std::collections::HashSet::new();
                    for line in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
                        review.lines += 1;
                        if !unique.insert(line) {
                            review.duplicates += 1
                        }
                    }
                    if review.lines == 0 {
                        review.issues.push("empty".into())
                    }
                }
                Err(_) => review.issues.push("input".into()),
            }
        }
        let output = match command.as_str() {
            "link_checker_start" => Some(crate::link_checker::resolve_output_path(
                output.as_deref().unwrap_or_default(),
            )),
            "global_search_start" => Some(crate::global_search::resolve_output_path(
                output.as_deref().unwrap_or_default(),
            )),
            "username_checker_start" => Some(crate::username_checker::resolve_output_path(
                output.as_deref().unwrap_or_default(),
            )),
            _ => output.map(std::path::PathBuf::from),
        };
        if let Some(dest) = output {
            let path = dest.to_string_lossy().to_string();
            let dest = Path::new(&path);
            if input.as_ref().is_some_and(|p| {
                p == &path
                    || dest.exists() && dest.canonicalize().ok() == Path::new(p).canonicalize().ok()
            }) {
                review.issues.push("same".into())
            }
            let parent = if dest.is_dir() {
                dest
            } else {
                dest.parent().unwrap_or(Path::new("."))
            };
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            if path.trim().is_empty()
                || dest.metadata().is_ok_and(|m| m.permissions().readonly())
                || !parent.is_dir()
            {
                review.issues.push("output".into())
            } else {
                let temp = parent.join(format!(".combine-{}.tmp", uuid::Uuid::new_v4()));
                if std::fs::File::create_new(&temp)
                    .and_then(|f| {
                        drop(f);
                        std::fs::remove_file(temp)
                    })
                    .is_err()
                {
                    review.issues.push("output".into())
                }
            }
        }
        review
    })
    .await
    .map_err(|_| "Preflight failed".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refresh_public_channels_preserves_notes_and_separates_projects() {
        let mut db = open(Path::new(":memory:")).unwrap();
        let mut channel = PublicChannel::new(1, "public_name", "Title", 100, true);
        channel.notes = "private".into();
        insert(&mut db, "team", "1", "global_search", vec![channel]).unwrap();
        for project in ["team", "other"] {
            insert(
                &mut db,
                project,
                "2",
                "link_checker",
                vec![
                    PublicChannel::new(1, "changed", "New", 200, false),
                    PublicChannel::new(2, "+private", "Private", 0, false),
                ],
            )
            .unwrap();
        }
        let count: i64 = db
            .query_row("SELECT count(*) FROM channels", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2);
        let count: i64 = db
            .query_row("SELECT count(*) FROM sightings", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 3);
        let body: String = db
            .query_row("SELECT body FROM channels WHERE project='team'", [], |r| {
                r.get(0)
            })
            .unwrap();
        let row: PublicChannel = serde_json::from_str(&body).unwrap();
        assert_eq!(row.notes, "private");
        assert_eq!(row.username, "changed");
        assert!(!row.broadcast);
    }
}
