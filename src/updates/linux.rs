//! Portable Linux installs only. The caller verifies the GitHub asset digest.
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    os::unix::fs::{DirBuilderExt, FileExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const SYSTEM: &str = "Use your software manager to update this copy of RFlow.";
const ROOT: &str = "Open RFlow as your regular user to install updates.";
const CHANGED: &str = "This copy of RFlow has changed. Reopen it and try again.";
const WRITE: &str = "Can’t install the update. Check folder permissions and free space.";
const INVALID: &str = "This update is incomplete or incompatible with your Linux system.";
const MAX_EXE: u64 = 32 * 1024 * 1024;
const SYSTEM_DIRS: &[&str] = &[
    "/usr",
    "/bin",
    "/sbin",
    "/opt",
    "/app",
    "/snap",
    "/nix/store",
    "/var/lib",
];

pub(super) fn install(archive: &[u8], version: [u32; 3]) -> Result<(), &'static str> {
    let uid = desktop_user().ok_or(ROOT)?;
    if version <= super::version(env!("CARGO_PKG_VERSION")).ok_or(INVALID)? {
        return Err("This update is not newer than your copy of RFlow.");
    }

    // On Linux current_exe resolves the launcher's symlink. Update its target
    // in place, keeping the desktop entry and ~/.local/bin/rflow intact.
    let exe = std::env::current_exe().map_err(|_| CHANGED)?;
    let parent = exe.parent().ok_or(CHANGED)?;
    let dir = fs::metadata(parent).map_err(|_| CHANGED)?;
    let running = File::open("/proc/self/exe").map_err(|_| CHANGED)?;
    let old = running.metadata().map_err(|_| CHANGED)?;
    if SYSTEM_DIRS.iter().any(|base| exe.starts_with(base))
        || old.uid() != uid
        || dir.uid() != uid
        || dir.mode() & 0o002 != 0
        || old.mode() & 0o6000 != 0
        || old.mode() & 0o100 == 0
    {
        return Err(SYSTEM);
    }
    // Serialize competing updaters and reject a stale launch before committing.
    running.try_lock().map_err(|_| CHANGED)?;
    let check_current = || {
        let current = fs::symlink_metadata(&exe).map_err(|_| CHANGED)?;
        if (old.dev(), old.ino()) != (current.dev(), current.ino()) {
            return Err(CHANGED);
        }
        Ok(())
    };
    check_current()?;
    let stage = Stage::new(parent)?;
    let next = stage.0.join("next");
    let file = File::options()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&next)
        .map_err(|_| WRITE)?;
    extract(archive, &stage.0, &file)?;
    if !valid_elf(&file).unwrap_or(false) {
        return Err(INVALID);
    }
    file.set_permissions(fs::Permissions::from_mode(old.mode() & 0o755))
        .map_err(|_| WRITE)?;
    file.sync_all().map_err(|_| WRITE)?;
    drop(file);

    let mut name = exe.as_os_str().to_owned();
    name.push(".previous");
    let backup = PathBuf::from(name);
    let previous = stage.0.join("previous");
    if let Ok(meta) = fs::symlink_metadata(&backup)
        && (!meta.is_file() || meta.uid() != uid || meta.mode() & 0o100 == 0)
    {
        return Err("Move the existing .previous file aside and try again.");
    }
    // No old executable is moved away. Even if the final rename fails the
    // launcher still resolves to the current version.
    fs::copy("/proc/self/exe", &previous).map_err(|_| WRITE)?;
    File::open(&previous)
        .and_then(|f| f.sync_all())
        .map_err(|_| WRITE)?;
    check_current()?;
    fs::rename(previous, backup).map_err(|_| WRITE)?;
    fs::rename(next, &exe).map_err(|_| WRITE)?;
    let _ = File::open(parent).and_then(|d| d.sync_all());
    Ok(())
}

