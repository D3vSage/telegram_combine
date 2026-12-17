//! Fixed local destination, authenticated snapshots, no session files or bot tokens.
//! Restore one section at a time so each commit is atomic within its own store.
use super::{database, db_error};
use crate::{queue::TaskQueue, settings::AppSettings};
use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::PathBuf, sync::Mutex};

static LOCK: Mutex<()> = Mutex::new(());
const HEADER: &[u8] = b"TCB1";
const MAX: u64 = 128 * 1024 * 1024;
type Channel = (String, String, String);
type Sighting = (String, String, String, String, i64);
type Stat = (String, i64, String);
#[derive(Serialize, Deserialize)]
struct Snapshot {
    workspace: String,
    settings: AppSettings,
    channels: Vec<Channel>,
    sightings: Vec<Sighting>,
    stats: Vec<Stat>,
}
fn snapshot(workspace: String) -> Result<Snapshot, String> {
    let mut db = database().map_err(db_error)?;
    let tx = db.transaction().map_err(db_error)?;
    macro_rules! read {
        ($sql:literal,$($col:literal),+) => {{
            let mut stmt=tx.prepare($sql).map_err(db_error)?;
            let rows=stmt.query_map([],|r|Ok(($(r.get($col)?,)+))).map_err(db_error)?;
            rows.collect::<Result<Vec<_>,_>>().map_err(db_error)?
        }}
    }
    let channels = read!("SELECT project,id,body FROM channels", 0, 1, 2);
    let sightings = read!(
        "SELECT project,id,run,source,seen FROM sightings",
        0,
        1,
        2,
        3,
        4
    );
    let stats = read!("SELECT run,created,body FROM stats", 0, 1, 2);
    let settings = crate::settings::for_backup()?;
    Ok(Snapshot {
        workspace,
        settings,
        channels,
        sightings,
        stats,
    })
}
fn cipher(password: &str, salt: &[u8]) -> Result<Aes256Gcm, String> {
    if password.chars().count() < 12 {
        return Err("Password needs 12+ characters".into());
    }
    let key = registrar_kdf::derive_key(password.as_bytes(), salt, 600_000);
    Ok(Aes256Gcm::new((&key).into()))
}
fn seal(data: &[u8], password: &str) -> Result<Vec<u8>, String> {
    let salt = rand::random::<[u8; 16]>();
    let nonce = rand::random::<[u8; 12]>();
    let mut bytes = HEADER.to_vec();
    bytes.extend_from_slice(&salt);
    bytes.extend_from_slice(&nonce);
    bytes.extend(
        cipher(password, &salt)?
            .encrypt(Nonce::from_slice(&nonce), data)
            .map_err(|_| "Encryption failed")?,
    );
    Ok(bytes)
}
fn unseal(bytes: &[u8], password: &str) -> Result<Vec<u8>, String> {
    if bytes.len() < 48 || !bytes.starts_with(HEADER) {
        return Err("Invalid backup".into());
    }
    cipher(password, &bytes[4..20])?
        .decrypt(Nonce::from_slice(&bytes[20..32]), &bytes[32..])
        .map_err(|_| "Wrong password or damaged backup".into())
}
fn dir() -> PathBuf {
    crate::profile::root().join("backups")
}
fn name_ok(name: &str) -> bool {
    name.ends_with(".tcb") && name.len() == 17 && name.bytes().take(13).all(|c| c.is_ascii_digit())
}
#[tauri::command]
pub fn backups() -> Result<Vec<String>, String> {
    fs::create_dir_all(dir()).map_err(|_| "Backup folder")?;
    let mut files: Vec<_> = fs::read_dir(dir())
        .map_err(|_| "Backup folder")?
        .flatten()
        .filter_map(|f| f.file_name().into_string().ok())
        .filter(|n| name_ok(n))
        .collect();
    files.sort_unstable_by(|a, b| b.cmp(a));
    Ok(files)
}
fn create(workspace: String, password: &str, keep: Option<usize>) -> Result<String, String> {
    let data = serde_json::to_vec(&snapshot(workspace)?).map_err(|_| "Invalid snapshot")?;
    if data.len() as u64 + 48 > MAX {
        return Err("Backup exceeds 128 MiB".into());
    }
    let bytes = seal(&data, password)?;
    let name = format!("{}.tcb", chrono::Utc::now().timestamp_millis());
    let path = dir().join(&name);
    if path.exists() {
        return Err("Backup name collision".into());
    }
    crate::persistence::replace(&path, |file| file.write_all(&bytes))
        .map_err(|_| "Backup write failed")?;
    if let Some(n) = keep {
        for old in backups()?.into_iter().skip(n.clamp(2, 100)) {
            fs::remove_file(dir().join(old)).map_err(|_| "Pruning failed")?;
        }
    }
    Ok(name)
}
#[tauri::command]
pub async fn create_backup(
    workspace: String,
    password: String,
    keep: usize,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let _lock = LOCK.lock().unwrap();
        create(workspace, &password, Some(keep))
    })
    .await
    .map_err(|_| "Backup failed")?
}
fn restore_catalog(snapshot: Snapshot) -> Result<(), String> {
    let mut db = database().map_err(db_error)?;
    let tx = db.transaction().map_err(db_error)?;
    tx.execute_batch("DELETE FROM channels; DELETE FROM sightings; DELETE FROM stats;")
        .map_err(db_error)?;
    for (a, b, c) in snapshot.channels {
        tx.execute("INSERT INTO channels VALUES(?,?,?)", params![a, b, c])
            .map_err(db_error)?;
    }
    for (a, b, c, d, e) in snapshot.sightings {
        tx.execute(
            "INSERT INTO sightings VALUES(?,?,?,?,?)",
            params![a, b, c, d, e],
        )
        .map_err(db_error)?;
    }
    for (a, b, c) in snapshot.stats {
        tx.execute("INSERT INTO stats VALUES(?,?,?)", params![a, b, c])
            .map_err(db_error)?;
    }
    tx.commit().map_err(db_error)
}

