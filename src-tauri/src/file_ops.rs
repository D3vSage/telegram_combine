use std::{
    fs,
    io::{self, Write},
    path::Path,
};

pub fn plain(path: &Path) -> io::Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("reparse point rejected"));
        }
    }
    if !(m.is_dir() || m.is_file()) {
        return Err(io::Error::other("unsupported file or link"));
    }
    Ok(m)
}

pub fn safe_id(id: &str) -> io::Result<()> {
    if id.is_empty()
        || id.ends_with(['.', ' '])
        || id.contains(['/', '\\', ':'])
        || id.contains('\0')
    {
        return Err(io::Error::other("invalid local ID"));
    }
    Ok(())
}

pub fn copy_new(src: &Path, dst: &Path) -> io::Result<u64> {
    if !plain(src)?.is_file() {
        return Err(io::Error::other("expected file"));
    }
    let mut input = fs::File::open(src)?;
    let mut out = fs::File::create_new(dst)?;
    let result = (|| {
        let n = io::copy(&mut input, &mut out)?;
        out.flush()?;
        if n != input.metadata()?.len() || out.metadata()?.len() != n {
            return Err(io::Error::other("file size changed"));
        }
        Ok(n)
    })();
    drop(out);
    if result.is_err() {
        let _ = fs::remove_file(dst);
    }
    result
}

// The destination must be fresh. No merging and no following directory links.
pub fn copy_tree(src: &Path, dst: &Path) -> io::Result<()> {
    if !plain(src)?.is_dir() {
        return Err(io::Error::other("expected directory"));
    }
    let parent = dst
        .parent()
        .ok_or_else(|| io::Error::other("missing parent"))?;
    if parent.canonicalize()?.starts_with(src.canonicalize()?) {
        return Err(io::Error::other("overlapping directories"));
    }
    fs::create_dir(dst)?;
    for e in fs::read_dir(src)? {
        let e = e?;
        let target = dst.join(e.file_name());
        if plain(&e.path())?.is_dir() {
            copy_tree(&e.path(), &target)?
        } else {
            copy_new(&e.path(), &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_overlap_and_overwrite() {
        let dir = std::env::temp_dir().join(format!("combine-fs-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let a = dir.join("a");
        let b = dir.join("b");
        fs::write(&a, "input").unwrap();
        fs::write(&b, "previous").unwrap();
        assert!(copy_tree(&dir, &dir.join("nested")).is_err());
        assert!(copy_new(&a, &b).is_err());
        assert_eq!(fs::read(b).unwrap(), b"previous");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn local_ids_are_single_components() {
        for bad in ["", "..", ".", "a/b", "C:foo", r"..\old", "foo."] {
            assert!(safe_id(bad).is_err())
        }
    }
}
