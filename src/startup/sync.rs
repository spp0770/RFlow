//! Task Scheduler runs this short-lived action before the controller.
//! WinGet's portable folder is untrusted. Never execute it, load a module
//! from it or read a path supplied by the package. Verify the bytes in
//! memory, then write those same bytes to the protected folder.
use super::{atomic_file, err, root, signature, system_path};
use crate::worker::Result;
use std::{
    fs,
    io::Read,
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::null_mut,
};
use windows_sys::{
    Win32::{
        Storage::FileSystem::*,
        UI::Shell::{CSIDL_LOCAL_APPDATA, SHGetFolderPathW},
    },
    core::w,
};

const PACKAGE: &str = r"spp0770.RFlow_Microsoft.Winget.Source_8wekyb3d8bbwe\RFlow.exe";
const LIMIT: u64 = 16 * 1024 * 1024;
type Version = [u16; 3];

pub(super) fn signed_version(bytes: &[u8]) -> Option<Version> {
    let (binary, signature) = bytes.split_at_checked(bytes.len().checked_sub(70)?)?;
    signature::verified_version(binary, signature)
}

pub(super) fn user_data() -> Option<PathBuf> {
    let mut buf = [0u16; 260];
    let status = unsafe {
        SHGetFolderPathW(
            null_mut(),
            CSIDL_LOCAL_APPDATA as i32,
            null_mut(),
            0,
            buf.as_mut_ptr(),
        )
    };
    if status != 0 {
        return None;
    }
    let n = buf.iter().position(|&x| x == 0)?;
    Some(PathBuf::from(String::from_utf16(&buf[..n]).ok()?))
}
fn packages() -> impl Iterator<Item = PathBuf> {
    let machine = system_path(true).ok().map(|p| p.join(r"WinGet\Packages"));
    [
        user_data().map(|p| p.join(r"Microsoft\WinGet\Packages")),
        machine,
    ]
    .into_iter()
    .flatten()
    .map(|p| p.join(PACKAGE))
}

fn local(path: &Path) -> bool {
    path.is_absolute()
        && matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
        && !path.components().any(|c| matches!(c, Component::ParentDir))
}
pub(super) fn plain(path: &Path) -> bool {
    local(path)
        && path
            .ancestors()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .all(|p| {
                fs::symlink_metadata(p)
                    .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
            })
}

pub(super) fn read_package(path: &Path) -> Option<Vec<u8>> {
    if !plain(path) {
        return None;
    }
    let file = fs::File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .security_qos_flags(SECURITY_ANONYMOUS)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file()
        || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || !(71..=LIMIT).contains(&meta.len())
    {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == meta.len()).then_some(bytes)
}

// Only inspect PE resources in the existing installation. Never
// ask Windows to load image metadata from a user-controlled candidate.
pub(super) fn installed(path: &Path) -> Option<Version> {
    if !plain(path) {
        return None;
    }
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let n = GetFileVersionInfoSizeW(path.as_ptr(), null_mut());
        if !(1..=65536).contains(&n) {
            return None;
        }
        let mut data = vec![0u8; n as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, n, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let mut info = null_mut();
        let mut len = 0;
        if VerQueryValueW(data.as_ptr().cast(), w!("\\"), &mut info, &mut len) == 0
            || info.is_null()
            || (len as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let fixed = info.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        if fixed.dwSignature != 0xfeef04bd {
            return None;
        }
        Some([
            (fixed.dwFileVersionMS >> 16) as u16,
            fixed.dwFileVersionMS as u16,
            (fixed.dwFileVersionLS >> 16) as u16,
        ])
    }
}

#[cfg(test)]
fn stage(
    dir: &Path,
    packages: impl IntoIterator<Item = PathBuf>,
    verify: fn(&[u8]) -> Option<Version>,
) -> Result<bool> {
    let target = dir.join("RFlow.exe");
    let best = installed(&target).ok_or("Unknown installed version")?;
    let Some(bytes) = select(packages, verify, best) else {
        return Ok(false);
    };
    commit(dir, &bytes)?;
    Ok(true)
}

fn select(
    packages: impl IntoIterator<Item = PathBuf>,
    verify: fn(&[u8]) -> Option<Version>,
    mut best: Version,
) -> Option<Vec<u8>> {
    let mut candidate = None;
    for file in packages {
        if let Some(bytes) = read_package(&file)
            && let Some(v) = verify(&bytes)
            && v > best
        {
            best = v;
            candidate = Some(bytes);
        }
    }
    candidate
}

fn commit(dir: &Path, bytes: &[u8]) -> Result<()> {
    let old = fs::read(dir.join("RFlow.exe")).map_err(err)?;
    atomic_file(dir, "RFlow.previous.exe", &old)?;
    atomic_file(dir, "RFlow.exe", bytes)
}

pub fn sync_at_logon() {
    // Limit delays even if another program has locked the package.
    let Ok(dir) = root() else {
        return;
    };
    if std::env::current_exe().ok().as_deref() != Some(dir.join("RFlowSync.exe").as_path())
        || !dir.join("resume.json").is_file()
    {
        return;
    }
    let Some(current) = installed(&dir.join("RFlow.exe")) else {
        return;
    };
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let Ok(_thread) = std::thread::Builder::new().spawn(move || {
        let _ = tx.send(select(packages(), signed_version, current));
    }) else {
        return;
    };
    if let Ok(Some(bytes)) = rx.recv_timeout(std::time::Duration::from_secs(5)) {
        // Keep writes on the main thread. A package read timeout can never
        // interrupt the atomic replacement or race the second task action.
        let _ = commit(&dir, &bytes);
    }
}

// Called only from the protected controller after Task Scheduler has reaped
// the previous helper. This also carries forward fixes to the sync code.
pub(super) fn refresh_helper(dir: &Path) {
    let path = dir.join("RFlow.exe");
    if let Some(installed) = installed(&dir.join("RFlowSync.exe"))
        && let Some(bytes) = read_package(&path)
        && signed_version(&bytes).is_some_and(|v| v > installed)
    {
        let _ = atomic_file(dir, "RFlowSync.exe", &bytes);
    }
}

// A WinGet alias may be reported as our image path. Keep the alias in
// place and admit only its standard, non-reparse package target.
pub fn update_executable() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    if plain(&exe) {
        return Some(exe);
    }
    if !plain(exe.parent()?) || !exe.is_symlink() {
        return None;
    }
    let target = fs::read_link(exe).ok()?;
    packages().find(|p| p.as_os_str().eq_ignore_ascii_case(target.as_os_str()) && plain(p))
}

