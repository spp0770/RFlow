//! On-demand checks and user-initiated downloads. Nothing runs at startup.
#[cfg(windows)]
mod archive;
mod download;
#[cfg(target_os = "linux")]
mod linux;
use serde::Deserialize;
use std::path::PathBuf;
use std::thread::{Builder, JoinHandle};

#[cfg(windows)]
use crate::startup::Restart;
#[cfg(target_os = "linux")]
pub(crate) struct Restart(PathBuf);
#[cfg(target_os = "linux")]
impl Restart {
    fn launch(self) -> Result<()> {
        std::process::Command::new(self.0)
            .spawn()
            .map(|_| ())
            .map_err(|_| "Update installed. RFlow couldn’t restart. Please try again.")
    }
}

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const LIMIT: usize = 512 * 1024;
const NETWORK: &str = "Couldn’t reach GitHub. Try again later.";
const INVALID: &str = "Couldn’t read GitHub releases. Try again later.";
const MANUAL: &str = "Visit github.com/spp0770/RFlow/releases in your browser.";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default)]
pub struct State {
    task: Option<JoinHandle<Result<Option<Update>>>>,
    installer: Option<JoinHandle<Result<PathBuf>>>,
    installed: Option<(PathBuf, [u32; 3])>,
    restarting: Option<JoinHandle<Result<()>>>,
    auto_restart: bool,
    #[cfg(windows)]
    pub hidden: bool,
    pub reopening: bool,
    failed: bool,
    update: Option<Update>,
    message: String,
    #[cfg(target_os = "linux")]
    browser: Option<std::process::Child>,
}

impl State {
    pub fn check(&mut self) {
        if self.busy() || self.installed() {
            return;
        }
        self.update = None;
        self.failed = false;
        self.task = Builder::new().spawn(check_for_updates).ok();
        self.message = if self.busy() {
            "Checking GitHub for updates…"
        } else {
            self.failed = true;
            "Couldn’t start the check. Try again."
        }
        .into();
    }

    pub fn busy(&self) -> bool {
        self.task.is_some() || self.installing()
    }

    pub fn installing(&self) -> bool {
        self.installer.is_some() || self.restarting.is_some()
    }
    pub fn installed(&self) -> bool {
        self.installed.is_some()
    }
    pub fn failed(&self) -> bool {
        self.failed
    }
    pub fn can_install(&self) -> bool {
        !self.busy()
            && !self.installed()
            && self
                .update
                .is_some_and(|u| u.source != Source::GitHub(None))
    }
    pub fn startup_only(&self) -> bool {
        self.update
            .is_some_and(|u| !matches!(u.source, Source::GitHub(_)))
    }

    pub fn install(&mut self) {
        self.start_install(install);
    }

    fn start_install(&mut self, work: impl FnOnce(Update) -> Result<PathBuf> + Send + 'static) {
        let Some(update) = self.update.filter(|_| self.can_install()) else {
            return;
        };
        self.failed = false;
        self.auto_restart = !self.startup_only();
        self.installer = Builder::new()
            .name("RFlow update".into())
            .spawn(move || work(update))
            .ok();
        self.message = if self.installing() {
            format!("Updating to RFlow {}…", update.tag())
        } else {
            self.failed = true;
            "Couldn’t start the update. Try again.".into()
        };
    }

    pub fn restarting(&self) -> bool {
        self.restarting.is_some() || self.reopening
    }

    pub fn cancel_restart(&mut self) {
        self.auto_restart = false;
    }

    pub fn take_restart(&mut self) -> bool {
        self.installed() && std::mem::take(&mut self.auto_restart)
    }

    pub fn prepare_restart(&self, resume: bool) -> Result<Restart> {
        let (path, version) = self.installed.as_ref().ok_or(INVALID)?;
        #[cfg(windows)]
        {
            Restart::prepare(path, *version, resume, self.hidden)
        }
        #[cfg(target_os = "linux")]
        {
            let _ = (version, resume);
            Ok(Restart(path.clone()))
        }
    }

    pub fn restart_error(&mut self, message: &'static str) {
        self.failed = true;
        self.message = message.into();
    }

    pub fn reopen(&mut self, plan: Restart) {
        if self.restarting() {
            return;
        }
        self.failed = false;
        match Builder::new()
            .name("RFlow restart".into())
            .spawn(move || plan.launch())
        {
            Ok(worker) => self.restarting = Some(worker),
            Err(_) => self.restart_error("Update installed. Please reopen RFlow."),
        }
    }

    #[cfg(test)]
    pub fn fail_for_test(&mut self) {
        self.offer_for_test();
        self.failed = true;
        self.message = "The download failed verification. Nothing was installed.".into();
    }

