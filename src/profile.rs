use rflow::Profiles;
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

fn path() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|dir| PathBuf::from(dir).join("RFlow").join("profiles.json"))
        .ok_or_else(|| io::Error::other("Local app data unavailable"))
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
    let path = path()?;
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = (|| {
        file.write_all(&serde_json::to_vec_pretty(p)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