#[tauri::command]
pub async fn read_backup(
    name: String,
    password: String,
    part: String,
    workspace: String,
    queue: tauri::State<'_, TaskQueue>,
) -> Result<Option<String>, String> {
    if !name_ok(&name) {
        return Err("Invalid backup".into());
    }
    let q = queue.inner().clone();
    tokio::task::spawn_blocking(move || {
        let _lock = LOCK.lock().unwrap();
        let path = dir().join(name);
        if !crate::file_ops::plain(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX) {
            return Err("Invalid backup".into());
        }
        let data = fs::read(path).map_err(|_| "Backup read failed")?;
        let snapshot: Snapshot =
            serde_json::from_slice(&unseal(&data, &password)?).map_err(|_| "Invalid snapshot")?;
        if part == "verify" {
            return Ok(None);
        }
        if !matches!(part.as_str(), "workspace" | "settings" | "catalog") {
            return Err("Invalid section".into());
        }
        create(workspace, &password, None)?;
        let _guard = q.restore_guard()?;
        match part.as_str() {
            "workspace" => return Ok(Some(snapshot.workspace)),
            "settings" => crate::settings::save_settings(snapshot.settings)?,
            _ => restore_catalog(snapshot)?,
        }
        Ok(None)
    })
    .await
    .map_err(|_| "Restore failed")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encrypted_snapshots_reject_truncation_wrong_password_and_modification() {
        let pw = "backup test password";
        let mut bytes = seal(b"private", pw).unwrap();
        assert_eq!(unseal(&bytes, pw).unwrap(), b"private");
        assert!(unseal(&bytes, "wrong password").is_err());
        assert!(unseal(&bytes[..22], pw).is_err());
        bytes[33] ^= 1;
        assert!(unseal(&bytes, pw).is_err());
        assert!(!name_ok("../0000000000.tcb"));
    }
}
