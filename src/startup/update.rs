//! Windows updates never create a task, change a binding or start control.
//! Both single-action (legacy) and current tasks start the same protected EXE.
use super::{our_task, replace, root, set_tray, sid, sync, system_path, tray_enabled};
use std::{
    fs::{self, File},
    io::Write,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::{FILE_FLAG_DELETE_ON_CLOSE, FILE_SHARE_READ},
        System::{
            Com::*,
            Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
        },
        UI::Shell::*,
    },
    core::w,
};

type Result<T> = std::result::Result<T, &'static str>;
type Version = [u32; 3];
const INVALID: &str = "The Windows release signature or version is invalid.";
const BUSY: &str = "Update unavailable. Check folder access or close other copies.";
const STARTUP: &str = "Couldn’t update the Windows sign-in copy. Try again.";
const PERMISSION: &str = "Administrator access is needed for the sign-in copy.";
const PARTIAL: &str = "Sign-in updated. Retry to update this copy of RFlow.";

fn signed(bytes: &[u8], expected: Version) -> Result<()> {
    if sync::signed_version(bytes).map(|v| v.map(u32::from)) == Some(expected) {
        Ok(())
    } else {
        Err(INVALID)
    }
}

fn admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

// A per-target lock serializes updates from multiple dashboards. CreateNew
// cannot follow an existing file or link, even on an interrupted update.
struct Target<'a> {
    path: &'a Path,
    _lock: File,
}
impl<'a> Target<'a> {
    fn open(path: &'a Path) -> Result<Self> {
        if !sync::plain(path) || !path.is_file() {
            return Err(BUSY);
        }
        let lock = File::options()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(path.with_extension("rflow-update.lock"))
            .map_err(|_| BUSY)?;
        Ok(Self { path, _lock: lock })
    }
    fn needs_update(&self, bytes: &[u8], version: Version) -> Result<bool> {
        signed(bytes, version)?;
        let current = sync::installed(self.path).ok_or(BUSY)?.map(u32::from);
        if current > version {
            return Err("A newer copy is already installed. Reopen RFlow.");
        }
        if current == version {
            return if sync::read_package(self.path).as_deref() == Some(bytes) {
                Ok(false)
            } else {
                Err(BUSY)
            };
        }
        Ok(true)
    }

    fn install(&self, bytes: &[u8], version: Version) -> Result<()> {
        if !self.needs_update(bytes, version)? {
            return Ok(());
        }
        replace::program(self.path, bytes).map_err(|_| BUSY)?;
        if sync::read_package(self.path).as_deref() != Some(bytes) {
            return Err(BUSY);
        }
        Ok(())
    }
}

fn protected_directory() -> Result<PathBuf> {
    let dir = root().map_err(|_| STARTUP)?;
    if !sync::plain(&dir) || !dir.join("resume.json").is_file() || !our_task(&dir).unwrap_or(false)
    {
        return Err(STARTUP);
    }
    Ok(dir)
}

fn update_protected(bytes: &[u8], version: Version) -> Result<()> {
    if !admin() {
        return Err(PERMISSION);
    }
    let path = protected_directory()?.join("RFlow.exe");
    Target::open(&path)?
        .install(bytes, version)
        .map_err(|_| STARTUP)
}

fn candidate(pid: u32) -> Result<PathBuf> {
    Ok(sync::user_data()
        .ok_or(STARTUP)?
        .join("RFlow")
        .join(format!("update-{pid}.bin")))
}

// The privileged entry point accepts no paths and never writes to user files.
// Re-read and authenticate the exact bytes that go into Program Files, even
// if another process replaced the staged download during the consent prompt.
pub fn update_startup() -> Result<()> {
    if !admin() {
        return Err(PERMISSION);
    }
    let args: Vec<_> = std::env::args_os().skip(2).collect();
    let [account, process, release] = args.as_slice() else {
        return Err(INVALID);
    };
    if account.to_str() != Some(sid().map_err(|_| STARTUP)?.as_str()) {
        return Err(PERMISSION);
    }
    let pid = process
        .to_str()
        .and_then(|s| s.parse::<u32>().ok())
        .ok_or(INVALID)?;
    let v = release
        .to_str()
        .and_then(crate::updates::version)
        .ok_or(INVALID)?;
    if v < crate::updates::version(env!("CARGO_PKG_VERSION")).ok_or(INVALID)? {
        return Err(INVALID);
    }
    let bytes = sync::read_package(&candidate(pid)?).ok_or(INVALID)?;
    update_protected(&bytes, v)
}

