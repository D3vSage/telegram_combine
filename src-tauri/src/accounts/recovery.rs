//! Local-only review. Reading a duplicate group never changes the profile.
use super::{
    commands::{get_storage_pub, invalidate_accounts_cache},
    session::{AccountJson, TelethonSession},
    storage::AccountStorage,
};
use crate::file_ops::{plain, safe_id};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
};
static CHANGE: Mutex<()> = Mutex::new(());

#[derive(serde::Serialize)]
pub struct Review {
    same_session: Vec<Vec<String>>,
    same_user: Vec<Vec<String>>,
    files: BTreeMap<String, Vec<String>>,
    trash: Vec<String>,
}

fn inspect(store: &AccountStorage, bin: &Path) -> io::Result<Review> {
    let mut keys = BTreeMap::new();
    let mut users = BTreeMap::new();
    let mut files = BTreeMap::new();
    for item in fs::read_dir(store.session_json_dir())? {
        let p = item?.path();
        if p.extension().and_then(|v| v.to_str()) != Some("session") {
            continue;
        }
        let Some(id) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        safe_id(id)?;
        plain(&p)?;
        if let Ok(session) = TelethonSession::from_file(&p) {
            if !session.auth_key.is_empty() {
                keys.entry(session.auth_key)
                    .or_insert_with(Vec::new)
                    .push(id.to_owned());
            }
        }
        if let Ok(json) = AccountJson::from_file(&store.json_path(id)) {
            if json.user_id != 0 {
                users
                    .entry(json.user_id)
                    .or_insert_with(Vec::new)
                    .push(id.to_owned());
            }
        }
        let mut names = vec![".session".to_string()];
        if store.json_path(id).is_file() {
            names.push(".json".into())
        }
        if store.tdata_dir(id).is_dir() {
            names.push("TData".into())
        }
        files.insert(id.to_owned(), names);
    }
    let mut trash = vec![];
    if bin.try_exists()? {
        for item in fs::read_dir(bin)? {
            let dir = item?.path();
            if dir.is_dir() {
                trash.push(dir.file_name().unwrap().to_string_lossy().to_string());
            }
        }
    }
    let grouped = |g: &Vec<String>| g.len() > 1;
    Ok(Review {
        same_session: keys.into_values().filter(grouped).collect(),
        same_user: users.into_values().filter(grouped).collect(),
        files,
        trash,
    })
}

// A conflict never selects a winner or mutates a file. Only local row IDs cross IPC.
fn conflicts(store: &AccountStorage, ids: Vec<String>) -> io::Result<Vec<Vec<String>>> {
    use std::collections::BTreeSet;
    let mut keys = BTreeMap::new();
    let mut users = BTreeMap::new();
    for id in ids {
        safe_id(&id)?;
        let path = store.session_path(&id);
        if path.try_exists()? {
            plain(&path)?;
        }
        if let Ok(session) = TelethonSession::from_file(&path) {
            if !session.auth_key.is_empty() {
                keys.entry(session.auth_key)
                    .or_insert_with(Vec::new)
                    .push(id.clone());
            }
        }
        if let Ok(json) = AccountJson::from_file(&store.json_path(&id)) {
            if json.user_id > 0 {
                users.entry(json.user_id).or_insert_with(Vec::new).push(id);
            }
        }
    }
    Ok(keys
        .into_values()
        .chain(users.into_values())
        .filter(|g| g.len() > 1)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect())
}

#[tauri::command]
pub async fn selection_conflicts(ids: Vec<String>) -> Result<Vec<Vec<String>>, String> {
    if ids.len() < 2 {
        return Ok(vec![]);
    }
    tokio::task::spawn_blocking(move || conflicts(&get_storage_pub(), ids))
        .await
        .map_err(|_| "selection check failed".to_owned())?
        .map_err(|e| e.to_string())
}

