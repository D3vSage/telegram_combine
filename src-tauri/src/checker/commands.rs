// tauri command wrappers for checker functionality

use super::scan;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tauri::Emitter;
use tauri::{AppHandle, Manager};

use super::runner::{self, CheckerOptions};
use crate::file_ops::{copy_new, copy_tree, plain};
use crate::i18n::t_with;
use crate::queue::TaskQueue;

#[derive(Default)]
pub struct Preparation {
    cancel: Mutex<Option<(Arc<AtomicBool>, Arc<tokio::sync::Notify>)>>,
    releasing: AtomicBool,
    results: Mutex<Option<Arc<scan::Workspace>>>,
}

impl Preparation {
    pub fn busy(&self) -> bool {
        self.releasing.load(Ordering::Acquire)
            || self.cancel.lock().unwrap().is_some()
            || self.results.lock().unwrap().is_some()
    }
}

#[tauri::command]
pub fn checker_cancel_prepare(state: tauri::State<'_, Preparation>) {
    if let Some((flag, wake)) = state.cancel.lock().unwrap().as_ref() {
        wake.notify_one();
        flag.store(true, Ordering::Release)
    }
}

#[tauri::command]
pub async fn checker_release(state: tauri::State<'_, Preparation>) -> Result<(), String> {
    if state.releasing.swap(true, Ordering::AcqRel) {
        return Err("Cleanup in progress".into());
    }
    let workspace = state.results.lock().unwrap().take();
    let result = tokio::task::spawn_blocking(move || drop(workspace)).await;
    state.releasing.store(false, Ordering::Release);
    result.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn checker_start(
    project: Option<String>,
    folders: Vec<String>,
    options: CheckerOptions,
    app_handle: AppHandle,
    state: tauri::State<'_, Preparation>,
) -> Result<usize, String> {
    let flag = Arc::new(AtomicBool::new(false));
    let wake = Arc::new(tokio::sync::Notify::new());
    {
        let mut token = state.cancel.lock().unwrap();
        if state.releasing.load(Ordering::Acquire)
            || token.is_some()
            || state.results.lock().unwrap().is_some()
        {
            return Err("Close existing results first".into());
        }
        *token = Some((flag.clone(), wake.clone()));
    }
    let app = app_handle.clone();
    let cancel = flag.clone();
    let prepared = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
        let workspace = scan::Workspace::create(&crate::profile::root().join("checker-work"))?;
        let paths = scan::prepare(folders, &workspace, &cancel, &|n| {
            let _ = app.emit("checker-progress", n);
        })?;
        Ok((workspace, paths))
    })
    .await;
    let (workspace, paths) = match prepared
        .map_err(|e| e.to_string())
        .and_then(|v| v.map_err(|e| e.to_string()))
    {
        Ok(pair) => pair,
        Err(error) => {
            state.cancel.lock().unwrap().take();
            return Err(error);
        }
    };
    let total = paths.len();
    let queue: tauri::State<'_, TaskQueue> = app_handle.state();
    let id = uuid::Uuid::new_v4().to_string();
    let registration = tokio::select! {
        biased;
        _=wake.notified()=>{
            queue.stop_task(&id).await;
            Err("Cancelled".to_owned())
        }
        result=queue.register_for(&[],project,id.clone(),"checker".into(),t_with("checker_task_name",&[("count",&total.to_string())]))=>result
    };
    let workspace = Arc::new(workspace);
    {
        let mut current = state.cancel.lock().unwrap();
        current.take();
        if registration.is_ok() && !flag.load(Ordering::Acquire) {
            *state.results.lock().unwrap() = Some(workspace.clone());
        }
    }
    let registration = registration?;
    if flag.load(Ordering::Acquire) {
        queue.stop_task(&id).await;
        return Err("Cancelled".into());
    }
    let _ = app_handle.emit("checker-prepared", total);
    let app = app_handle.clone();
    tokio::spawn(async move {
        let status =
            runner::run_checker(paths, options, app.clone(), registration.token.clone()).await;
        drop(workspace);
        let queue: tauri::State<'_, TaskQueue> = app.state();
        queue.finish_status(&id, status).await;
        drop(registration);
    });
    Ok(total)
}

