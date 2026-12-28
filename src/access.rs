//! Optional sensor setup. No sensor setup argument installs software,
//! changes startup settings, selects a fan, or authorizes fan control.
mod installer;
use crate::{
    app::{Action, App, Machine, Modal},
    guide::Command,
    hub::{Nav, Tab},
    worker::Result,
};
use std::{
    io,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    thread::JoinHandle,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{
            Com::*,
            Registry::*,
            Threading::{WaitForInputIdle, WaitForSingleObject},
        },
        UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::w,
};

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub enum Probe {
    #[default]
    Missing,
    Installed,
    Ready,
}

// A product record alone is not evidence that the kernel device is usable.
// An inaccessible key or unexpected error is not permission to reinstall.
pub fn detect(version: &str) -> Probe {
    let e = match crate::pawn::Driver::open() {
        Ok(_) => return Probe::Ready,
        Err(e) => e,
    };
    if !version.is_empty() || e.kind() != io::ErrorKind::NotFound {
        return Probe::Installed;
    }
    unsafe {
        let mut key = null_mut();
        let code = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!("SYSTEM\\CurrentControlSet\\Services\\PawnIO"),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        );
        if code == ERROR_SUCCESS {
            RegCloseKey(key);
        }
        if code == ERROR_FILE_NOT_FOUND {
            Probe::Missing
        } else {
            Probe::Installed
        }
    }
}
fn missing() -> bool {
    crate::machine().probe == Probe::Missing
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    Guide,
    Live,
    Curves,
}
impl Origin {
    fn argument(self) -> *const u16 {
        match self {
            Self::Guide => w!("--sensor-guide"),
            Self::Live => w!("--sensor-access"),
            Self::Curves => w!("--sensor-curves"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Show,
    Elevate,
    Install,
    Recheck,
    Cancel,
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Reopened,
    Installed,
    Restart,
}

fn relaunch(origin: Origin) -> Result<Outcome> {
    let exe = std::env::current_exe().map_err(|_| "Cannot find this copy of RFlow.")?;
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let system = crate::startup::system_path(false)?;
    let dir: Vec<u16> = system.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("runas"),
            lpFile: path.as_ptr(),
            lpParameters: origin.argument(),
            lpDirectory: dir.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        let hr = CoInitializeEx(
            null_mut(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        if hr < 0 {
            return Err("Couldn’t open the Windows permission prompt.".into());
        }
        let ok = ShellExecuteExW(&mut info);
        let code = GetLastError();
        CoUninitialize();
        if ok == 0 || info.hProcess.is_null() {
            return Err(if code == ERROR_CANCELLED {
                "Permission canceled. You can continue with limited readings.".into()
            } else {
                format!("Windows could not reopen RFlow (error {code}).")
            });
        }
        let idle = WaitForInputIdle(info.hProcess, 20000);
        let running = WaitForSingleObject(info.hProcess, 0) == WAIT_TIMEOUT;
        CloseHandle(info.hProcess);
        if idle != 0 || !running {
            return Err("Couldn’t confirm the new window. This session is still open.".into());
        }
    }
    Ok(Outcome::Reopened)
}

const INSTALLING: u8 = 101;
const CANCELED: u8 = 102;
const CANCEL_NOTE: &str = "Download canceled. Nothing was installed.";
#[derive(Default)]
struct Progress(AtomicU8);
impl Progress {
    fn percent(&self, n: usize) {
        let _ = self
            .0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                (v < 100).then_some(n as u8)
            });
    }
    fn check(&self) -> Result<()> {
        if self.0.load(Ordering::Relaxed) == CANCELED {
            Err(CANCEL_NOTE.into())
        } else {
            Ok(())
        }
    }
    fn cancel(&self) {
        let _ = self
            .0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                (v <= 100).then_some(CANCELED)
            });
    }
    fn begin_install(&self) -> Result<()> {
        self.0
            .compare_exchange(100, INSTALLING, Ordering::Relaxed, Ordering::Relaxed)
            .map(|_| ())
            .map_err(|_| CANCEL_NOTE.into())
    }
}
struct Job {
    request: Request,
    progress: Arc<Progress>,
    thread: JoinHandle<Result<Outcome>>,
}
#[derive(Default)]
pub struct State {
    pub page: Option<Origin>,
    job: Option<Job>,
    pub note: String,
    pub restart: bool,
    pub reopened: bool,
}
impl State {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn cancel(&self) {
        if let Some(j) = &self.job {
            j.progress.cancel()
        }
    }
    pub fn cancelable(&self) -> bool {
        self.job.as_ref().is_some_and(|job| {
            job.request == Request::Install && job.progress.0.load(Ordering::Relaxed) <= 100
        })
    }
    pub fn status(&self) -> String {
        let Some(j) = &self.job else {
            return self.note.clone();
        };
        if j.request == Request::Elevate {
            return "Waiting for Windows permission…".into();
        }
        match j.progress.0.load(Ordering::Relaxed) {
            CANCELED => "Canceling download…".into(),
            INSTALLING => "Installing PawnIO. Please wait…".into(),
            100 => "Checking the download and Windows signature…".into(),
            n => format!("Downloading PawnIO from GitHub…   {n}%"),
        }
    }
    fn start(&mut self, request: Request, origin: Origin) {
        let progress = Arc::new(Progress::default());
        let next = progress.clone();
        let launch = std::thread::Builder::new()
            .name("RFlow sensor setup".into())
            .spawn(move || match request {
                Request::Elevate => relaunch(origin),
                Request::Install => installer::run(&next),
                _ => unreachable!(),
            });
        self.note.clear();
        match launch {
            Ok(thread) => {
                self.job = Some(Job {
                    request,
                    progress,
                    thread,
                })
            }
            Err(_) => self.note = "Couldn’t start setup. Try again.".into(),
        }
    }
}

