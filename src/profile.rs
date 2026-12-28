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

pub fn save(p: &Profiles) -> io::Result<()> {
    if !p.valid() {
        return Err(io::Error::other("Invalid curves"));
    }
    write_json(&path()?, p)
}

pub(crate) fn write_json(path: &std::path::Path, p: &impl serde::Serialize) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = (|| {
        file.write_all(&serde_json::to_vec_pretty(p)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
