//! Windows only, after the user explicitly selects Install PawnIO.
//! The URL, size, digest and arguments are fixed for a reviewed release.
//! https://github.com/microsoft/winget-pkgs/tree/master/manifests/n/namazso/PawnIO/2.2.0
use super::{Outcome, Progress};
use crate::worker::Result;
use std::{
    ffi::c_void,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    mem::size_of,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    process::Command,
    ptr::{null, null_mut},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_SUCCESS_REBOOT_REQUIRED, INVALID_HANDLE_VALUE},
        Networking::WinHttp::*,
        Security::{
            Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash},
            WinTrust::*,
        },
        Storage::FileSystem::FILE_SHARE_READ,
        UI::Shell::IsUserAnAdmin,
    },
    core::w,
};

const SIZE: usize = 3_410_960;
const DIGEST: [u8; 32] = [
    0x1f, 0x51, 0x9a, 0x22, 0xe4, 0x71, 0x87, 0xf7, 0x0a, 0x13, 0x79, 0xa4, 0x8c, 0xa6, 0x04, 0x98,
    0x1c, 0x4f, 0xcf, 0x69, 0x4f, 0x4e, 0x65, 0xb7, 0x34, 0xaa, 0xa7, 0x4a, 0x9f, 0xba, 0x30, 0x32,
];
const NETWORK: &str = "Couldn’t download PawnIO. Check your connection and try again.";
const VERIFY: &str = "The installer failed verification. Nothing was run.";
const STAGE: &str = "Couldn’t prepare the installer in Program Files. Check permissions.";

struct Http(*mut c_void);
impl Http {
    fn new(handle: *mut c_void) -> Result<Self> {
        if handle.is_null() {
            Err(NETWORK.into())
        } else {
            Ok(Self(handle))
        }
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn fetch(progress: &Progress) -> Result<Vec<u8>> {
    let start = Instant::now();
    unsafe {
        let session = Http::new(WinHttpOpen(
            w!("RFlow/0.7"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        if WinHttpSetTimeouts(session.0, 8000, 10000, 10000, 15000) == 0 {
            return Err(NETWORK.into());
        }
        let conn = Http::new(WinHttpConnect(session.0, w!("github.com"), 443, 0))?;
        let req = Http::new(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            w!("/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe"),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        // WinHTTP's default redirect policy forbids HTTPS to HTTP.
        if WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(req.0, null_mut()) == 0
        {
            return Err(NETWORK.into());
        }
        let mut status = 0u32;
        let mut size = 4;
        if WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        ) == 0
            || status != 200
        {
            return Err(NETWORK.into());
        }
        let mut bytes = Vec::with_capacity(SIZE);
        let mut chunk = [0u8; 32768];
        loop {
            progress.check()?;
            let mut n = 0;
            if start.elapsed() > Duration::from_secs(90)
                || WinHttpReadData(req.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut n)
                    == 0
            {
                return Err(NETWORK.into());
            }
            if n == 0 {
                break;
            }
            if bytes.len() + n as usize > SIZE {
                return Err(VERIFY.into());
            }
            bytes.extend_from_slice(&chunk[..n as usize]);
            progress.percent(bytes.len() * 100 / SIZE);
        }
        Ok(bytes)
    }
}

fn check_digest(data: &[u8]) -> Result<()> {
    let mut hash = [0u8; 32];
    if data.len() != SIZE
        || unsafe {
            BCryptHash(
                BCRYPT_SHA256_ALG_HANDLE,
                null(),
                0,
                data.as_ptr(),
                SIZE as u32,
                hash.as_mut_ptr(),
                32,
            )
        } != 0
        || hash != DIGEST
    {
        return Err(VERIFY.into());
    }
    Ok(())
}

fn authentic(path: &Path, file: &File) -> Result<()> {
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: name.as_ptr(),
        hFile: file.as_raw_handle(),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &raw mut info,
        },
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    unsafe {
        let code = WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast());
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast());
        if code != 0 {
            return Err("Windows couldn’t verify the PawnIO signature. Nothing was run.".into());
        }
    }
    Ok(())
}

// Only use a fresh directory directly inside Program Files. Never reuse an
// existing directory or run from a user-controlled temporary directory.
struct Stage(PathBuf);
impl Stage {
    fn create(parent: &Path) -> Result<Self> {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = parent.join(format!("RFlow-setup-{}-{id}", std::process::id()));
        fs::create_dir(&dir).map_err(|_| STAGE)?;
        Ok(Self(dir))
    }
    fn path(&self) -> PathBuf {
        self.0.join("PawnIO_setup.exe")
    }
    fn verify(&self, bytes: &[u8]) -> Result<File> {
        check_digest(bytes)?;
        let path = self.path();
        File::create_new(&path)
            .and_then(|mut f| f.write_all(bytes))
            .map_err(|_| STAGE)?;
        // Keep this handle through launch to prevent write/delete races.
        let mut file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)
            .map_err(|_| STAGE)?;
        let mut stored = Vec::with_capacity(SIZE);
        (&mut file)
            .take(SIZE as u64 + 1)
            .read_to_end(&mut stored)
            .map_err(|_| STAGE)?;
        if stored != bytes {
            return Err(VERIFY.into());
        }
        authentic(&path, &file)?;
        Ok(file)
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.path());
        let _ = fs::remove_dir(&self.0);
    }
}

