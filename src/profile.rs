use rflow::Profiles;
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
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
    let file = std::env::temp_dir().join(format!("rflow-stop-{}.json", std::process::id()));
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

pub(crate) fn write_json(path: &std::path::Path, p: &impl serde::Serialize) -> io::Result<()> {
    write_bytes(path, &serde_json::to_vec_pretty(p)?)
}

pub(crate) fn write_bytes(path: &std::path::Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
