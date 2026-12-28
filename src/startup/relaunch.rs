//! A dashboard can be elevated without owning the sign-in controller.
//! Inherit elevation only for the verified, protected image for this account.
use super::{desktop, root, sync, system_path};
use std::{
    fs::File,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    process::Command,
};
use windows_sys::Win32::{
    Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ},
    System::Threading::WaitForInputIdle,
    UI::Shell::IsUserAnAdmin,
};

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "The updated program changed. Check the installation before restarting.";
const FAILED: &str = "Update installed. RFlow couldn’t restart. Please try again.";
const UNSAFE: &str = "Couldn’t verify CPU_FAN startup. Your current session is still open.";

pub struct Restart {
    path: PathBuf,
    _image: File,
    desktop: bool,
    resume: bool,
    hidden: bool,
}

fn lock_release(path: &Path, version: [u32; 3]) -> Result<File> {
    if !sync::plain(path) {
        return Err(INVALID);
    }
    let file = File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .map_err(|_| INVALID)?;
    let bytes = sync::read_package(path).ok_or(INVALID)?;
    if sync::signed_version(&bytes).map(|v| v.map(u32::from)) != Some(version) {
        return Err(INVALID);
    }
    Ok(file)
}

impl Restart {
    pub fn prepare(path: &Path, version: [u32; 3], resume: bool, hidden: bool) -> Result<Self> {
        let elevated = unsafe { IsUserAnAdmin() != 0 };
        let protected = root().ok().map(|dir| dir.join("RFlow.exe"));
        Self::choose(
            path,
            version,
            protected.as_deref(),
            elevated,
            resume,
            hidden,
        )
    }

    fn choose(
        path: &Path,
        version: [u32; 3],
        protected: Option<&Path>,
        elevated: bool,
        resume: bool,
        hidden: bool,
    ) -> Result<Self> {
        if resume && !(elevated && protected == Some(path)) {
            return Err(UNSAFE);
        }
        // Keep the installed version locked until Windows has opened it.
        // Never start an arbitrary portable directory with admin rights.
        let image = lock_release(path, version)?;
        if elevated && let Some(safe) = protected {
            if path == safe {
                return Ok(Self {
                    path: safe.to_owned(),
                    _image: image,
                    desktop: false,
                    resume,
                    hidden,
                });
            }
            if safe.with_file_name("resume.json").is_file()
                && let Ok(lock) = lock_release(safe, version)
            {
                return Ok(Self {
                    path: safe.to_owned(),
                    _image: lock,
                    desktop: false,
                    resume: false,
                    hidden,
                });
            }
        }
        Ok(Self {
            path: path.to_owned(),
            _image: image,
            desktop: elevated,
            resume: false,
            hidden,
        })
    }

    fn args(&self) -> &'static [&'static str] {
        match (self.resume, self.hidden) {
            (true, true) => &["--resume-cpu"],
            (true, false) => &["--resume-cpu", "--show"],
            (false, true) => &["--tray"],
            (false, false) => &[],
        }
    }

    pub fn launch(self) -> Result<()> {
        if self.desktop {
            return desktop::launch(&self.path, self.hidden);
        }
        let mut child = Command::new(&self.path)
            .current_dir(system_path(false).map_err(|_| FAILED)?)
            .args(self.args())
            .spawn()
            .map_err(|_| FAILED)?;
        // A slow driver can delay the first paint. Never spawn a second
        // controller just because Windows timed out waiting for the first.
        unsafe {
            WaitForInputIdle(child.as_raw_handle(), 8000);
        }
        if matches!(child.try_wait(), Ok(Some(_))) {
            Err(FAILED)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unverified_or_wrong_owner_can_never_resume() {
        let path = std::env::current_exe().unwrap();
        assert!(Restart::choose(&path, [0, 8, 4], None, true, true, false).is_err());
        assert!(Restart::choose(&path, [0, 8, 4], Some(&path), false, true, false).is_err());
        assert!(Restart::choose(&path, [0, 8, 4], Some(&path), true, false, false).is_err());
    }

    #[test]
    fn signed_dashboard_and_controller_have_separate_launch_modes() {
        let Some(new) = std::env::var_os("RFLOW_UPDATE_TO") else {
            return;
        };
        let path = Path::new(&new);
        let version = sync::signed_version(&std::fs::read(path).unwrap())
            .unwrap()
            .map(u32::from);
        let temp = std::env::temp_dir().join(format!("rflow-restart-{}", std::process::id()));
        std::fs::create_dir(&temp).unwrap();
        let startup = temp.join("RFlow.exe");
        std::fs::copy(path, &startup).unwrap();
        std::fs::write(temp.join("resume.json"), "test").unwrap();
        {
            assert!(Restart::choose(path, [0, 0, 0], Some(&startup), true, false, false).is_err());
            assert!(Restart::choose(path, version, Some(&startup), true, true, false).is_err());
            let regular =
                Restart::choose(path, version, Some(&startup), false, false, false).unwrap();
            assert_eq!(regular.path, path);
            assert!(regular.args().is_empty() && !regular.desktop);
            let tray = Restart::choose(path, version, None, true, false, true).unwrap();
            assert!(tray.desktop);
            assert_eq!(tray.args(), &["--tray"]);
            let admin = Restart::choose(path, version, Some(&startup), true, false, false).unwrap();
            assert_eq!(admin.path, startup);
            assert!(admin.args().is_empty() && !admin.desktop);
            let visible =
                Restart::choose(&startup, version, Some(&startup), true, true, false).unwrap();
            assert_eq!(visible.args(), &["--resume-cpu", "--show"]);
            let hidden =
                Restart::choose(&startup, version, Some(&startup), true, true, true).unwrap();
            assert_eq!(hidden.args(), &["--resume-cpu"]);
            assert!(File::options().write(true).open(&startup).is_err());
        }
        std::fs::remove_dir_all(temp).unwrap();
    }
}