fn outcome(code: Option<i32>) -> Result<Outcome> {
    match code {
        Some(0) => Ok(Outcome::Installed),
        Some(n) if n == ERROR_SUCCESS_REBOOT_REQUIRED as i32 => Ok(Outcome::Restart),
        Some(1223) => Err("Setup was canceled. You can continue with limited readings.".into()),
        Some(n) => Err(format!(
            "PawnIO setup returned code {n}. Check access before retrying."
        )),
        None => Err("PawnIO setup did not finish normally. Check access again.".into()),
    }
}

pub(super) fn run(progress: &Progress) -> Result<Outcome> {
    if unsafe { IsUserAnAdmin() } == 0 || !super::missing() {
        return Err("Access has changed. Check again before installing.".into());
    }
    let bytes = fetch(progress)?;
    progress.check()?;
    let stage = Stage::create(&crate::startup::system_path(true)?)?;
    let _locked = stage.verify(&bytes)?;
    if !super::missing() {
        return Err("PawnIO was detected during setup. Check access again.".into());
    }
    progress.begin_install()?;
    let status = Command::new(stage.path())
        .current_dir(&stage.0)
        .args(["-install", "-silent"])
        .status()
        .map_err(|_| "Windows could not run the verified installer.")?;
    outcome(status.code())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_truncated_or_substituted_files_and_maps_restart() {
        assert!(check_digest(&[]).is_err());
        assert!(check_digest(&vec![1; SIZE]).is_err());
        assert_eq!(outcome(Some(3010)).unwrap(), Outcome::Restart);
        assert_eq!(outcome(Some(0)).unwrap(), Outcome::Installed);
        assert!(outcome(Some(1223)).is_err());
        assert!(outcome(Some(1234)).is_err());
    }
    #[test]
    fn unsigned_data_is_rejected_by_windows() {
        let dir = Stage::create(&std::env::temp_dir()).unwrap();
        fs::write(dir.path(), b"unsigned").unwrap();
        let file = File::open(dir.path()).unwrap();
        assert!(authentic(&dir.path(), &file).is_err());
    }
    #[test]
    fn optional_live_verification_never_executes_the_installer() {
        if std::env::var_os("RFLOW_VERIFY_DOWNLOAD").is_none() {
            return;
        }
        let bytes = fetch(&Progress::default()).unwrap();
        let stage = Stage::create(&std::env::temp_dir()).unwrap();
        let _locked = stage.verify(&bytes).unwrap();
        assert!(OpenOptions::new().write(true).open(stage.path()).is_err());
    }
}