    #[cfg(test)]
    pub fn installed_for_test(&mut self) {
        self.update = None;
        self.installed = Some((PathBuf::new(), [0, 11, 3]));
        self.message = "RFlow v0.11.3 is installed.".into();
    }

    #[cfg(test)]
    pub fn offer_for_test(&mut self) {
        self.update = Some(Update {
            version: [0, 11, 3],
            preview: true,
            source: Source::GitHub(Some([0; 32])),
        });
        self.message = "RFlow v0.11.3 preview is available.".into();
    }

    pub fn poll(&mut self) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(child) = self.browser.as_mut()
            && let Ok(Some(status)) = child.try_wait()
        {
            self.browser = None;
            if !status.success() && self.available() && !self.installing() {
                self.message = MANUAL.into();
                return true;
            }
        }
        if let Some(job) = self.restarting.take_if(|job| job.is_finished()) {
            match job
                .join()
                .unwrap_or(Err("Update installed. Please reopen RFlow."))
            {
                Ok(()) => self.reopening = true,
                Err(message) => self.restart_error(message),
            }
            return true;
        }
        if let Some(job) = self.installer.take_if(|job| job.is_finished()) {
            self.message = match job
                .join()
                .unwrap_or(Err("Update interrupted. Recheck the installed version."))
            {
                Ok(_) if self.startup_only() => {
                    self.failed = false;
                    self.update = None;
                    format!("Windows startup now uses RFlow v{CURRENT}.")
                }
                Ok(path) => {
                    self.failed = false;
                    let update = self.update.take().expect("installed a selected release");
                    self.installed = Some((path, update.version));
                    format!("RFlow {} is installed.", update.tag())
                }
                Err(e) => {
                    self.auto_restart = false;
                    self.failed = true;
                    e.into()
                }
            };
            return true;
        }
        let Some(task) = self.task.take_if(|t| t.is_finished()) else {
            return false;
        };
        self.message = match task.join().unwrap_or(Err(INVALID)) {
            Ok(Some(update)) => {
                self.update = Some(update);
                if self.startup_only() {
                    self.message = "Windows starts an older copy of RFlow.".into();
                    return true;
                }
                let kind = if update.preview { " preview" } else { "" };
                format!("RFlow {}{kind} is available.", update.tag())
            }
            Ok(None) => format!("RFlow v{CURRENT} is up to date."),
            Err(error) => {
                self.failed = true;
                error.into()
            }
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
enum Source {
    GitHub(Option<[u8; 32]>),
    #[cfg(windows)]
    Startup,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Update {
    version: [u32; 3],
    preview: bool,
    source: Source,
}

impl Update {
    fn tag(self) -> String {
        let [a, b, c] = self.version;
        format!("v{a}.{b}.{c}")
    }
}

pub(crate) fn version(text: &str) -> Option<[u32; 3]> {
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

fn platform() -> Result<&'static str> {
    Ok(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "windows-x64.zip",
        ("linux", "x86_64") => "linux-x64.tar.gz",
        ("linux", "aarch64") => "linux-arm64.tar.gz",
        _ => return Err("No update package for this platform."),
    })
}

fn check_for_updates() -> Result<Option<Update>> {
    let current = version(CURRENT).ok_or(INVALID)?;
    let result = fetch().and_then(|bytes| select(&bytes, platform()?, current));
    #[cfg(windows)]
    if !matches!(result, Ok(Some(_))) && crate::startup::startup_is_older(current) {
        return Ok(Some(Update {
            version: current,
            preview: false,
            source: Source::Startup,
        }));
    }
    result
}

fn digest(value: &str) -> Option<[u8; 32]> {
    download::decode_hex(value.strip_prefix("sha256:")?.as_bytes()).ok()
}

fn install(update: Update) -> Result<PathBuf> {
    let hash = match update.source {
        Source::GitHub(Some(hash)) => hash,
        Source::GitHub(None) => return Err("This release has no verified download."),
        #[cfg(windows)]
        Source::Startup => return crate::startup::sync_startup(update.version),
    };
    if update.version <= version(CURRENT).ok_or(INVALID)? {
        return Err("Only newer versions can be installed.");
    }
    #[cfg(windows)]
    let path = crate::startup::update_executable().ok_or("Update from a local RFlow folder.")?;
    #[cfg(target_os = "linux")]
    let path = std::env::current_exe().map_err(|_| "Can’t find this copy of RFlow.")?;
    let tag = update.tag();
    let file = format!("RFlow-{tag}-{}", platform()?);
    let bytes = download::package(&tag, &file, &hash)?;
    #[cfg(windows)]
    {
        let exe = archive::windows_exe(&bytes)?;
        crate::startup::install_update(&path, &exe, update.version)?;
    }
    #[cfg(target_os = "linux")]
    linux::install(&bytes, update.version)?;
    Ok(path)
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
        digest: Option<String>,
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
                .find(|a| a.state == "uploaded" && a.name == expected)
                .map(|a| Update {
                    source: Source::GitHub(a.digest.as_deref().and_then(digest)),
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
    fn only_a_matching_uploaded_asset_with_a_sha256_can_be_installed() {
        let valid = format!("sha256:{}", "ab".repeat(32));
        for (hash, allowed) in [
            (valid.as_str(), true),
            ("sha256:zz", false),
            ("md5:55", false),
            ("", false),
        ] {
            let body = serde_json::json!([{"tag_name":"v1.1.1","draft":false,"prerelease":false,
                "assets":[{"name":"RFlow-v1.1.1-linux-arm64.tar.gz","state":"uploaded","digest":valid},
                          {"name":"RFlow-v1.1.1-windows-x64.zip","state":"uploaded","digest":hash}]}]);
            let mut s = State {
                update: select(body.to_string().as_bytes(), WIN, [1, 1, 0]).unwrap(),
                ..Default::default()
            };
            assert!(s.available());
            assert_eq!(s.can_install(), allowed);
            if !allowed {
                s.install();
                assert!(!s.busy());
            }
        }
    }

    #[test]
    fn automatic_restart_is_requested_once_and_quit_wins() {
        for cancel in [false, true] {
            let mut state = State::default();
            state.offer_for_test();
            state.start_install(|_| Ok("installed".into()));
            if cancel {
                state.cancel_restart();
            }
            while state.busy() {
                state.poll();
                std::thread::yield_now();
            }
            assert!(state.installed());
            assert_eq!(state.take_restart(), !cancel);
            assert!(!state.take_restart());
            assert!(!state.reopening);
        }
    }

    #[test]
    fn dashboard_rechecks_edits_and_never_loops_on_a_failed_restart() {
        use crate::app::{App, Modal};
        for edit in [true, false] {
            let mut app = App::new();
            let original = app.profiles;
            app.modal = Modal::Updates;
            app.updates.offer_for_test();
            // An empty path cannot launch anything. Reach the real failure
            // path only if the editor is still safe to leave.
            app.updates.start_install(|_| Ok(PathBuf::new()));
            if edit {
                app.profiles.selected = (app.profiles.selected + 1) % rflow::CHANNELS.len();
            }
            while app.updates.busy() {
                app.refresh();
                std::thread::yield_now();
            }
            assert!(app.updates.installed());
            assert_eq!(app.updates.failed(), !edit);
            assert!(!app.updates.reopening);
            app.profiles = original;
            app.refresh();
            assert!(!app.updates.restarting());
            assert_eq!(app.updates.failed(), !edit);
        }
    }

    #[test]
    fn successful_handoff_closes_the_old_app_only_after_launch() {
        let mut state = State::default();
        state.installed_for_test();
        let (send, recv) = std::sync::mpsc::channel();
        state.restarting = Some(std::thread::spawn(move || recv.recv().unwrap()));
        assert!(state.installing() && state.restarting() && !state.reopening);
        assert!(!state.poll());
        send.send(Ok(())).unwrap();
        while state.busy() {
            state.poll();
            std::thread::yield_now();
        }
        assert!(state.reopening && !state.failed());
    }

    #[test]
    fn install_failure_is_retryable_and_success_prevents_double_install() {
        let mut state = State::default();
        state.offer_for_test();
        state.start_install(|_| Err("Download failed"));
        state.check();
        state.install();
        assert!(state.installing() && !state.can_install() && state.task.is_none());
        while state.busy() {
            state.poll();
            std::thread::yield_now();
        }
        assert!(state.can_install() && state.failed());
        assert!(!state.take_restart());
        assert_eq!(state.message(), "Download failed");
        state.start_install(|_| Ok(PathBuf::from("installed")));
        while state.busy() {
            state.poll();
            std::thread::yield_now();
        }
        assert!(state.installed() && !state.available() && !state.reopening);
        state.install();
        state.check();
        assert!(!state.busy());
    }

    #[test]
    #[cfg(windows)]
    fn startup_only_update_needs_no_download_or_restart() {
        let mut state = State {
            task: Some(std::thread::spawn(|| {
                Ok(Some(Update {
                    version: version(CURRENT).unwrap(),
                    preview: false,
                    source: Source::Startup,
                }))
            })),
            ..State::default()
        };
        while state.busy() {
            state.poll();
            std::thread::yield_now();
        }
        assert!(state.startup_only() && state.can_install());
        assert!(state.message().contains("older copy"));
        state.start_install(|_| Ok(PathBuf::from("installed")));
        while state.busy() {
            state.poll();
            std::thread::yield_now();
        }
        assert!(state.message().contains("Windows startup now uses"));
        assert!(!state.take_restart());
        assert!(!state.installed() && !state.available() && !state.reopening);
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