fn bin() -> PathBuf {
    crate::profile::root().join("recycle")
}
#[tauri::command]
pub async fn review_accounts() -> Result<Review, String> {
    tokio::task::spawn_blocking(|| inspect(&get_storage_pub(), &bin()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

// Keep the same ID in the recycle directory. Never replace an earlier backup.
fn transfer(store: &AccountStorage, bin: &Path, id: &str, restore: bool) -> io::Result<()> {
    safe_id(id)?;
    fs::create_dir_all(bin)?;
    plain(bin)?;
    let dir = bin.join(id);
    if restore {
        plain(&dir)?;
    } else if dir.try_exists()? {
        return Err(io::Error::other("backup exists"));
    }
    plain(&store.session_json_dir())?;
    plain(&store.tdatas_dir())?;
    let mut plan = Vec::new();
    for (live, name) in [
        (store.session_path(id), "account.session"),
        (store.json_path(id), "account.json"),
        (store.tdata_dir(id), "tdata"),
    ] {
        let backup = dir.join(name);
        let (src, dst) = if restore {
            (backup, live)
        } else {
            (live, backup)
        };
        if restore && fs::symlink_metadata(&dst).is_ok() {
            return Err(io::Error::other("account already exists"));
        }
        if src.try_exists()? {
            plain(&src)?;
            plan.push((src, dst));
        }
    }
    if plan.is_empty() {
        return Err(io::Error::other("no files found"));
    }
    if !restore {
        fs::create_dir(&dir)?
    }
    for (index, (src, dst)) in plan.iter().enumerate() {
        if let Err(e) = fs::rename(src, dst) {
            for (a, b) in plan[..index].iter().rev() {
                fs::rename(b, a).map_err(|err| {
                    io::Error::other(format!("partial move, check recycle: {err}"))
                })?;
            }
            if !restore {
                fs::remove_dir(&dir)?
            }
            return Err(e);
        }
    }
    if restore {
        fs::remove_dir(dir)?
    }
    Ok(())
}

#[derive(serde::Serialize)]
pub struct Outcome {
    moved: usize,
    errors: Vec<String>,
}

async fn change(ids: Vec<String>, restore: bool) -> Result<Outcome, String> {
    tokio::task::spawn_blocking(move || {
        let _guard = CHANGE.lock().map_err(|e| e.to_string())?;
        let store = get_storage_pub();
        let mut report = Outcome {
            moved: 0,
            errors: vec![],
        };
        for id in ids {
            match transfer(&store, &bin(), &id, restore) {
                Ok(()) => report.moved += 1,
                Err(e) => report.errors.push(format!("{id}: {e}")),
            }
        }
        invalidate_accounts_cache();
        Ok(report)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn delete_accounts(ids: Vec<String>) -> Result<Outcome, String> {
    change(ids, false).await
}
#[tauri::command]
pub async fn restore_account(id: String) -> Result<Outcome, String> {
    change(vec![id], true).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_review_preserves_distinct_sessions_and_restore_refuses_conflicts() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let s = AccountStorage::new(&dir.join("accounts"));
        let b = dir.join("trash");
        for (id, key) in [("a", 1), ("b", 2), ("c", 2)] {
            TelethonSession {
                dc_id: 2,
                server_address: "localhost".into(),
                port: 443,
                auth_key: vec![key; 256],
            }
            .to_file(&s.session_path(id))
            .unwrap();
            AccountJson {
                user_id: 42,
                ..Default::default()
            }
            .to_file(&s.json_path(id))
            .unwrap();
        }
        let groups = conflicts(&s, vec!["a".into(), "b".into(), "c".into()]).unwrap();
        assert_eq!(groups.len(), 2);
        assert!(conflicts(&s, vec!["a".into()]).unwrap().is_empty());
        let bytes = fs::read(s.session_path("a")).unwrap();
        for _ in 0..4 {
            let r = inspect(&s, &b).unwrap();
            assert_eq!(r.same_user[0].len(), 3);
            assert_eq!(r.same_session[0].len(), 2);
        }
        transfer(&s, &b, "a", false).unwrap();
        fs::write(s.json_path("a"), "keep").unwrap();
        assert!(transfer(&s, &b, "a", true).is_err());
        assert_eq!(fs::read(s.json_path("a")).unwrap(), b"keep");
        fs::remove_file(s.json_path("a")).unwrap();
        transfer(&s, &b, "a", true).unwrap();
        assert_eq!(fs::read(s.session_path("a")).unwrap(), bytes);
        fs::remove_dir_all(dir).unwrap();
    }
}
