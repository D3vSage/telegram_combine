use crate::file_ops::plain;
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub struct Workspace {
    dir: PathBuf,
    lease: Option<File>,
}
impl Workspace {
    pub fn create(base: &Path) -> io::Result<Self> {
        fs::create_dir_all(base)?;
        plain(base)?;
        let dir = base.join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir)?;
        let lease = File::create_new(dir.join(".owner"))?;
        lease.try_lock()?;
        let workspace = Self {
            dir,
            lease: Some(lease),
        };
        // Only directories with our ownership marker and no live owner qualify.
        for entry in fs::read_dir(base)?.flatten() {
            let path = entry.path();
            if path == workspace.dir
                || entry
                    .file_name()
                    .to_string_lossy()
                    .parse::<uuid::Uuid>()
                    .is_err()
                || !plain(&path).is_ok_and(|m| m.is_dir())
            {
                continue;
            }
            let marker = path.join(".owner");
            if !plain(&marker).is_ok_and(|m| m.is_file()) {
                continue;
            }
            if let Ok(file) = File::options().read(true).write(true).open(marker) {
                if file.try_lock().is_ok() {
                    drop(file);
                    let _ = fs::remove_dir_all(path);
                }
            }
        }
        Ok(workspace)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        drop(self.lease.take());
        let _ = fs::remove_dir_all(&self.dir);
    }
}

struct Scan<'a> {
    workspace: &'a Workspace,
    cancel: &'a AtomicBool,
    remaining: u64,
    entries: usize,
    seen: HashSet<PathBuf>,
    paths: Vec<PathBuf>,
    progress: &'a dyn Fn(usize),
}

pub fn prepare(
    folders: Vec<String>,
    workspace: &Workspace,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize),
) -> io::Result<Vec<PathBuf>> {
    let mut scan = Scan {
        workspace,
        cancel,
        remaining: 1024 * 1024 * 1024,
        entries: 0,
        seen: HashSet::new(),
        paths: vec![],
        progress,
    };
    for folder in folders {
        let path = Path::new(&folder);
        if !plain(path)?.is_dir() {
            return Err(io::Error::other("expected folder"));
        }
        scan.visit(path, 0, 0)?;
    }
    Ok(scan.paths)
}

impl Scan<'_> {
    fn check(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(io::Error::other("Cancelled"));
        }
        Ok(())
    }
    fn visit(&mut self, p: &Path, depth: usize, nesting: usize) -> io::Result<()> {
        self.check()?;
        if depth > 64 {
            return Err(io::Error::other("folder depth limit"));
        }
        let key = p.canonicalize()?;
        if !self.seen.insert(key) {
            return Ok(());
        }
        if self.seen.len() % 64 == 0 {
            (self.progress)(self.paths.len())
        }
        let meta = plain(p)?;
        if meta.is_dir() {
            if super::runner::is_tdata_folder(p) {
                let sub = p.join("tdata");
                let selected = if sub.is_dir()
                    && ["key_datas", "key_data1", "key_data0"]
                        .iter()
                        .any(|k| sub.join(k).is_file())
                {
                    sub
                } else {
                    p.to_owned()
                };
                plain(&selected)?;
                if selected == p || self.seen.insert(selected.canonicalize()?) {
                    self.paths.push(selected);
                }
            } else {
                for child in fs::read_dir(p)? {
                    let child = child?.path();
                    if Some(child.as_path()) == self.workspace.dir.parent()
                        || child == self.workspace.dir
                    {
                        continue;
                    }
                    self.visit(&child, depth + 1, nesting)?;
                }
            }
        } else if p.extension().is_some_and(|s| s == "session") {
            self.paths.push(p.to_owned())
        } else if p.extension().is_some_and(|s| s == "zip")
            && p.file_stem()
                .is_some_and(|s| s.to_string_lossy().to_lowercase().starts_with("tdata"))
        {
            if nesting >= 4 {
                return Err(io::Error::other("nested archive limit"));
            }
            let dir = self.workspace.dir.join(uuid::Uuid::new_v4().to_string());
            fs::create_dir(&dir)?;
            self.extract(p, &dir)?;
            self.visit(&dir, depth + 1, nesting + 1)?;
        }

        Ok(())
    }
    fn extract(&mut self, path: &Path, dir: &Path) -> io::Result<()> {
        let file = File::open(path)?;
        if file.metadata()?.len() > 500 * 1024 * 1024 {
            return Err(io::Error::other("zip exceeds 500 MiB"));
        }
        let mut archive = zip::ZipArchive::new(file)?;
        if archive.len() > 50_000 - self.entries {
            return Err(io::Error::other("archive entry limit"));
        }
        self.entries += archive.len();
        for i in 0..archive.len() {
            self.check()?;
            let mut entry = archive.by_index(i)?;
            let relative = entry
                .enclosed_name()
                .ok_or_else(|| io::Error::other("invalid archive path"))?;
            if relative.components().count() > 64
                || relative.components().any(|c| {
                    !matches!(c, std::path::Component::Normal(_))
                        || c.as_os_str().to_string_lossy().contains(':')
                })
            {
                return Err(io::Error::other("invalid archive path"));
            }
            let target = dir.join(relative);
            if entry.is_dir() {
                fs::create_dir_all(target)?;
                continue;
            }
            if entry.size() > self.remaining {
                return Err(io::Error::other("archive exceeds 1 GiB total"));
            }
            fs::create_dir_all(target.parent().unwrap())?;
            let mut out = File::create_new(target)?;
            copy_limited(&mut entry, &mut out, &mut self.remaining, self.cancel)?;
        }
        Ok(())
    }
}