#[derive(serde::Deserialize)]
pub struct CheckerAccountForSort {
    source_path: String,
    spamblock: String,
    nft_tags: Vec<String>,
    phone888: bool,
    channels: Vec<serde_json::Value>,
    nft_gifts: Vec<String>,
    premium: bool,
    seed_found: bool,
    pass_files: Vec<String>,
    #[serde(default)]
    channel_balances: Vec<serde_json::Value>,
    #[serde(default)]
    id: i64,
}

#[tauri::command]
pub async fn checker_sort_results(
    accounts: Vec<serde_json::Value>,
    dest_path: String,
) -> Result<Vec<SortRow>, String> {
    tokio::task::spawn_blocking(move || sort(accounts, Path::new(&dest_path)))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
pub struct SortRow {
    status: &'static str,
    errors: Vec<String>,
}

fn sort(accounts: Vec<serde_json::Value>, dest: &Path) -> Result<Vec<SortRow>, String> {
    let dest = dest.canonicalize().map_err(|e| e.to_string())?;
    if !dest.is_dir() {
        return Err("Expected destination directory".into());
    }
    let batch = dest.join(format!("export-{}", uuid::Uuid::new_v4()));
    let categories: Vec<(
        &str,
        Box<dyn Fn(&CheckerAccountForSort) -> bool + Send + Sync>,
    )> = vec![
        (
            "With_NFT_Tags",
            Box::new(|a: &CheckerAccountForSort| !a.nft_tags.is_empty()),
        ),
        ("With_888", Box::new(|a: &CheckerAccountForSort| a.phone888)),
        (
            "With_Channels",
            Box::new(|a: &CheckerAccountForSort| !a.channels.is_empty()),
        ),
        (
            "With_NFT_Gifts",
            Box::new(|a: &CheckerAccountForSort| !a.nft_gifts.is_empty()),
        ),
        ("Premium", Box::new(|a: &CheckerAccountForSort| a.premium)),
        (
            "With_Seed",
            Box::new(|a: &CheckerAccountForSort| a.seed_found),
        ),
        (
            "With_Pass_Files",
            Box::new(|a: &CheckerAccountForSort| !a.pass_files.is_empty()),
        ),
        (
            "With_Channel_Balances",
            Box::new(|a: &CheckerAccountForSort| !a.channel_balances.is_empty()),
        ),
        (
            "Temp_Spamblock",
            Box::new(|a: &CheckerAccountForSort| a.spamblock == "temp_geo"),
        ),
        (
            "Perm_Spamblock",
            Box::new(|a: &CheckerAccountForSort| a.spamblock == "perm"),
        ),
        (
            "Frozen",
            Box::new(|a: &CheckerAccountForSort| a.spamblock == "frozen"),
        ),
        // Valid_No_Restrictions: only clean accounts that don't have any special attributes
        (
            "Valid_No_Restrictions",
            Box::new(|a: &CheckerAccountForSort| {
                a.spamblock == "none"
                    && a.nft_tags.is_empty()
                    && !a.phone888
                    && a.channels.is_empty()
                    && a.nft_gifts.is_empty()
                    && !a.premium
                    && !a.seed_found
                    && a.pass_files.is_empty()
                    && a.channel_balances.is_empty()
            }),
        ),
    ];

    let parsed: Vec<_> = accounts
        .into_iter()
        .map(serde_json::from_value::<CheckerAccountForSort>)
        .collect();
    for a in parsed.iter().flatten() {
        if a.source_path.is_empty() {
            continue;
        }
        if let Ok(source) = Path::new(&a.source_path).canonicalize() {
            if dest.starts_with(&source) {
                return Err("Output directory inside source".into());
            }
        }
    }
    std::fs::create_dir(&batch).map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    for (index, entry) in parsed.into_iter().enumerate() {
        let a = match entry {
            Ok(a) => a,
            Err(e) => {
                rows.push(SortRow {
                    status: "failed",
                    errors: vec![e.to_string()],
                });
                continue;
            }
        };
        let mut errors = vec![];
        let mut written = false;
        for (name, predicate) in &categories {
            if !predicate(&a) {
                continue;
            }
            // Independent directories also isolate identical names and Windows case aliases.
            let dir = batch.join(name).join(format!("account-{}", index + 1));
            if let Err(e) = save_one(&a, &dir, &mut written) {
                errors.push(format!("{name}: {e}"))
            }
        }
        let status = match (written, errors.is_empty()) {
            (true, true) => "saved",
            (true, false) => "partial",
            (false, true) => "skipped",
            (false, false) => "failed",
        };
        rows.push(SortRow { status, errors });
    }
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(&batch).spawn();
    Ok(rows)
}

fn save_one(a: &CheckerAccountForSort, dir: &Path, written: &mut bool) -> Result<(), String> {
    use crate::accounts::session::TelethonSession;
    use crate::converter::tdata::{self, TDataAccount};
    if a.source_path.is_empty() {
        return Err("Missing source".into());
    }
    let src = Path::new(&a.source_path);
    let meta = plain(src).map_err(|e| e.to_string())?;
    let sessions = dir.join("sessions");
    let tdatas = dir.join("tdatas");
    std::fs::create_dir_all(&sessions).map_err(|e| e.to_string())?;
    std::fs::create_dir(&tdatas).map_err(|e| e.to_string())?;
    if meta.is_file() && src.extension().is_some_and(|x| x == "session") {
        copy_new(
            src,
            &sessions.join(src.file_name().ok_or("missing filename")?),
        )
        .map_err(|e| e.to_string())?;
        *written = true;
        if a.id == 0 {
            return Err("Missing user ID for conversion".into());
        }
        let session = TelethonSession::from_file(src)?;
        tdata::write_tdata(
            &tdatas.join("tdata"),
            &TDataAccount {
                user_id: a.id,
                dc_id: session.dc_id,
                auth_key: session.auth_key,
            },
        )?;
    } else if meta.is_dir() {
        // Never include siblings of the selected TData directory.
        let out = tdatas.join("tdata");
        if let Err(e) = copy_tree(src, &out) {
            if out.exists() {
                *written = true;
            }
            return Err(e.to_string());
        }
        *written = true;
        let entries = tdata::parse_tdata(src)?;
        if entries.is_empty() {
            return Err("No sessions in TData".into());
        }
        for (i, item) in entries.iter().enumerate() {
            let session = TelethonSession {
                dc_id: item.dc_id,
                server_address: crate::converter::dc_host_from_config(item.dc_id),
                port: 443,
                auth_key: item.auth_key.clone(),
            };
            session.to_file(&sessions.join(format!("{}.session", i + 1)))?;
        }
    } else {
        return Err("Unsupported source".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sort_accounts_for_every_row_and_never_overwrites() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&root).unwrap();
        let input = root.join("missing.session");
        let row = serde_json::json!({"source_path":input,"spamblock":"none","nft_tags":[],"phone888":false,"channels":[],"nft_gifts":[],"premium":false,"seed_found":false,"pass_files":[]});
        let mut skipped = row.clone();
        skipped["spamblock"] = "unknown".into();
        let report = sort(vec![row.clone(), skipped, serde_json::Value::Null], &root).unwrap();
        assert_eq!(
            report.iter().map(|r| r.status).collect::<Vec<_>>(),
            ["failed", "skipped", "failed"]
        );
        std::fs::write(input, "fixture").unwrap();
        for _ in 0..2 {
            let report = sort(vec![row.clone(), row.clone()], &root).unwrap();
            assert!(report.iter().all(|r| r.status == "partial"));
        }
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 4);
        std::fs::remove_dir_all(root).unwrap();
    }
}