pub fn suggested(m: &Machine, origin: Origin) -> Option<Request> {
    if !m.admin && (m.probe != Probe::Ready || origin == Origin::Curves) {
        Some(Request::Elevate)
    } else if m.probe == Probe::Missing {
        Some(Request::Install)
    } else {
        None
    }
}

pub fn show(a: &mut App, origin: Origin) {
    a.access.page = Some(origin);
    a.access.note.clear();
    a.modal = Modal::Guide;
    a.zones.clear();
    a.drag = Action::Nothing;
    a.selected = Action::Nothing;
    if origin == Origin::Curves {
        a.hub.nav(Nav::Tab(Tab::Curves))
    }
}

fn refresh(a: &mut App, rescan: bool) {
    a.machine = crate::machine();
    let limited = a.machine.limited();
    if rescan || a.hub.live.gpu_only != limited {
        a.hub.live.gpu_only = limited;
        a.hub.nav(Nav::Rescan);
    }
    if !limited {
        a.access.restart = false;
    }
}

// Called only on the dedicated page. Neither Enter nor Esc can request
// permissions or start an install. Those operations have separate buttons.
pub fn handle(a: &mut App, act: Action) {
    let Some(origin) = a.access.page else { return };
    if a.access.busy() {
        if matches!(
            act,
            Action::Access(Request::Cancel) | Action::Cancel | Action::Guide(Command::Skip)
        ) {
            a.access.cancel();
        }
        return;
    }
    if a.access.reopened {
        return;
    }
    match act {
        Action::Guide(Command::Next | Command::Skip) | Action::Cancel => {
            a.access.page = None;
            if origin == Origin::Guide {
                if act != Action::Guide(Command::Next) {
                    a.action(Action::Guide(Command::Skip))
                }
            } else if origin == Origin::Curves {
                a.modal = Modal::Setup
            } else {
                a.modal = Modal::None;
                a.hub.nav(Nav::Tab(Tab::Live))
            }
        }
        Action::Access(Request::Recheck) => {
            refresh(a, true);
            a.access.note.clear();
        }
        Action::Access(r @ (Request::Elevate | Request::Install))
            if !a.access.restart
                && suggested(&a.machine, origin) == Some(r)
                && !crate::link::legacy() =>
        {
            if r == Request::Elevate && a.dirty() {
                a.access.note = "Save or revert your edited curves before reopening RFlow.".into()
            } else {
                refresh(a, false);
                if suggested(&a.machine, origin) == Some(r) {
                    a.access.start(r, origin)
                }
            }
        }
        _ => return,
    }
    a.zones.clear();
}

