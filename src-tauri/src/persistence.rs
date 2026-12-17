//! Durable replacement of local JSON files. Warnings contain no user data.
use serde::{de::DeserializeOwned, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

static WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub fn warn(code: &str) {
    let mut list = WARNINGS.lock().unwrap();
    if !list.iter().any(|s| s == code) {
        list.push(code.to_owned())
    }
}
#[tauri::command]
pub fn storage_warnings() -> Vec<String> {
    std::mem::take(&mut *WARNINGS.lock().unwrap())
}

fn sibling(path: &Path, ext: &str) -> PathBuf {
    path.with_extension(ext)
}
mod atomic;
pub use atomic::replace;

/// For files without a backup policy, only a missing file is an empty collection.
/// Parsing failures must not silently turn the next edit into a full replacement.
pub fn read_collection<T: DeserializeOwned + Default>(path: &Path, kind: &str) -> io::Result<T> {
    match read_valid(path) {
        Ok((_, value)) => Ok(value),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => {
            warn(kind);
            Err(error)
        }
    }
}

/// Caller holds its collection lock across the entire read/modify/write operation.
/// A failed edit leaves both the previous file and any caller-side cache intact.
pub fn update_collection<T, R>(
    path: &Path,
    kind: &str,
    edit: impl FnOnce(&mut T) -> Result<R, String>,
) -> Result<(T, R), String>
where
    T: Default + DeserializeOwned + Serialize,
{
    let mut value = read_collection::<T>(path, kind).map_err(|_| kind.to_owned())?;
    let result = edit(&mut value)?;
    replace(path, |out| {
        serde_json::to_writer_pretty(out, &value)?;
        Ok(())
    })
    .map_err(|_| {
        warn("write");
        "write".to_owned()
    })?;
    Ok((value, result))
}

fn read_valid<T: DeserializeOwned>(path: &Path) -> io::Result<(Vec<u8>, T)> {
    let data = fs::read(path)?;
    let parsed = serde_json::from_slice(&data)?;
    Ok((data, parsed))
}
pub fn load<T: DeserializeOwned + Default>(path: &Path, kind: &str) -> io::Result<T> {
    let backup = sibling(path, "json.bak");
    match read_valid::<T>(path) {
        Ok((_, data)) => Ok(data),
        Err(e) if e.kind() == io::ErrorKind::NotFound && !backup.try_exists()? => Ok(T::default()),
        Err(e) => {
            warn(kind);
            if e.kind() != io::ErrorKind::NotFound
                && e.kind() != io::ErrorKind::InvalidData
                && e.kind() != io::ErrorKind::UnexpectedEof
            {
                return Err(e);
            }
            let (bytes, value) = read_valid::<T>(&backup)?;
            if path.try_exists()? {
                preserve(path)?;
            }
            replace(path, |f| f.write_all(&bytes))?;
            Ok(value)
        }
    }
}

fn preserve(path: &Path) -> io::Result<()> {
    let target = sibling(path, &format!("{}.corrupt", uuid::Uuid::new_v4()));
    crate::file_ops::copy_new(path, &target).map(|_| ())
}

pub fn save<T: Serialize + DeserializeOwned>(path: &Path, value: &T, kind: &str) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    let backup = sibling(path, "json.bak");
    if path.try_exists()? {
        match read_valid::<T>(path) {
            Ok((old, _)) => replace(&backup, |file| file.write_all(&old))?,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                ) =>
            {
                warn(kind);
                preserve(path)?;
            }
            Err(e) => return Err(e),
        }
    } else if !backup.try_exists()? {
        replace(&backup, |file| file.write_all(&bytes))?;
    }
    replace(path, |file| file.write_all(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_write_and_corruption_preserve_previous_revision() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let p = dir.join("settings.json");
        save(&p, &vec![1], "test").unwrap();
        save(&p, &vec![2], "test").unwrap();
        assert!(replace(&p, |f| {
            f.write_all(b"broken")?;
            Err(io::Error::other("disk full"))
        })
        .is_err());
        assert_eq!(load::<Vec<i32>>(&p, "test").unwrap(), vec![2]);
        fs::write(&p, "{").unwrap();
        assert_eq!(load::<Vec<i32>>(&p, "test").unwrap(), vec![1]);
        assert!(fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|e| e.path().extension().is_some_and(|s| s == "corrupt")));
        assert_eq!(load::<Vec<i32>>(&p, "test").unwrap(), vec![1]);
        fs::remove_dir_all(dir).unwrap()
    }

    #[test]
    fn failed_write_leaves_no_temporary_file_and_no_empty_destination() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let path = dir.join("test.json");
        let error = replace(&path, |out| {
            out.write_all(b"partial")?;
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        }).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_primary_recovers_the_last_valid_backup() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let path = dir.join("test.json");
        save(&path, &vec![7], "test").unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(load::<Vec<u8>>(&path, "test").unwrap(), vec![7]);
        assert!(path.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_collection_edits_keep_the_original_bytes() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let path = dir.join("collection.json");
        let (values, _) = update_collection(&path, "test", |v: &mut Vec<u8>| {
            v.push(1);
            Ok(())
        }).unwrap();
        assert_eq!(values, vec![1]);
        let before = fs::read(&path).unwrap();
        assert!(update_collection(&path, "test", |v: &mut Vec<u8>| {
            v.clear();
            Err::<(), _>("cancel".into())
        }).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::write(&path, b"[").unwrap();
        assert!(update_collection(&path, "test", |_: &mut Vec<u8>| Ok(())).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"[");
        fs::remove_dir_all(dir).unwrap();
    }
}
