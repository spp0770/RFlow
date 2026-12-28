//! Swap an authenticated release into a validated local program directory.
//! Keep the current image in place until the backup and new image are durable.
use std::{
    fs::{self, File},
    io::{self, Write},
    mem::offset_of,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
};
use windows_sys::Win32::{
    Foundation::{ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED},
    Storage::FileSystem::*,
};

fn regular(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0 {
        return Err(io::Error::other("Expected a regular file"));
    }
    Ok(info)
}

fn existing(path: &Path) -> io::Result<File> {
    File::options()
        .read(true)
        .access_mode(FILE_GENERIC_READ | DELETE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

fn rename(file: &File, destination: &Path) -> io::Result<()> {
    const REPLACE_IF_EXISTS: u32 = 1;
    const POSIX_SEMANTICS: u32 = 2;
    let name: Vec<_> = destination.as_os_str().encode_wide().collect();
    if name.len() > 32767 || name.contains(&0) {
        return Err(io::Error::other("Invalid executable path"));
    }
    let bytes = name.len() * size_of::<u16>();
    let size = size_of::<FILE_RENAME_INFO>() + bytes;
    // FILE_RENAME_INFO has a variable-length UTF-16 tail. Allocate pointer-
    // aligned storage with room for that tail and a trailing zero.
    let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    unsafe {
        (*info).Anonymous.Flags = REPLACE_IF_EXISTS | POSIX_SEMANTICS;
        (*info).FileNameLength = bytes as u32;
        let tail = buffer
            .as_mut_ptr()
            .byte_add(offset_of!(FILE_RENAME_INFO, FileName));
        name.as_ptr()
            .copy_to_nonoverlapping(tail.cast(), name.len());
        if SetFileInformationByHandle(
            file.as_raw_handle(),
            FileRenameInfoEx,
            info.cast(),
            size as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn pending(path: &Path) -> PathBuf {
    path.with_extension(format!("{}.pending", std::process::id()))
}

fn unsupported(e: &io::Error) -> bool {
    matches!(
        e.raw_os_error().map(|n| n as u32),
        Some(ERROR_INVALID_FUNCTION | ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED)
    )
}

// Only called with a fresh temporary name we successfully created.
fn move_pending(tmp: &Path, path: &Path) -> io::Result<()> {
    fs::rename(tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(tmp);
    })
}

fn create(tmp: &Path) -> io::Result<File> {
    File::options()
        .write(true)
        .create_new(true)
        .access_mode(FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES | DELETE)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(tmp)
}

fn discard(file: &File) {
    // Discard only the file created above, by handle, even if a path changed.
    let delete = FILE_DISPOSITION_INFO { DeleteFile: true };
    unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const delete).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        );
    }
}

fn staged(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
    before_swap: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let tmp = pending(path);
    let mut file = create(&tmp)?;
    let result = (|| {
        write(&mut file)?;
        file.sync_all()?;
        if regular(&file)?.nNumberOfLinks != 1 {
            return Err(io::Error::other("Linked update file"));
        }
        before_swap()
    })();
    result.inspect_err(|_| discard(&file))?;
    match rename(&file, path) {
        Err(e) if unsupported(&e) => {
            // Older filesystems may only support ordinary replacement of an
            // idle executable. Never move or unlink the destination first.
            drop(file);
            move_pending(&tmp, path)
        }
        result => result.inspect_err(|_| discard(&file)),
    }
}

fn backup(target: &Path) -> io::Result<()> {
    let mut old = existing(target)?;
    let info = regular(&old)?;
    let backup = target.with_extension("previous.exe");
    let previous = match existing(&backup) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        result => Some(regular(&result?)?),
    };
    // A previous attempt can have committed the backup but failed the swap.
    // Reuse it only if those two names refer to the very same file.
    if info.nNumberOfLinks == 2
        && previous.is_some_and(|p| {
            p.nNumberOfLinks == 2
                && p.dwVolumeSerialNumber == info.dwVolumeSerialNumber
                && p.nFileIndexHigh == info.nFileIndexHigh
                && p.nFileIndexLow == info.nFileIndexLow
        })
    {
        return Ok(());
    }
    if info.nNumberOfLinks != 1 || previous.is_some_and(|p| p.nNumberOfLinks != 1) {
        return Err(io::Error::other("Unexpected executable hard links"));
    }

    // Windows will not unlink the last name of a running image. Give it a
    // second name as the recovery copy before replacing the main name.
    let tmp = pending(&backup);
    match fs::hard_link(target, &tmp) {
        Ok(()) => move_pending(&tmp, &backup),
        Err(e) if unsupported(&e) => staged(
            &backup,
            |out| io::copy(&mut old, out).map(|_| ()),
            || Ok(()),
        ),
        Err(e) => Err(e),
    }
}