pub fn poll(a: &mut App) {
    if !a
        .access
        .job
        .as_ref()
        .is_some_and(|j| j.thread.is_finished())
    {
        return;
    }
    let job = a.access.job.take().unwrap();
    let result = job
        .thread
        .join()
        .unwrap_or_else(|_| Err("Setup stopped unexpectedly. Check access again.".into()));
    if job.request == Request::Install {
        refresh(a, true)
    }
    match result {
        Ok(Outcome::Reopened) => a.access.reopened = true,
        Ok(Outcome::Restart) => {
            a.access.restart = true;
            a.access.note = "PawnIO needs a Windows restart. Restart when convenient.".into();
        }
        Ok(Outcome::Installed) => {
            a.access.note = if a.machine.probe == Probe::Ready {
                "PawnIO installed. RFlow rescanned your hardware.".into()
            } else {
                a.access.restart = true;
                "Setup finished but the driver isn’t ready. Restart Windows and check again.".into()
            };
        }
        Err(e) => a.access.note = e,
    }
    a.zones.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn install_is_offered_only_when_elevated_and_missing() {
        for probe in [Probe::Installed, Probe::Ready, Probe::Missing] {
            for admin in [false, true] {
                let m = Machine {
                    admin,
                    probe,
                    ..Machine::default()
                };
                for origin in [Origin::Guide, Origin::Live, Origin::Curves] {
                    let action = suggested(&m, origin);
                    assert_eq!(
                        action == Some(Request::Install),
                        admin && probe == Probe::Missing
                    );
                    if !admin && probe != Probe::Ready {
                        assert_eq!(action, Some(Request::Elevate))
                    }
                    if admin && probe != Probe::Missing {
                        assert_eq!(action, None)
                    }
                }
            }
        }
    }

    #[test]
    fn cancellation_cannot_cross_the_installer_launch_boundary() {
        let p = Progress::default();
        p.percent(45);
        p.cancel();
        p.percent(100);
        assert!(p.begin_install().is_err() && p.check().is_err());
        let p = Progress::default();
        assert!(p.begin_install().is_err());
        p.percent(100);
        p.begin_install().unwrap();
        p.cancel();
        assert_eq!(p.0.load(Ordering::Relaxed), INSTALLING);
        assert!(p.begin_install().is_err());
    }

    #[test]
    fn shortcut_and_guide_are_safe_to_leave_without_granting_access() {
        let mut a = App::new();
        let original = a.profiles;
        a.hub.live.pending = true;
        a.action(Action::Access(Request::Show));
        assert!(a.access.page.is_none());
        a.hub.live.pending = false;
        for origin in [Origin::Live, Origin::Curves, Origin::Guide] {
            show(&mut a, origin);
            for cmd in [
                Action::Arm,
                Action::Scan,
                Action::Startup,
                Action::Record,
                Action::Guide(Command::Pick(2)),
            ] {
                a.action(cmd);
                assert!(a.access.page == Some(origin) && !a.access.busy());
                assert!(
                    a.link.is_none()
                        && a.scan.is_none()
                        && a.startup.job.is_none()
                        && !a.hub.live.busy()
                );
            }
            a.action(Action::Guide(Command::Next));
            assert!(a.access.page.is_none() && !a.access.busy());
            assert!(
                a.modal
                    == match origin {
                        Origin::Live => Modal::None,
                        Origin::Curves => Modal::Setup,
                        Origin::Guide => Modal::Guide,
                    }
            );
        }
        assert_eq!(a.profiles, original);
        a.action(Action::Guide(Command::Back));
        assert_eq!(a.access.page, Some(Origin::Guide));
        a.action(Action::Cancel);
        assert!(a.modal == Modal::None);
    }

    #[test]
    fn declined_elevation_and_dirty_profiles_keep_the_current_window() {
        let mut a = App::new();
        show(&mut a, Origin::Live);
        a.access.job = Some(Job {
            request: Request::Elevate,
            progress: Arc::default(),
            thread: std::thread::spawn(|| Err("Canceled".into())),
        });
        a.action(Action::Guide(Command::Next));
        assert!(a.modal == Modal::Guide);
        while a.access.busy() {
            poll(&mut a);
            std::thread::yield_now()
        }
        assert!(!a.access.reopened && a.access.note == "Canceled");
        a.profiles.selected = (a.profiles.selected + 1) % 4;
        a.action(Action::Access(Request::Elevate));
        assert!(!a.access.busy() && a.dirty());
        a.action(Action::Cancel);
        assert!(a.modal == Modal::None && a.dirty());
    }
}