// Elevate this already signed application, never the download. Hold the
// application open against writes and deletion while Windows prompts.
fn request_startup(exe: &Path, bytes: &[u8], v: Version) -> Result<()> {
    let _image = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(exe)
        .map_err(|_| BUSY)?;
    if !sync::verified_release() {
        return Err("Use a signed RFlow build to update Windows startup.");
    }
    let pid = std::process::id();
    let file = candidate(pid)?;
    let parent = file.parent().ok_or(STARTUP)?;
    fs::create_dir_all(parent).map_err(|_| STARTUP)?;
    if !sync::plain(parent) {
        return Err(STARTUP);
    }
    let mut out = File::create_new(&file).map_err(|_| STARTUP)?;
    let staged = out.write_all(bytes).and_then(|_| out.sync_all());
    drop(out);
    let result = staged
        .map_err(|_| STARTUP)
        .and_then(|_| prompt(exe, pid, v));
    let _ = fs::remove_file(file);
    result
}

fn prompt(exe: &Path, pid: u32, [a, b, c]: Version) -> Result<()> {
    let path: Vec<_> = exe.as_os_str().encode_wide().chain([0]).collect();
    let dir: Vec<_> = system_path(false)
        .map_err(|_| STARTUP)?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let account = sid().map_err(|_| STARTUP)?;
    let args: Vec<_> = format!("--update-startup {account} {pid} {a}.{b}.{c}")
        .encode_utf16()
        .chain([0])
        .collect();
    unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("runas"),
            lpFile: path.as_ptr(),
            lpParameters: args.as_ptr(),
            lpDirectory: dir.as_ptr(),
            ..Default::default()
        };
        if CoInitializeEx(
            null_mut(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        ) < 0
        {
            return Err(PERMISSION);
        }
        let ok = ShellExecuteExW(&mut info);
        let code = GetLastError();
        CoUninitialize();
        if ok == 0 || info.hProcess.is_null() {
            return Err(if code == ERROR_CANCELLED {
                "Update canceled. Your current version is unchanged."
            } else {
                PERMISSION
            });
        }
        let mut result = 1;
        let done = WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0
            && GetExitCodeProcess(info.hProcess, &mut result) != 0;
        CloseHandle(info.hProcess);
        if !done || result != 0 {
            return Err(STARTUP);
        }
    }
    Ok(())
}

// Lock and validate the primary copy before requesting elevation. If the
// user declines the request, neither installation has changed. Recheck the
// version after consent in case another installer ran while we waited.
fn install_pair(
    exe: &Path,
    bytes: &[u8],
    v: Version,
    update_startup: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let primary = Target::open(exe)?;
    primary.needs_update(bytes, v)?;
    update_startup()?;
    primary.install(bytes, v).map_err(|_| PARTIAL)
}

// A manual upgrade from a pre-updater build can leave an older protected
// copy behind. Offer to bring it up to date using this signed image.
fn local_candidate(exe: &Path, dir: &Path, v: Version) -> Option<Vec<u8>> {
    let protected = dir.join("RFlow.exe");
    if !dir.join("resume.json").is_file() || sync::installed(&protected)?.map(u32::from) >= v {
        return None;
    }
    let bytes = sync::read_package(exe)?;
    signed(&bytes, v).ok()?;
    Some(bytes)
}

pub fn startup_is_older(v: Version) -> bool {
    let (Some(exe), Ok(dir)) = (sync::update_executable(), root()) else {
        return false;
    };
    local_candidate(&exe, &dir, v).is_some()
}

fn install_startup(exe: &Path, bytes: &[u8], v: Version) -> Result<()> {
    if admin() {
        update_protected(bytes, v)
    } else {
        request_startup(exe, bytes, v)
    }
}

pub fn sync_startup(v: Version) -> Result<PathBuf> {
    let exe = sync::update_executable().ok_or(BUSY)?;
    let dir = root().map_err(|_| STARTUP)?;
    let bytes =
        local_candidate(&exe, &dir, v).ok_or("Startup changed. Check for updates again.")?;
    install_startup(&exe, &bytes, v)?;
    Ok(exe)
}

