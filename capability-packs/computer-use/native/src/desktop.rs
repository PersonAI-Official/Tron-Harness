use fs2::FileExt;
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

/// Resolve a host-provided path in the desktop runtime user's environment.
pub fn lock_directory(value: &str) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    let directory = if value == "~" || value.starts_with("~/") || value.starts_with("~\\") {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .ok_or("cannot resolve the desktop user's home directory")?;
        PathBuf::from(home).join(value.get(2..).unwrap_or(""))
    } else {
        PathBuf::from(value)
    };
    if !directory.is_absolute() {
        return Err("lockDirectory must be absolute or start with ~/".into());
    }
    Ok(directory)
}

/// One controller owns the user's desktop while its runtime holds this lock.
pub struct DesktopOwner {
    _file: File,
}

impl DesktopOwner {
    pub fn claim(directory: &Path) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        fs::create_dir_all(directory)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("desktop.lock"))?;
        file.try_lock_exclusive().map_err(|error| {
            format!("desktop_busy: another controller owns this desktop ({error})")
        })?;
        Ok(Self { _file: file })
    }
}
