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
pub fn replace(path: &Path, write: impl FnOnce(&mut fs::File) -> io::Result<()>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = sibling(path, &format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    let result = write(&mut file).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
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
}
