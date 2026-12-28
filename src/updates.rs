//! A manual, metadata-only check. No startup traffic, installer, or remote URLs to execute.
use serde::Deserialize;
use std::thread::{Builder, JoinHandle};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const LIMIT: usize = 512 * 1024;
const NETWORK: &str = "Couldn’t reach GitHub. Try again later.";
const INVALID: &str = "Couldn’t read GitHub releases. Try again later.";
const MANUAL: &str = "Visit github.com/spp0770/RFlow/releases in your browser.";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default)]
pub struct State {
    task: Option<JoinHandle<Result<Option<Update>>>>,
    update: Option<Update>,
    message: String,
    #[cfg(target_os = "linux")]
    browser: Option<std::process::Child>,
}

impl State {
    pub fn check(&mut self) {
        if self.busy() {
            return;
        }
        self.update = None;
        self.task = Builder::new().spawn(check_github).ok();
        self.message = if self.busy() {
            "Checking GitHub for updates…"
        } else {
            "Couldn’t start the check. Try again."
        }
        .into();
    }

    pub fn busy(&self) -> bool {
        self.task.is_some()
    }

    pub fn poll(&mut self) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(child) = self.browser.as_mut()
            && let Ok(Some(status)) = child.try_wait()
        {
            self.browser = None;
            if !status.success() && self.available() {
                self.message = MANUAL.into();
                return true;
            }
        }
        let Some(task) = self.task.take_if(|t| t.is_finished()) else {
            return false;
        };
        self.message = match task.join().unwrap_or(Err(INVALID)) {
            Ok(Some(update)) => {
                self.update = Some(update);
                let kind = if update.preview { " preview" } else { "" };
                format!("RFlow {}{kind} is available.", update.tag())
            }
            Ok(None) => format!("RFlow v{CURRENT} is up to date."),
            Err(error) => error.into(),
        };
        true
    }

    pub fn message(&self) -> &str {
        if self.message.is_empty() {
            "Check GitHub for releases, including previews."
        } else {
            &self.message
        }
    }

    pub fn available(&self) -> bool {
        self.update.is_some()
    }

    pub fn open_release(&mut self) {
        let Some(update) = self.update else { return };
        let url = format!(
            "https://github.com/spp0770/RFlow/releases/tag/{}",
            update.tag()
        );
        #[cfg(windows)]
        if !open_browser(&url) {
            self.message = MANUAL.into();
        }
        #[cfg(target_os = "linux")]
        if self.browser.is_none() {
            self.browser = open_browser(&url);
            if self.browser.is_none() {
                self.message = MANUAL.into();
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Update {
    version: [u32; 3],
    preview: bool,
}

impl Update {
    fn tag(self) -> String {
        let [a, b, c] = self.version;
        format!("v{a}.{b}.{c}")
    }
}

fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.');
    let mut numbers = [0; 3];
    for number in &mut numbers {
        let s = parts.next()?;
        if !s.bytes().all(|b| b.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0')) {
            return None;
        }
        *number = s.parse().ok()?;
    }
    parts.next().is_none().then_some(numbers)
}

fn check_github() -> Result<Option<Update>> {
    let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "windows-x64.zip",
        ("linux", "x86_64") => "linux-x64.tar.gz",
        ("linux", "aarch64") => "linux-arm64.tar.gz",
        _ => return Err("No update package for this platform."),
    };
    select(&fetch()?, platform, version(CURRENT).ok_or(INVALID)?)
}

// RFlow previews use plain vX.Y.Z tags with GitHub's prerelease flag.
// The /latest endpoint would omit them. Ignore all remote links and release text.
fn select(bytes: &[u8], platform: &str, current: [u32; 3]) -> Result<Option<Update>> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
        draft: bool,
        prerelease: bool,
        assets: Vec<Asset>,
    }
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        state: String,
    }
    if bytes.len() > LIMIT {
        return Err(INVALID);
    }
    let releases: Vec<Release> = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let latest = releases
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let version = version(r.tag_name.strip_prefix('v')?)?;
            let expected = format!("RFlow-{}-{platform}", r.tag_name);
            r.assets
                .iter()
                .any(|a| a.state == "uploaded" && a.name == expected)
                .then_some(Update {
                    version,
                    preview: r.prerelease,
                })
        })
        .max_by_key(|u| u.version)
        .ok_or("No matching RFlow release found on GitHub.")?;
    Ok((latest.version > current).then_some(latest))
}