pub fn install_update(exe: &Path, bytes: &[u8], v: Version) -> Result<()> {
    let dir = root().map_err(|_| STARTUP)?;
    let protected = dir.join("RFlow.exe");
    let has_plan = dir.join("resume.json").try_exists().map_err(|_| STARTUP)?;
    if exe == protected {
        // Turning off startup removes the task and plan but keeps this
        // session running. Retrying here cannot update the portable copy.
        if !has_plan {
            return Err(
                "This copy has no startup settings. Open the RFlow.exe you extracted to update.",
            );
        }
        return update_protected(bytes, v);
    }
    if has_plan {
        return install_pair(exe, bytes, v, || install_startup(exe, bytes, v));
    }
    Target::open(exe)?.install(bytes, v)?;
    // The monitor-only checkbox stores a quoted EXE path in HKCU. An
    // update from a different portable folder must follow the updated copy.
    if tray_enabled() {
        set_tray(true).map_err(|_| "Updated. Re-enable monitor startup on Fan curve.")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_unsigned_or_wrong_version_before_touching_the_installation() {
        assert_eq!(signed(&[], [0, 8, 2]), Err(INVALID));
        assert_eq!(signed(&[7; 130], [0, 8, 2]), Err(INVALID));
        assert_eq!(signed(&[0; 71], [1, 0, 0]), Err(INVALID));
    }

    // Exercise both program locations in an isolated tree, never the machine's
    // real task, Run key, startup folder, hardware or settings.
    #[test]
    fn signed_package_preserves_both_installations_and_user_data() {
        let Some(old) = std::env::var_os("RFLOW_UPDATE_FROM") else {
            return;
        };
        let new = std::env::var_os("RFLOW_UPDATE_TO").expect("path to signed executable");
        let bytes = fs::read(&new).unwrap();
        let v = sync::signed_version(&bytes).unwrap().map(u32::from);
        let dir = std::env::temp_dir().join(format!("rflow-upgrade-two-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let settings = [
            "profiles.json",
            "guide.json",
            "guide-seen-0.8.json",
            "resume.json",
            "session.txt",
            "recording.csv",
        ];
        for file in settings {
            fs::write(dir.join(file), file.as_bytes()).unwrap();
        }
        let first = dir.join("RFlow.exe");
        let second = dir.join("startup").join("RFlow.exe");
        fs::create_dir(second.parent().unwrap()).unwrap();
        let binding = second.with_file_name("resume.json");
        fs::write(&binding, b"approved CPU_FAN curve").unwrap();
        let original = fs::read(&old).unwrap();
        for path in [&first, &second] {
            fs::copy(&old, path).unwrap();
            let backup = path.with_extension("previous.exe");
            let t = Target::open(path).unwrap();
            assert!(Target::open(path).is_err());
            let mut bad = bytes.clone();
            bad[0] ^= 1;
            assert_eq!(t.install(&bad, v), Err(INVALID));
            assert_eq!(t.install(&bytes, [0, 0, 0]), Err(INVALID));
            assert_eq!(fs::read(path).unwrap(), original);
            assert!(!backup.exists());
        }
        assert_eq!(
            install_pair(&first, &bytes, v, || Err(PERMISSION)),
            Err(PERMISSION)
        );
        for path in [&first, &second] {
            assert_eq!(fs::read(path).unwrap(), original);
            assert!(!path.with_extension("previous.exe").exists());
        }
        let startup_dir = second.parent().unwrap();
        assert_eq!(
            local_candidate(Path::new(&new), startup_dir, v).unwrap(),
            bytes
        );
        assert!(local_candidate(&first, startup_dir, v).is_none());
        for _ in 0..2 {
            install_pair(&first, &bytes, v, || {
                Target::open(&second)?.install(&bytes, v)
            })
            .unwrap();
        }
        assert!(local_candidate(&first, startup_dir, v).is_none());
        // Pre-0.8.1 installations do not carry a release signature.
        let old_v = sync::installed(Path::new(&old)).unwrap().map(u32::from);
        assert!(old_v < v);
        assert!(install_pair(&first, &original, old_v, || panic!("downgrade")).is_err());
        for path in [&first, &second] {
            assert_eq!(fs::read(path).unwrap(), bytes);
            assert_eq!(
                fs::read(path.with_extension("previous.exe")).unwrap(),
                original
            );
        }
        for file in settings {
            assert_eq!(fs::read(dir.join(file)).unwrap(), file.as_bytes());
        }
        assert_eq!(fs::read(&binding).unwrap(), b"approved CPU_FAN curve");
        fs::remove_dir_all(dir).unwrap();
    }
}
