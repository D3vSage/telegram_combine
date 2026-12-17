use crate::file_ops::{copy_tree, plain};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
fn local() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."))
}
pub fn root() -> PathBuf {
    local().join("telegram_combine")
}
fn legacy() -> PathBuf {
    local().join("kastor")
}

fn size(path: &Path) -> io::Result<u64> {
    let meta = plain(path)?;
    if meta.is_file() {
        return Ok(meta.len());
    }
    let mut n = 0u64;
    for entry in fs::read_dir(path)? {
        n = n.saturating_add(size(&entry?.path())?);
    }
    Ok(n)
}

fn initialize(old: &Path, dest: &Path, import: bool) -> io::Result<()> {
    if dest.try_exists()? {
        return Err(io::Error::other("Profile already exists"));
    }
    if !import {
        return fs::create_dir(dest);
    }
    let stage = dest.with_file_name(format!(".combine-import-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        copy_tree(old, &stage)?;
        if size(old)? != size(&stage)? {
            return Err(io::Error::other("Source changed during copy"));
        }
        fs::rename(&stage, dest)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(stage);
    }
    result
}

#[tauri::command]
pub async fn profile_choice() -> Result<Option<u64>, String> {
    tokio::task::spawn_blocking(|| -> io::Result<_> {
        if root().try_exists()? {
            if !plain(&root())?.is_dir() {
                return Err(io::Error::other("Profile path is not a directory"));
            }
            return Ok(None);
        }
        if legacy().try_exists()? {
            return size(&legacy()).map(Some);
        }
        fs::create_dir_all(root())?;
        Ok(None)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn initialize_profile(
    import: bool,
    queue: tauri::State<'_, crate::queue::TaskQueue>,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || initialize(&legacy(), &root(), import))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    if import {
        queue.reload_history().await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_never_merges_or_moves_original() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let old = dir.join("old");
        let new = dir.join("new");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("data"), "original").unwrap();
        initialize(&old, &new, true).unwrap();
        assert_eq!(fs::read(new.join("data")).unwrap(), b"original");
        fs::write(new.join("data"), "changed").unwrap();
        assert!(initialize(&old, &new, true).is_err());
        assert_eq!(fs::read(old.join("data")).unwrap(), b"original");
        assert_eq!(fs::read(new.join("data")).unwrap(), b"changed");
        fs::remove_dir_all(dir).unwrap()
    }
}