fn desktop_user() -> Option<u32> {
    // Require the real, effective, saved and filesystem user IDs to agree.
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let ids = status.lines().find_map(|s| s.strip_prefix("Uid:"))?;
    let mut ids = ids.split_whitespace();
    let uid = ids.next()?;
    if uid == "0" || ids.any(|id| id != uid) {
        return None;
    }
    uid.parse().ok()
}

// Keep all temporary files private and on the destination filesystem.
struct Stage(PathBuf);

impl Stage {
    fn new(parent: &Path) -> Result<Self, &'static str> {
        let path = parent.join(format!(".rflow-update-{}", std::process::id()));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|_| WRITE)?;
        Ok(Self(path))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        for file in ["archive", "next", "previous"] {
            let _ = fs::remove_file(self.0.join(file));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

fn extract(archive: &[u8], dir: &Path, mut output: &File) -> Result<(), &'static str> {
    if archive.is_empty() || archive.len() as u64 > MAX_EXE {
        return Err(INVALID);
    }
    // A seekable input avoids deadlocking on two full pipes. Only stdout can
    // reach our staging file. Archive names never select paths on disk.
    let mut input = File::options()
        .create_new(true)
        .read(true)
        .write(true)
        .open(dir.join("archive"))
        .map_err(|_| WRITE)?;
    input
        .write_all(archive)
        .and_then(|_| input.rewind())
        .map_err(|_| WRITE)?;
    let mut tar = Command::new("/usr/bin/tar")
        .current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .args([
            "-xzOf",
            "-",
            "--no-recursion",
            "--occurrence=1",
            "--",
            "RFlow/rflow",
        ])
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Install tar and gzip, then retry the update.")?;
    let mut stdout = tar.stdout.take().unwrap().take(MAX_EXE + 1);
    let size = io::copy(&mut stdout, &mut output);
    drop(stdout);
    if !matches!(size, Ok(1..=MAX_EXE)) {
        let _ = tar.kill();
    }
    let status = tar.wait().map_err(|_| INVALID)?;
    if size.map_err(|_| WRITE)? > MAX_EXE || !status.success() {
        return Err(INVALID);
    }
    Ok(())
}