pub(super) fn program(target: &Path, bytes: &[u8]) -> io::Result<()> {
    if !target.is_absolute() || bytes.is_empty() {
        return Err(io::Error::other("Missing executable or absolute path"));
    }
    staged(target, |file| file.write_all(bytes), || backup(target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, path::PathBuf, process::Command};

    fn folder(case: &str, pid: u32) -> PathBuf {
        env::temp_dir().join(format!("rflow-replace-{case}-{pid}"))
    }

    #[test]
    fn swap_running_copy() {
        const CHILD: &str = "RFLOW_REPLACE_TEST_PARENT";
        const MARKER: &[u8] = b"RFlow test update";
        if let Ok(pid) = env::var(CHILD) {
            let exe = env::current_exe().unwrap();
            assert_eq!(exe, folder("live", pid.parse().unwrap()).join("RFlow.exe"));
            let mut next = fs::read(&exe).unwrap();
            next.extend(MARKER);
            program(&exe, &next).unwrap();
            return;
        }
        let dir = folder("live", std::process::id());
        fs::create_dir(&dir).unwrap();
        let exe = dir.join("RFlow.exe");
        let backup = dir.join("RFlow.previous.exe");
        let mut original = fs::read(env::current_exe().unwrap()).unwrap();
        fs::write(&exe, &original).unwrap();
        fs::write(&backup, b"earlier version").unwrap();
        let (_, module) = module_path!().split_once("::").unwrap();
        let output = Command::new(&exe)
            .arg("--exact")
            .arg(format!("{module}::swap_running_copy"))
            .env(CHILD, std::process::id().to_string())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(fs::read(&backup).unwrap() == original);
        original.extend(MARKER);
        assert!(fs::read(&exe).unwrap() == original);
        fs::remove_file(exe).unwrap();
        fs::remove_file(backup).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn refuses_locks_and_hard_links_without_clobbering_files() {
        let dir = folder("lock", std::process::id());
        fs::create_dir(&dir).unwrap();
        let target = dir.join("RFlow.exe");
        let backup = dir.join("RFlow.previous.exe");
        let other = dir.join("other");
        fs::write(&target, b"original").unwrap();
        fs::write(&other, b"unrelated").unwrap();
        let lock = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&target)
            .unwrap();
        assert!(program(&target, b"update").is_err());
        assert!(!backup.exists());
        drop(lock);
        fs::hard_link(&other, &backup).unwrap();
        assert!(program(&target, b"update").is_err());
        assert_eq!(fs::read(&other).unwrap(), b"unrelated");
        assert_eq!(fs::read(&target).unwrap(), b"original");
        fs::remove_file(backup).unwrap();
        fs::hard_link(&target, dir.join("alias")).unwrap();
        assert!(program(&target, b"update").is_err());
        fs::remove_file(dir.join("alias")).unwrap();
        fs::remove_file(target).unwrap();
        fs::remove_file(other).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn retries_an_interrupted_swap_and_keeps_settings() {
        let dir = folder("retry", std::process::id());
        fs::create_dir(&dir).unwrap();
        let target = dir.join("RFlow.exe");
        let previous = dir.join("RFlow.previous.exe");
        let settings = dir.join("resume.json");
        fs::write(&target, b"original").unwrap();
        fs::write(&settings, b"unchanged").unwrap();
        backup(&target).unwrap();
        program(&target, b"release").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"release");
        assert_eq!(fs::read(&previous).unwrap(), b"original");
        assert_eq!(fs::read(&settings).unwrap(), b"unchanged");
        fs::remove_file(target).unwrap();
        fs::remove_file(previous).unwrap();
        fs::remove_file(settings).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn ordinary_rename_fallback_cleans_up_on_failure() {
        let dir = folder("fallback", std::process::id());
        fs::create_dir(&dir).unwrap();
        let target = dir.join("RFlow.exe");
        let tmp = pending(&target);
        fs::write(&target, b"original").unwrap();
        fs::write(&tmp, b"update").unwrap();
        let lock = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&target)
            .unwrap();
        assert!(move_pending(&tmp, &target).is_err());
        assert!(!tmp.exists());
        assert_eq!(fs::read(&target).unwrap(), b"original");
        drop(lock);
        fs::write(&tmp, b"update").unwrap();
        move_pending(&tmp, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"update");
        fs::remove_file(target).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
