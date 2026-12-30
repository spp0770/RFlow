//! A single explicit save for the editor and its checked sign-in selection.
//! All disk and task work runs outside the control loop.
use super::{App, Mode, Plan, Result, err};
use crate::{groups::Layout, profile};
use std::{fs, io, path::Path};

pub(super) enum Local {
    Groups(Layout),
    Profiles(rflow::Profiles),
}

impl Local {
    fn capture(a: &App) -> Result<Self> {
        let link = a.link.as_ref().ok_or("Select your fans first.")?;
        if link.grouped() {
            Ok(Self::Groups(a.groups.snapshot(link).map_err(err)?))
        } else if a.profiles.valid() {
            Ok(Self::Profiles(a.profiles))
        } else {
            Err("Check your profile before saving.".into())
        }
    }

    fn contents(&self) -> Result<(&'static str, Vec<u8>)> {
        match self {
            Self::Groups(g) => Ok(("groups.json", serde_json::to_vec_pretty(g).map_err(err)?)),
            Self::Profiles(p) => Ok(("profiles.json", serde_json::to_vec_pretty(p).map_err(err)?)),
        }
    }

    pub(super) fn accept(self, a: &mut App) {
        match self {
            Self::Groups(layout) => {
                let slots = a
                    .link
                    .iter()
                    .flat_map(|l| l.targets.iter().map(|t| t.group));
                a.groups.accept(layout, slots);
            }
            Self::Profiles(profiles) => a.saved = profiles,
        }
    }
}

// Keep the exact previous bytes so a refused startup update doesn't leave the
// editor ahead of Windows. Never roll back over another writer's changes.
fn save_pair(path: &Path, bytes: &[u8], startup: impl FnOnce() -> Result<()>) -> Result<()> {
    let before = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= 65536 => Some(fs::read(path).map_err(err)?),
        Ok(_) => return Err("Check the local curve file before saving.".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(err(e)),
    };
    if before.as_deref() == Some(bytes) {
        return startup();
    }
    profile::write_bytes(path, bytes).map_err(|e| format!("Could not save local curves. {e}"))?;
    if let Err(e) = startup() {
        if fs::read(path).ok().as_deref() != Some(bytes)
            || match before {
                Some(old) => profile::write_bytes(path, &old),
                None => fs::remove_file(path),
            }
            .is_err()
        {
            return Err("Startup save failed. Check local curves before trying again.".into());
        }
        return Err(e);
    }
    Ok(())
}

pub(super) fn replace_plan(dir: &Path, previous: Option<&Plan>, plan: &Plan) -> Result<()> {
    // Validation of the running executable and task can take time. Check
    // again immediately before replacing the protected settings.
    if Some(&Plan::read(dir)?) != previous {
        return Err("Startup changed. Reopen RFlow and review the saved fans.".into());
    }
    super::atomic_file(dir, "resume.json", &serde_json::to_vec(plan).map_err(err)?)
}

pub fn save_curves(a: &mut App) -> Result<()> {
    if !a.can_edit() || !a.startup.linked(a) {
        return Err("Check your Windows startup selection.".into());
    }
    let approved = a
        .startup
        .approved
        .as_ref()
        .ok_or("Check your saved fans.")?;
    let next = approved.edited(a)?;
    start(a, next)
}

pub(super) fn start(a: &mut App, next: Plan) -> Result<()> {
    let local = Local::capture(a)?;
    let (name, bytes) = local.contents()?;
    let mode = a.startup.mode;
    let previous = a.startup.approved.clone();
    let plan = next.clone();
    #[cfg(test)]
    let test_dir = a.startup.test_dir.clone();
    let job = std::thread::Builder::new()
        .name("RFlow save curves".into())
        .spawn(move || {
            #[cfg(test)]
            if let Some(dir) = test_dir {
                save_pair(&dir.join(name), &bytes, || {
                    replace_plan(&dir, previous.as_ref(), &plan)
                })?;
                return Ok(Mode::Cpu);
            }
            let path = profile::path().map_err(err)?.with_file_name(name);
            save_pair(&path, &bytes, || {
                super::save_startup(mode, previous.as_ref(), &plan)
            })?;
            Ok(Mode::Cpu)
        })
        .map_err(err)?;
    a.startup.job = Some(job);
    a.startup.pending = Some(Box::new((next, local)));
    a.message = "Saving curves on this PC and for Windows startup…".into();
    a.zones.clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_save_never_advances_startup_or_clobbers_a_concurrent_local_edit() {
        let dir = std::env::temp_dir().join(format!("rflow-pair-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        assert!(save_pair(&dir, b"ignored", || panic!("startup must stay unchanged")).is_err());
        let path = dir.join("profiles.json");
        assert!(save_pair(&path, b"new", || Err("refused".into())).is_err());
        assert!(!path.exists());
        let result = save_pair(&path, b"new", || {
            fs::write(&path, b"another writer").unwrap();
            Err("refused".into())
        });
        assert!(result.unwrap_err().contains("Check local curves"));
        assert_eq!(fs::read(&path).unwrap(), b"another writer");
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