// Linux packages are little-endian ELF64, either ET_EXEC or PIE. Require
// complete loadable segments and an entry point in executable file data.
fn valid_elf(file: &File) -> io::Result<bool> {
    let machine = match std::env::consts::ARCH {
        "x86_64" => 62,
        "aarch64" => 183,
        _ => return Ok(false),
    };
    let mut h = [0; 64];
    file.read_exact_at(&mut h, 0)?;
    let field = |i| u16::from_le_bytes([h[i], h[i + 1]]);
    let count = u64::from(field(56));
    if !h.starts_with(b"\x7fELF\x02\x01\x01")
        || !matches!(field(16), 2 | 3)
        || field(18) != machine
        || h[20..24] != 1u32.to_le_bytes()
        || field(52) != 64
        || field(54) != 56
        || !(1..=128).contains(&count)
    {
        return Ok(false);
    }
    let word = |bytes: &[u8]| u64::from_le_bytes(bytes.try_into().unwrap());
    let len = file.metadata()?.len();
    let entry = word(&h[24..32]);
    let start = word(&h[32..40]);
    if entry == 0 || start < 64 || start.saturating_add(count * 56) > len {
        return Ok(false);
    }
    let mut executable = false;
    for i in 0..count {
        let mut segment = [0; 56];
        file.read_exact_at(&mut segment, start + i * 56)?;
        if segment[..4] == 1u32.to_le_bytes() {
            let offset = word(&segment[8..16]);
            let addr = word(&segment[16..24]);
            let size = word(&segment[32..40]);
            if offset.saturating_add(size) > len || size > word(&segment[40..48]) {
                return Ok(false);
            }
            executable |= segment[4] & 1 != 0 && entry >= addr && entry - addr < size;
        }
    }
    Ok(executable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn package(folder: &Path) -> Vec<u8> {
        let tar = Command::new("/usr/bin/tar")
            .current_dir(folder)
            .args(["-czf", "-", "RFlow"])
            .output()
            .unwrap();
        assert!(tar.status.success());
        tar.stdout
    }

    // Run only in a disposable copy of the test runner. This exercises the
    // kernel's handling of /proc/self/exe while replacing a running program.
    fn exercise_copy(folder: &Path) {
        let exe = folder.join("v1-x64/rflow");
        assert_eq!(std::env::current_exe().unwrap(), exe);
        assert!(folder.starts_with(std::env::temp_dir().canonicalize().unwrap()));
        let original = fs::metadata(&exe).unwrap().ino();
        let backup = exe.with_file_name("rflow.previous");
        let version = [u32::MAX, 0, 0];
        let member = folder.join("RFlow/rflow");
        let mut image = fs::read("/usr/bin/true").unwrap();
        fs::write(&member, &image).unwrap();
        let valid = package(folder);
        assert!(install(&valid, [0; 3]).is_err());
        assert_eq!(install(b"bad gzip", version), Err(INVALID));
        File::options()
            .write(true)
            .open(&member)
            .unwrap()
            .set_len(MAX_EXE + 1)
            .unwrap();
        assert_eq!(install(&package(folder), version), Err(INVALID));
        image[18..20].fill(0); // Invalid e_machine.
        fs::write(&member, &image).unwrap();
        assert_eq!(install(&package(folder), version), Err(INVALID));
        assert!(!backup.exists());

        // A conflict during backup must leave both the old app and the
        // unrelated file untouched. Retrying after resolving it should work.
        symlink(folder.join("settings"), &backup).unwrap();
        assert!(install(&valid, version).is_err());
        assert!(backup.is_symlink());
        assert_eq!(fs::metadata(&exe).unwrap().ino(), original);
        fs::remove_file(backup).unwrap();
        install(&valid, version).unwrap();
    }

    #[test]
    fn portable_update_keeps_launcher_and_recoverable_backup() {
        const FIXTURE: &str = "RFLOW_TEST_PORTABLE_UPDATE_DIR";
        if desktop_user().is_none() {
            assert_eq!(install(&[], [0; 3]), Err(ROOT));
            return;
        }
        if let Some(dir) = std::env::var_os(FIXTURE) {
            exercise_copy(Path::new(&dir));
            return;
        }
        let temp = std::env::temp_dir().canonicalize().unwrap();
        let dir = temp.join(format!("rflow-portable-test-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let installed = dir.join("v1-x64");
        fs::create_dir(&installed).unwrap();
        fs::create_dir(dir.join("RFlow")).unwrap();
        fs::write(dir.join("RFlow/extra"), "unrelated archive member").unwrap();
        fs::write(dir.join("settings"), "preserve").unwrap();
        let runner = std::env::current_exe().unwrap();
        let exe = installed.join("rflow");
        let link = dir.join("rflow");
        fs::copy(&runner, &exe).unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o750)).unwrap();
        symlink(&exe, &link).unwrap();
        let result = Command::new(&link)
            .current_dir(&installed)
            .env(FIXTURE, &dir)
            .arg("portable_update_keeps_launcher_and_recoverable_backup")
            .status()
            .unwrap();
        assert!(result.success());
        assert_eq!(fs::read_link(&link).unwrap(), exe);
        assert!(fs::read(&link).unwrap() == fs::read("/usr/bin/true").unwrap());
        assert_eq!(fs::metadata(&exe).unwrap().mode() & 0o777, 0o750);
        assert_eq!(fs::read(dir.join("settings")).unwrap(), b"preserve");
        assert_eq!(fs::read_dir(&installed).unwrap().count(), 2);
        fs::rename(installed.join("rflow.previous"), &exe).unwrap();
        assert!(fs::read(&link).unwrap() == fs::read(runner).unwrap());
        fs::remove_dir_all(dir).unwrap();
    }
}