#[cfg(windows)]
fn fetch() -> Result<Vec<u8>> {
    use std::{
        ffi::c_void,
        ptr::{null, null_mut},
        time::{Duration, Instant},
    };
    use windows_sys::{Win32::Networking::WinHttp::*, core::w};

    struct Http(*mut c_void);
    impl Http {
        fn new(raw: *mut c_void) -> Result<Self> {
            if raw.is_null() {
                Err(NETWORK)
            } else {
                Ok(Self(raw))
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
    let start = Instant::now();
    unsafe {
        let session = Http::new(WinHttpOpen(
            w!("RFlow"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        if WinHttpSetTimeouts(session.0, 4000, 4000, 4000, 6000) == 0 {
            return Err(NETWORK);
        }
        let conn = Http::new(WinHttpConnect(session.0, w!("api.github.com"), 443, 0))?;
        let req = Http::new(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            w!("/repos/spp0770/RFlow/releases?per_page=20"),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        if WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            (&raw const policy).cast(),
            4,
        ) == 0
            || WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(req.0, null_mut()) == 0
        {
            return Err(NETWORK);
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
            return Err(NETWORK);
        }
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 16384];
        loop {
            let mut n = 0;
            if start.elapsed() > Duration::from_secs(15)
                || WinHttpReadData(req.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut n)
                    == 0
            {
                return Err(NETWORK);
            }
            if n == 0 {
                return Ok(bytes);
            }
            if bytes.len() + n as usize > LIMIT {
                return Err(INVALID);
            }
            bytes.extend_from_slice(&chunk[..n as usize]);
        }
    }
}

#[cfg(windows)]
fn open_browser(url: &str) -> bool {
    use std::ptr::{null, null_mut};
    use windows_sys::{
        Win32::{
            Foundation::CloseHandle,
            Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
            System::Threading::{GetCurrentProcess, OpenProcessToken},
            UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        },
        core::w,
    };
    // A user-configured URL handler must never inherit the sign-in task's rights.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&raw mut elevation).cast(),
            size_of_val(&elevation) as u32,
            &mut size,
        );
        CloseHandle(token);
        if ok == 0 || elevation.TokenIsElevated != 0 {
            return false;
        }
        let url: Vec<u16> = url.encode_utf16().chain([0]).collect();
        ShellExecuteW(
            null_mut(),
            w!("open"),
            url.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        ) as isize
            > 32
    }
}

#[cfg(target_os = "linux")]
fn fetch() -> Result<Vec<u8>> {
    use std::{
        io::Read,
        process::{Command, Stdio},
    };
    // Disable curlrc before all other flags. Bound the pipe even on older curl versions.
    let mut child = Command::new("/usr/bin/curl")
        .args([
            "-q",
            "--fail",
            "--silent",
            "--proto",
            "=https",
            "--connect-timeout",
            "4",
            "--max-time",
            "15",
            "--max-filesize",
            &LIMIT.to_string(),
            "--user-agent",
            "RFlow",
            "--write-out",
            "%{http_code}",
            "https://api.github.com/repos/spp0770/RFlow/releases?per_page=20",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Install curl to check for updates.")?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or(NETWORK)?
        .take(LIMIT as u64 + 4)
        .read_to_end(&mut bytes);
    if !child.wait().map_err(|_| NETWORK)?.success() || read.is_err() || !bytes.ends_with(b"200") {
        return Err(NETWORK);
    }
    bytes.truncate(bytes.len() - 3);
    Ok(bytes)
}

#[cfg(target_os = "linux")]
fn open_browser(url: &str) -> Option<std::process::Child> {
    use std::process::{Command, Stdio};
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let mut ids = status
        .lines()
        .find_map(|s| s.strip_prefix("Uid:"))?
        .split_whitespace();
    let uid = ids.next()?;
    if uid == "0" || ids.next()? != uid {
        return None;
    }
    Command::new("/usr/bin/xdg-open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    const WIN: &str = "windows-x64.zip";
    const ARM: &str = "linux-arm64.tar.gz";

    #[test]
    fn versions_are_canonical_and_numeric() {
        assert_eq!(version("0.12.3"), Some([0, 12, 3]));
        for bad in [
            "",
            "0.8",
            "0.8.0.1",
            "0.8.",
            "+0.8.0",
            "0.08.0",
            "0.8.0 ",
            "0.8.0-rc",
            "0.8.0/path",
            "4294967296.0.0",
        ] {
            assert_eq!(version(bad), None);
        }
    }

    #[test]
    fn picks_highest_uploaded_package_for_this_machine_including_previews() {
        let data = br#"[
            {"tag_name":"v1.0.0","draft":true,"prerelease":false,"assets":[{"state":"uploaded","name":"RFlow-v1.0.0-windows-x64.zip"}]},
            {"tag_name":"v0.12.0","draft":false,"prerelease":false,"assets":[{"state":"starter","name":"RFlow-v0.12.0-windows-x64.zip"}]},
            {"tag_name":"v0.11.0","draft":false,"prerelease":false,"assets":[{"state":"uploaded","name":"RFlow-v0.11.0-linux-arm64.tar.gz"}]},
            {"tag_name":"v0.10.0","draft":false,"prerelease":true,"assets":[{"state":"uploaded","name":"RFlow-v0.10.0-windows-x64.zip"}]},
            {"tag_name":"v0.9.9","draft":false,"prerelease":false,"assets":[{"state":"uploaded","name":"RFlow-v0.9.9-windows-x64.zip"}]}
        ]"#;
        let update = select(data, WIN, [0, 9, 9]).unwrap().unwrap();
        assert!(update.preview);
        assert_eq!(update.tag(), "v0.10.0");
        assert_eq!(
            select(data, ARM, [0, 10, 0]).unwrap().unwrap().tag(),
            "v0.11.0"
        );
        assert_eq!(select(data, WIN, [0, 10, 0]), Ok(None));
        assert_eq!(select(data, WIN, [0, 11, 0]), Ok(None));
        assert!(select(data, "linux-x64.tar.gz", [0, 9, 0]).is_err());
    }

    #[test]
    fn invalid_or_empty_replies_never_report_up_to_date() {
        for data in ["", "[]", "{}", "[{}]", "null", "<html>"] {
            assert!(select(data.as_bytes(), WIN, [0, 8, 0]).is_err());
        }
        assert_eq!(select(&vec![0; LIMIT + 1], WIN, [0, 8, 0]), Err(INVALID));
        let mut state = State::default();
        assert!(!state.busy() && !state.poll() && !state.available());
        state.open_release();
        assert!(!state.available());
    }

    #[test]
    fn repeated_clicks_share_the_pending_check_and_failure_is_visible() {
        let mut state = State {
            task: Some(std::thread::spawn(|| Err(NETWORK))),
            ..State::default()
        };
        assert!(state.busy());
        state.check();
        while state.busy() {
            std::thread::yield_now();
            state.poll();
        }
        assert_eq!(state.message(), NETWORK);
        assert!(!state.busy() && !state.available());
    }

    #[test]
    #[ignore = "requires access to the public GitHub API"]
    fn live_github_metadata() {
        let mut state = State::default();
        state.check();
        while state.busy() {
            std::thread::sleep(std::time::Duration::from_millis(50));
            state.poll();
        }
        println!("{}", state.message());
        assert!(state.available() || state.message().ends_with("is up to date."));
    }
}