fn copy_limited(
    input: &mut impl Read,
    output: &mut impl Write,
    remaining: &mut u64,
    cancel: &AtomicBool,
) -> io::Result<()> {
    let mut buf = [0; 65536];
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(io::Error::other("Cancelled"));
        }
        let n = input.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        if n as u64 > *remaining {
            return Err(io::Error::other("archive exceeds 1 GiB total"));
        }
        output.write_all(&buf[..n])?;
        *remaining -= n as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn last_entry_and_cancellation_stop_before_writing() {
        let flag = AtomicBool::new(false);
        let mut out = vec![];
        let mut remaining = 5;
        copy_limited(&mut &b"1234"[..], &mut out, &mut remaining, &flag).unwrap();
        assert!(copy_limited(&mut &b"56"[..], &mut out, &mut remaining, &flag).is_err());
        flag.store(true, Ordering::Release);
        assert!(copy_limited(&mut &b"5"[..], &mut out, &mut remaining, &flag).is_err());
        assert_eq!(out, b"1234");
    }
    #[test]
    fn malformed_archive_is_cleaned_and_foreign_folders_survive() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let scratch = root.join("scratch");
        let foreign = scratch.join("keep");
        fs::create_dir_all(&foreign).unwrap();
        let stale = scratch.join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&stale).unwrap();
        fs::write(stale.join(".owner"), "").unwrap();
        let w = Workspace::create(&scratch).unwrap();
        assert!(!stale.exists());
        assert!(foreign.exists());
        let archive = root.join("tdata.zip");
        fs::write(&archive, "invalid").unwrap();
        let live = w.dir.clone();
        assert!(prepare(
            vec![root.to_string_lossy().to_string()],
            &w,
            &AtomicBool::new(false),
            &|_| {}
        )
        .is_err());
        drop(w);
        assert!(!live.exists());
        assert!(archive.exists());
        assert!(foreign.exists());
        fs::remove_dir_all(root).unwrap()
    }
    #[test]
    fn overlapping_inputs_extract_once_and_hold_results() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let sources = root.join("input");
        fs::create_dir_all(&sources).unwrap();
        let path = sources.join("tdata.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        zip.start_file("fixture.session", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"fixture").unwrap();
        drop(zip.finish().unwrap());
        let base = root.join("scratch");
        let w = Workspace::create(&base).unwrap();
        let input = sources.to_str().unwrap().to_string();
        let items = prepare(
            vec![input.clone(), input],
            &w,
            &AtomicBool::new(false),
            &|_| {},
        )
        .unwrap();
        assert_eq!(items.len(), 1);
        let other = Workspace::create(&base).unwrap();
        assert_eq!(fs::read(&items[0]).unwrap(), b"fixture");
        drop(w);
        assert!(!items[0].exists());
        drop(other);
        fs::remove_dir_all(root).unwrap()
    }
}
