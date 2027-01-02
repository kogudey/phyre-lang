//! Writing files without losing what was there.

use std::io::Write;
use std::path::{Path, PathBuf};

/// Replaces the text of the file at `path` in one step: the new text goes to
/// a file next to it, which then takes its name, so a full disk or a stop
/// half-way leaves the old text. Keeps the file's permissions and owner,
/// and writes through a link to the file it names.
pub fn replace_file(path: &Path, text: &[u8]) -> std::io::Result<()> {
    let target = path.canonicalize()?;
    let old = std::fs::metadata(&target)?;
    let (tmp, mut f) = beside(&target)?;
    let done = (|| {
        f.write_all(text)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let new = f.metadata()?;
            if (new.uid(), new.gid()) != (old.uid(), old.gid()) {
                std::os::unix::fs::fchown(&f, Some(old.uid()), Some(old.gid()))?;
            }
        }
        f.set_permissions(old.permissions())?;
        f.sync_all()?;
        std::fs::rename(&tmp, &target)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// A new, empty file in the folder of `target`, hidden so that no search
/// for `.ppl` files finds it.
fn beside(target: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    let dir = target.parent().unwrap_or(Path::new("."));
    for n in 0..100 {
        let tmp = dir.join(format!(".pplc-{}-{}.tmp", std::process::id(), n));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(f) => return Ok((tmp, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
}

/// A new folder for a build, for this user only; the caller removes it.
pub fn temp_dir() -> Result<PathBuf, String> {
    // A relative TMPDIR would stop working where another folder is current.
    let base = std::path::absolute(std::env::temp_dir())
        .map_err(|e| format!("cannot make a build directory: {}", e))?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut make = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        make.mode(0o700);
    }
    for n in 0..100 {
        let dir = base.join(format!("pplc-{}-{}", std::process::id(), nanos + n));
        match make.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                return Err(format!(
                    "cannot make a build directory in {}: {}",
                    base.display(),
                    e
                ))
            }
        }
    }
    Err(format!("cannot make a build directory in {}", base.display()))
}
