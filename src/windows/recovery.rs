use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub(crate) struct Journal {
    pub(crate) path: PathBuf,
    _lock: File,
}

impl Journal {
    pub(crate) fn lock(path: PathBuf, lock_name: &str) -> Result<Self, String> {
        let directory = path.parent().ok_or("Recovery path has no parent")?;
        fs::create_dir_all(directory)
            .map_err(|e| format!("Could not create data directory: {e}"))?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(directory.join(lock_name))
            .map_err(|e| format!("Could not lock recovery record: {e}"))?;
        Ok(Self { path, _lock: lock })
    }

    pub(crate) fn create(&self, record: &str) -> Result<(), String> {
        let publishing = self.path.with_extension("pending");
        let mut file = File::create(&publishing)
            .map_err(|e| format!("Could not prepare recovery record: {e}"))?;
        file.write_all(record.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|e| format!("Could not persist recovery record: {e}"))?;
        drop(file);
        fs::rename(&publishing, &self.path)
            .map_err(|e| format!("Could not publish recovery record: {e}"))
    }

    pub(crate) fn clear(&self) -> Result<(), String> {
        fs::remove_file(&self.path).map_err(|e| format!("Could not clear recovery record: {e}"))
    }
}

pub(crate) fn recovery_path(name: &str) -> Result<PathBuf, String> {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or("LOCALAPPDATA is unavailable")?;
    Ok(local.join("ClockCap").join(name))
}

pub(crate) fn read_optional(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(contents) => Ok(Some(contents)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Could not read recovery record: {error}")),
    }
}
