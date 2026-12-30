use rflow::Profiles;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[cfg(windows)]
pub(crate) fn path() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|dir| PathBuf::from(dir).join("RFlow").join("profiles.json"))
        .ok_or_else(|| io::Error::other("Local app data unavailable"))
}
#[cfg(target_os = "linux")]
pub(crate) fn path() -> io::Result<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .map(|dir| dir.join("rflow/profiles.json"))
        .ok_or_else(|| io::Error::other("No config directory available"))
}

pub fn load() -> io::Result<Profiles> {
    let path = path()?;
    if !path.try_exists()? {
        return Ok(Profiles::default());
    }
    if fs::metadata(&path)?.len() > 16384 {
        return Err(io::Error::other("Profile too large"));
    }
    let profiles: Profiles = serde_json::from_slice(&fs::read(path)?)?;
    if !profiles.valid() {
        return Err(io::Error::other("Invalid profiles"));
    }
    Ok(profiles)
}

// Keep one local fault report, never a stream of fan readings. The file
// is diagnostic only and never grants control or changes startup settings.
pub fn record_fault(
    reason: &str,
    samples: &[serde_json::Value],
    session: &str,
    retry_scheduled: bool,
) -> io::Result<()> {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let data = serde_json::json!({
        "version":env!("CARGO_PKG_VERSION"),"unix_time":time.as_secs(),
        "reason":reason,"last_readings":samples,
        "session":session,"retry_scheduled":retry_scheduled
    });
    #[cfg(not(test))]
    let file = path()?.with_file_name("last-stop.json");
    #[cfg(test)]
    let file = std::env::temp_dir().join(format!(
        "rflow-stop-{}-{:?}.json",
        std::process::id(),
        std::thread::current().id()
    ));
    write_json(&file, &data)?;
    #[cfg(test)]
    {
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
        assert_eq!(saved["reason"], reason);
        assert_eq!(saved["session"], session);
        assert_eq!(saved["retry_scheduled"], retry_scheduled);
        assert_eq!(
            saved["last_readings"].as_array().unwrap().len(),
            samples.len()
        );
        fs::remove_file(file)?;
    }
    Ok(())
}

pub fn save(p: &Profiles) -> io::Result<()> {
    if !p.valid() {
        return Err(io::Error::other("Invalid curves"));
    }
    write_json(&path()?, p)
}

pub(crate) fn write_json(path: &Path, p: &impl serde::Serialize) -> io::Result<()> {
    write_bytes(path, &serde_json::to_vec_pretty(p)?)
}

pub(crate) fn write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    atomic_write(path, bytes)
}

// Startup must only write into its already validated directory. Never create
// it here or reuse a temporary file left by another writer or a previous run.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let pid = std::process::id();
    for attempt in 0..16 {
        let temp = path.with_added_extension(format!("{pid}.{attempt}.tmp"));
        let mut file = match fs::File::create_new(&temp) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let result = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        let result = result.and_then(|_| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        return result;
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_saves_respect_directory_ownership_and_leave_other_writers_alone() {
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("rflow-atomic-{pid}"));
        let path = dir.join("resume.json");
        assert_eq!(
            atomic_write(&path, b"missing").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(!dir.exists());
        write_bytes(&path, b"old").unwrap();
        let busy = path.with_added_extension(format!("{pid}.0.tmp"));
        fs::write(&busy, b"busy").unwrap();
        atomic_write(&path, b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::read(&busy).unwrap(), b"busy");
        fs::remove_file(busy).unwrap();
        fs::remove_file(&path).unwrap();
        // A failed rename should discard only our own temporary file.
        fs::create_dir(&path).unwrap();
        assert!(atomic_write(&path, b"declined").is_err());
        fs::remove_dir(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