pub fn verified_release() -> bool {
    let Some(exe) = update_executable() else {
        return false;
    };
    let Some(bytes) = read_package(&exe) else {
        return false;
    };
    signed_version(&bytes).is_some_and(|version| Some(version) == installed(&exe))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn version() -> Version {
        [
            env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap(),
            env!("CARGO_PKG_VERSION_MINOR").parse().unwrap(),
            env!("CARGO_PKG_VERSION_PATCH").parse().unwrap(),
        ]
    }
    // Substitute the authentication result only. Exercise the real version
    // resource, file admission, backup and replacement without touching startup.
    fn fake_signature(b: &[u8]) -> Option<Version> {
        let mut v = version();
        match b[0] {
            0 => return None,
            1 => return Some([0, 0, 0]),
            n => v[2] += u16::from(n - 2),
        }
        Some(v)
    }
    #[test]
    fn only_a_newer_verified_package_replaces_the_controller() {
        let dir = std::env::temp_dir().join(format!("rflow-sync-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let target = dir.join("RFlow.exe");
        let copy = dir.join("RFlow.previous.exe");
        let profile = dir.join("resume.json");
        let package = dir.join(PACKAGE);
        fs::create_dir(package.parent().unwrap()).unwrap();
        fs::copy(std::env::current_exe().unwrap(), &target).unwrap();
        fs::write(&profile, b"untouched").unwrap();
        assert_eq!(installed(&target), Some(version()));
        let original = fs::read(&target).unwrap();
        assert_eq!(stage(&dir, [package.clone()], fake_signature), Ok(false));
        for n in 0..=2 {
            fs::write(&package, [n; 100]).unwrap();
            assert_eq!(stage(&dir, [package.clone()], fake_signature), Ok(false));
        }
        assert!(!copy.exists());
        fs::write(&package, [3; 100]).unwrap();
        assert_eq!(stage(&dir, [package.clone()], signed_version), Ok(false));
        assert_eq!(fs::read(&target).unwrap(), original);
        let other = dir.join("machine.exe");
        fs::write(&other, [4; 100]).unwrap();
        // Locked target must remain intact. Don't ever move the live controller out of the way.
        let lock = fs::File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&target)
            .unwrap();
        assert!(stage(&dir, [other.clone()], fake_signature).is_err());
        assert_eq!(fs::read(&target).unwrap(), original);
        drop(lock);
        assert_eq!(stage(&dir, [other, package], fake_signature), Ok(true));
        assert_eq!(fs::read(&target).unwrap(), [4; 100]);
        assert_eq!(fs::read(&copy).unwrap(), original);
        assert_eq!(fs::read(&profile).unwrap(), b"untouched");
        fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn packaged_release_upgrades_previous_installation_once() {
        let Some(new) = std::env::var_os("RFLOW_TEST_SIGNED_PACKAGE") else {
            return;
        };
        let old = std::env::var_os("RFLOW_TEST_OLD_PACKAGE").expect("prior release");
        let dir = std::env::temp_dir().join(format!("rflow-upgrade-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let target = dir.join("RFlow.exe");
        let profile = dir.join("resume.json");
        let package = dir.join(PACKAGE);
        fs::create_dir(package.parent().unwrap()).unwrap();
        fs::copy(old, &target).unwrap();
        fs::copy(new, &package).unwrap();
        fs::write(&profile, b"unchanged").unwrap();
        let prior = fs::read(&target).unwrap();
        assert!(installed(&target).unwrap() < version());
        assert_eq!(stage(&dir, [package.clone()], signed_version), Ok(true));
        assert_eq!(installed(&target), Some(version()));
        assert_eq!(fs::read(&target).unwrap(), fs::read(&package).unwrap());
        assert_eq!(stage(&dir, [package], signed_version), Ok(false));
        assert_eq!(fs::read(dir.join("RFlow.previous.exe")).unwrap(), prior);
        assert_eq!(fs::read(&profile).unwrap(), b"unchanged");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn malformed_packages_and_non_local_paths_are_rejected() {
        for bad in [
            r"\\server\share\RFlow.exe",
            r"\\.\pipe\RFlow.exe",
            r"RFlow.exe",
            r"C:\a\..\RFlow.exe",
        ] {
            assert!(!local(Path::new(bad)));
        }
        for n in [0, 1, 69, 70, 71, 120] {
            assert_eq!(signed_version(&vec![0; n]), None);
        }
    }
}
