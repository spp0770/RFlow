//! Windows logon is opt-in. The elevated task runs a protected copy, never
//! an executable or a script in Downloads, AppData or another writable path.
mod curves;
mod desktop;
pub use curves::save_curves;
mod recovery;
pub use recovery::{can_recover, retry, suspend, wake};
mod relaunch;
mod replace;
mod selection;
mod signature;
use selection::{Plan, Selection};
pub(crate) use selection::{for_worker, pump_ok, saved_headers};
mod sync;
mod update;
pub use relaunch::Restart;
pub use sync::{sync_at_logon, update_executable, verified_release};
pub use update::{install_update, startup_is_older, sync_startup, update_startup};

use crate::{
    app::{App, Machine},
    link,
    worker::Result,
};
use rflow::Curve;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    os::windows::{ffi::OsStrExt, fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Security::{Authorization::ConvertSidToStringSidW, *},
        System::{
            Registry::*,
            SystemInformation::GetSystemDirectoryW,
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
        UI::Shell::{CSIDL_PROGRAM_FILES, SHGetFolderPathW},
    },
    core::w,
};

pub const FAN: &str = "IT8696E / CPU_FAN";
const OPT: &str = "IT8696E / CPU_OPT";
const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: *const u16 = w!("RFlow Dashboard");

pub fn supported(m: &Machine) -> bool {
    m.ready()
        && !link::legacy()
        && m.cpu.contains("7800X3D")
        && matches!(
            m.board.as_str(),
            "X870 AORUS ELITE WIFI7 ICE" | "X870 AORUS ELITE WIFI7"
        )
        && crate::windows::board_vendor() == "Gigabyte Technology Co., Ltd."
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn sid() -> Result<String> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err("Cannot identify Windows user".into());
        }
        let mut data = [0usize; 128];
        let mut len = 0;
        let ok = GetTokenInformation(
            token,
            TokenUser,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
            &mut len,
        );
        CloseHandle(token);
        if ok == 0 {
            return Err("Cannot query Windows user".into());
        }
        let mut s = null_mut();
        if ConvertSidToStringSidW((*(data.as_ptr().cast::<TOKEN_USER>())).User.Sid, &mut s) == 0 {
            return Err("Cannot read Windows SID".into());
        }
        let mut n = 0;
        while *s.add(n) != 0 {
            n += 1;
        }
        let result = String::from_utf16(std::slice::from_raw_parts(s, n)).map_err(err);
        LocalFree(s.cast());
        result
    }
}
pub(crate) fn system_path(programs: bool) -> Result<PathBuf> {
    let mut buf = [0u16; 260];
    let ok = unsafe {
        if programs {
            SHGetFolderPathW(
                null_mut(),
                CSIDL_PROGRAM_FILES as i32,
                null_mut(),
                0,
                buf.as_mut_ptr(),
            ) == 0
        } else {
            (1..260).contains(&GetSystemDirectoryW(buf.as_mut_ptr(), 260))
        }
    };
    if !ok {
        return Err("Windows directory unavailable".into());
    }
    let n = buf
        .iter()
        .position(|&x| x == 0)
        .ok_or("Windows path too long")?;
    let path = PathBuf::from(String::from_utf16(&buf[..n]).map_err(err)?);
    if !path.is_absolute() {
        return Err("Expected absolute Windows path".into());
    }
    Ok(path)
}
fn root() -> Result<PathBuf> {
    Ok(system_path(true)?.join("RFlow").join(sid()?))
}
fn task_name() -> Result<String> {
    Ok(format!("RFlow CPU_FAN {}", sid()?))
}
fn task(args: &[&str]) -> Result<String> {
    let system = system_path(false)?;
    let result = Command::new(system.join("schtasks.exe"))
        .current_dir(system)
        .args(args)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .output()
        .map_err(err)?;
    if !result.status.success() {
        return Err(format!(
            "Task Scheduler. {}",
            String::from_utf8_lossy(&result.stderr).trim()
        ));
    }
    let bytes = result.stdout;
    if bytes.contains(&0) {
        Ok(String::from_utf16_lossy(
            &bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_le_bytes(*p))
                .collect::<Vec<_>>(),
        ))
    } else {
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn definition(account: &str, folder: &Path) -> String {
    let dir = xml_escape(&folder.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>RFlow · approved fan curves at sign-in. Disable on the Fan curve tab.</Description></RegistrationInfo>
<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{account}</UserId><Delay>PT15S</Delay></LogonTrigger></Triggers>
<Principals><Principal id="User"><UserId>{account}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><AllowHardTerminate>false</AllowHardTerminate><ExecutionTimeLimit>PT0S</ExecutionTimeLimit></Settings>
<Actions Context="User">
<Exec><Command>{dir}\RFlowSync.exe</Command><Arguments>--sync-startup</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec>
<Exec><Command>{dir}\RFlow.exe</Command><Arguments>--resume-cpu</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>
</Task>"#
    )
}
fn our_task(dir: &Path) -> Result<bool> {
    let xml = task(&["/Query", "/TN", &task_name()?, "/XML"])?;
    Ok(xml.contains("<Arguments>--resume-cpu</Arguments>")
        && xml.contains(&format!(
            "<Command>{}</Command>",
            xml_escape(&dir.join("RFlow.exe").to_string_lossy())
        )))
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Binding {
    board: String,
    cpu: String,
    slot: usize,
    curve: Curve,
}
impl Binding {
    fn capture(a: &App) -> Result<Self> {
        if !supported(&a.machine) || a.dirty() || !a.curve().valid() || a.curve().points[0][1] < 42
        {
            return Err(
                "Use a saved CPU_FAN curve with at least 42% on the verified system.".into(),
            );
        }
        Ok(Self {
            board: a.machine.board.clone(),
            cpu: a.machine.cpu.clone(),
            slot: a.profiles.selected,
            curve: a.curve(),
        })
    }
    fn check(&self, a: &App) -> Result<()> {
        if *self != Self::capture(a)? {
            return Err("Hardware or saved profile changed. Startup control skipped.".into());
        }
        Ok(())
    }
}
fn atomic_file(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let tmp = dir.join(format!("{name}.{}.tmp", std::process::id()));
    let mut f = fs::File::create_new(&tmp).map_err(err)?;
    let result = (|| -> io::Result<()> {
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, dir.join(name))
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result.map_err(err)
}
fn release_package() -> Result<(PathBuf, Vec<u8>)> {
    let path = sync::update_executable().ok_or("Cannot find this RFlow release.")?;
    let bytes = sync::read_package(&path).ok_or("Cannot read this RFlow release.")?;
    let version = sync::signed_version(&bytes)
        .ok_or("Use a signed RFlow release for automatic fan control.")?;
    if Some(version) != sync::installed(&path)
        || Some(version.map(u32::from)) != crate::updates::version(env!("CARGO_PKG_VERSION"))
    {
        return Err("RFlow changed on disk. Reopen it before enabling startup.".into());
    }
    Ok((path, bytes))
}
fn install(plan: &impl Serialize) -> Result<()> {
    let dir = root()?;
    for path in [dir.parent().unwrap(), dir.as_path()] {
        match fs::create_dir(path) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(err(e)),
            _ => {}
        }
        let meta = fs::symlink_metadata(path).map_err(err)?;
        if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
            return Err("Unsafe install directory".into());
        }
    }
    let name = task_name()?;
    if task(&["/Query", "/TN", &name, "/XML"]).is_ok() {
        return Err("Existing sign-in task. Disable it in Fan curve first.".into());
    }
    let (exe, bytes) = release_package()?;
    if exe != dir.join("RFlow.exe") {
        atomic_file(&dir, "RFlow.exe", &bytes)?;
    }
    // A separate short-lived task action can update an unlocked controller.
    atomic_file(&dir, "RFlowSync.exe", &bytes)?;
    atomic_file(&dir, "resume.json", &serde_json::to_vec(plan).map_err(err)?)?;
    if let Err(e) = register(&dir, &name, false) {
        let _ = fs::remove_file(dir.join("resume.json"));
        return Err(e);
    }
    Ok(())
}
fn register(dir: &Path, name: &str, replace: bool) -> Result<()> {
    let xml = definition(&sid()?, dir);
    let bytes: Vec<_> = std::iter::once(0xfeff)
        .chain(xml.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    atomic_file(dir, "logon.xml", &bytes)?;
    let file = dir.join("logon.xml");
    let mut args = vec![
        "/Create",
        "/TN",
        name,
        "/XML",
        file.to_str().ok_or("Invalid path")?,
    ];
    if replace {
        args.push("/F");
    }
    let result = task(&args);
    let _ = fs::remove_file(file);
    result?;
    if !our_task(dir)? || !sync_registered(dir)? {
        return Err("Cannot verify RFlow task".into());
    }
    Ok(())
}
fn sync_registered(dir: &Path) -> Result<bool> {
    let xml = task(&["/Query", "/TN", &task_name()?, "/XML"])?;
    Ok(xml.contains("<Arguments>--sync-startup</Arguments>")
        && xml.contains(&format!(
            "<Command>{}</Command>",
            xml_escape(&dir.join("RFlowSync.exe").to_string_lossy())
        )))
}
fn uninstall() -> Result<()> {
    let dir = root()?;
    if !our_task(&dir)? {
        return Err("Unexpected task command. Check Task Scheduler.".into());
    }
    task(&["/Delete", "/TN", &task_name()?, "/F"])?;
    fs::remove_file(dir.join("resume.json")).map_err(err)
}
fn tray_enabled() -> bool {
    let mut size = 0;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            VALUE,
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut size,
        ) == 0
    }
}
fn set_tray(on: bool) -> Result<()> {
    let code = if on {
        let exe = std::env::current_exe().map_err(err)?;
        let value: Vec<u16> = std::iter::once(34)
            .chain(exe.as_os_str().encode_wide())
            .chain("\" --tray\0".encode_utf16())
            .collect();
        if value.len() > 260 {
            return Err("Move RFlow to a shorter path first.".into());
        }
        let mut current = [0u16; 260];
        let mut size = size_of_val(&current) as u32;
        if unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                RUN,
                VALUE,
                RRF_RT_REG_SZ,
                null_mut(),
                current.as_mut_ptr().cast(),
                &mut size,
            )
        } == 0
            && size as usize == value.len() * 2
            && current[..value.len()] == value
        {
            return Ok(());
        }
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                VALUE,
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, VALUE) }
    };
    if code == 0 {
        Ok(())
    } else {
        Err(err(io::Error::from_raw_os_error(code as i32)))
    }
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    #[default]
    Off,
    Monitor,
    Cpu,
}
#[derive(Default)]
pub struct State {
    pub mode: Mode,
    pub guard: Option<Guard>,
    protected_copy: bool,
    approved: Option<Plan>,
    pending: Option<Box<(Plan, curves::Local)>>,
    #[cfg(test)]
    test_dir: Option<PathBuf>,
    recovery: recovery::Recovery,
    pub job: Option<std::thread::JoinHandle<Result<Mode>>>,
}
#[derive(Clone)]
pub struct Guard {
    dir: PathBuf,
    binding: Plan,
    started: Instant,
    low: u32,
    armed: Option<Instant>,
    response: bool,
    settled: bool,
    // Only automatic recovery needs an additional cool, stable interval.
    recovery_reads: Option<u8>,
}
fn report(dir: &Path, text: &str) {
    let _ = atomic_file(
        dir,
        "session.txt",
        format!("pid={} {text}\n", std::process::id()).as_bytes(),
    );
}
impl Guard {
    fn ready_to_take_over(&mut self, link: &link::Link) -> bool {
        let Some(count) = &mut self.recovery_reads else {
            return true;
        };
        let normal = link.targets.iter().all(|t| {
            t.sample.gpu_status == crate::worker::GpuStatus::Ready
                && t.sample.raw < 75.
                && ((150..=10000).contains(&t.sample.rpm)
                    || t.fan.gpu && t.waiting && t.sample.rpm == 0)
        });
        *count = if normal { count.saturating_add(1) } else { 0 };
        usize::from(*count) >= crate::worker::READS
    }

    fn recheck_binding(&self) -> Result<()> {
        if self.recovery_reads.is_some() && Plan::read(&self.dir).as_ref() != Ok(&self.binding) {
            return Err("Saved fans changed during recovery. Control stays off.".into());
        }
        Ok(())
    }

    // A configured task alone does not mean this window owns the fans.
    // Only the verified sign-in controller may request a guarded restart.
    pub fn can_resume(&self, a: &App) -> bool {
        a.startup.mode == Mode::Cpu
            && a.machine.admin
            && self.response
            && self.armed.is_some()
            && self.binding.matches(a)
            && a.link.as_ref().is_some_and(|l| {
                l.armed
                    && match &self.binding {
                        Plan::Cpu(_) => a.applied >= 42,
                        Plan::Fans(_) => {
                            l.automatic
                                && l.targets.iter().all(|t| {
                                    t.waiting
                                        || t.sample.applied >= t.minimum()
                                            && t.sample.cal.stage
                                                == crate::worker::calibration::Stage::Idle
                                })
                        }
                    }
            })
    }

    pub fn check_restart(&self, a: &App) -> bool {
        self.can_resume(a)
            && a.startup.protected_copy
            && std::env::current_exe().ok().as_ref() == Some(&self.dir.join("RFlow.exe"))
            && self.binding.check(a).is_ok()
            && Plan::read(&self.dir).as_ref() == Ok(&self.binding)
    }

    pub fn verified(&self) -> bool {
        self.settled && self.response && self.armed.is_some()
    }
    pub fn note(&self, text: &str) {
        report(&self.dir, text)
    }
    pub fn update_set(
        &mut self,
        link: &mut link::Link,
        groups: &mut crate::groups::Groups,
    ) -> Result<()> {
        let Plan::Fans(plan) = &self.binding else {
            return Err("Unexpected fan plan.".into());
        };
        if !link.automatic || !plan.matches(link) || !plan.curves_match(groups) {
            return Err("Approved fans or curves changed.".into());
        }
        let cpu = plan.paired_cpu().map(|i| link.targets[i].sample);
        if let Some(time) = self.armed {
            if !link.armed
                || link.targets.iter().any(|t| {
                    !t.waiting && !t.sample.driver_auto && !t.verified_duty(t.fan.minimum())
                })
            {
                return Err("Lost fan control. Restoring automatic mode.".into());
            }
            if let Some(s) = cpu {
                if !link.targets[plan.paired_cpu().unwrap()].verified_duty(42)
                    || !(400..=2310).contains(&s.rpm)
                {
                    return Err("CPU_FAN speed or duty check failed.".into());
                }
                if s.rpm >= 1550 && s.applied >= 82 {
                    self.response = true;
                }
                if time.elapsed() > Duration::from_secs(8) && !self.response {
                    return Err("CPU_FAN did not respond. Restoring automatic mode.".into());
                }
            } else {
                self.response = true
            }
            if self.response && !self.settled {
                self.note(&format!(
                    "Startup controls verified for {} fans. Idle graphics fans wait for firmware.",
                    link.targets.len()
                ));
                self.settled = true;
            }
        } else {
            if self.started.elapsed() > Duration::from_secs(120) {
                return Err("Fans not ready for automatic control.".into());
            }
            if let Some(s) = cpu {
                if !(450..=2300).contains(&s.rpm) {
                    return Err("CPU_FAN speed changed. Startup skipped.".into());
                }
                self.low += u32::from(s.rpm < 1300);
                if link.reads < 32 || self.low < 8 || s.raw >= 75. || s.rpm > 1450 {
                    return Ok(());
                }
            }
            if self.ready_to_take_over(link) && link.reads >= 6 && link.can_arm() {
                self.recheck_binding()?;
                self.note("Fan checks passed. Verifying control.");
                self.armed = Some(Instant::now());
                groups.takeover();
                link.armed = true;
            }
        }
        Ok(())
    }
    pub fn update(
        &mut self,
        link: &mut link::Link,
        s: &link::Sample,
        curve: Curve,
        ctl: &mut rflow::Controller,
    ) -> Result<()> {
        let Plan::Cpu(binding) = &self.binding else {
            return Err("Wrong startup mode".into());
        };
        if link.targets.len() != 1
            || link.targets[0].fan.name != FAN
            || link.sources.hotter(link.targets[0].group)
            || curve != binding.curve
            || !(400..=2310).contains(&s.rpm)
        {
            return Err("CPU_FAN speed, target or profile changed".into());
        }
        if let Some(time) = self.armed {
            if !link.armed || s.applied < 42 {
                return Err("Lost CPU_FAN control".into());
            }
            if !self.response && s.rpm >= 1550 && s.applied >= 82 {
                self.response = true;
                self.note(&format!(
                    "CPU_FAN response verified at {} RPM, {}%. CPU_OPT read only.",
                    s.rpm, s.applied
                ));
            }
            if time.elapsed() > Duration::from_secs(8) && !self.response {
                return Err("CPU_FAN failed to respond. Returning to firmware.".into());
            }
            if !self.settled && time.elapsed() >= Duration::from_secs(40) {
                self.settled = true;
                self.note(&format!(
                    "CPU_FAN active, {} RPM, {}%, {:.1} C. Response verified. CPU_OPT read only.",
                    s.rpm, s.applied, s.raw
                ));
            }
        } else {
            if self.started.elapsed() > Duration::from_secs(120) {
                return Err("No healthy idle interval. Startup control skipped.".into());
            }
            if !link.targets[0].fan.writable() || !(450..=2300).contains(&s.rpm) {
                return Err("CPU_FAN signature changed".into());
            }
            self.low += u32::from(s.rpm < 1300);
            if self.ready_to_take_over(link)
                && link.reads >= 32
                && self.low >= 8
                && s.raw < 75.
                && s.rpm <= 1450
                && link.can_arm()
            {
                self.recheck_binding()?;
                self.note(&format!(
                    "Matched CPU_FAN at {} RPM and protected CPU_OPT. Checking response.",
                    s.rpm
                ));
                self.armed = Some(Instant::now());
                *ctl = rflow::Controller::takeover();
                link.armed = true;
            }
        }
        Ok(())
    }
}
fn pair(fans: &[link::Fan]) -> Result<usize> {
    let find = |name: &str| {
        let mut matches = fans.iter().enumerate().filter(|(_, f)| f.name == name);
        let hit = matches.next().ok_or("Missing fan header")?;
        if matches.next().is_some() {
            return Err("Ambiguous fan header");
        }
        Ok(hit)
    };
    let (index, fan) = find(FAN)?;
    let (_, opt) = find(OPT)?;
    if !fan.writable()
        || opt.writable()
        || !(2350..=3400).contains(&opt.rpm)
        || !(450..=2300).contains(&fan.rpm)
    {
        return Err("The CPU_FAN and CPU_OPT signature or firmware mode changed.".into());
    }
    Ok(index)
}
fn scan() -> Result<link::Scan> {
    let mut scan = link::Scan::cpu_only()?;
    while !scan.ready {
        scan.poll()?;
        std::thread::sleep(Duration::from_millis(15));
    }
    pair(&scan.fans)?;
    Ok(scan)
}
// Explicit setup command for a previously tested, saved CPU-only profile.
// Registration and the first launch use the same path as future sign-ins.
pub fn install_and_run() -> Result<()> {
    let mut a = App::new();
    a.machine = crate::machine();
    let plan = Binding::capture(&a)?;
    if tray_enabled() {
        return Err("Disable monitor-only sign-in first".into());
    }
    drop(scan()?);
    let dir = root()?;
    if dir.join("resume.json").is_file() && our_task(&dir).unwrap_or(false) {
        let previous: Binding =
            serde_json::from_slice(&fs::read(dir.join("resume.json")).map_err(err)?)
                .map_err(err)?;
        if previous != plan {
            return Err("Existing sign-in profile differs. Disable it in Fan curve first.".into());
        }
        let (exe, bytes) = release_package()?;
        if exe != dir.join("RFlow.exe") {
            atomic_file(&dir, "RFlow.exe", &bytes)?;
        }
        atomic_file(&dir, "RFlowSync.exe", &bytes)?;
        if !sync_registered(&dir)? {
            register(&dir, &task_name()?, true)?;
        }
        task(&["/Run", "/TN", &task_name()?])?;
        return Ok(());
    }
    if let Err(e) = install(&plan) {
        if let Ok(dir) = root()
            && dir.join("RFlow.exe").is_file()
            && !dir.join("session.txt").exists()
        {
            report(&dir, &format!("Setup failed. {e}"));
        }
        return Err(e);
    }
    if let Err(e) = task(&["/Run", "/TN", &task_name()?]) {
        uninstall()?;
        return Err(e);
    }
    Ok(())
}
#[cfg(test)]
mod tests;
fn refresh_headers(a: &mut App) {
    a.hub.live.risks.saved = match &a.startup.approved {
        Some(Plan::Fans(plan))
            if a.machine.admin && plan.check(&a.machine).is_ok() && sync::verified_release() =>
        {
            plan.saved_headers()
        }
        _ => Default::default(),
    };
}
pub fn initialize(a: &mut App, resume: bool) -> Result<()> {
    if tray_enabled() {
        a.startup.mode = Mode::Monitor
    }
    let dir = root()?;
    a.startup.protected_copy = a.machine.admin
        && !link::legacy()
        && std::env::current_exe().ok().as_ref() == Some(&dir.join("RFlow.exe"));
    if dir.join("resume.json").is_file() && (!a.machine.admin || our_task(&dir).unwrap_or(false)) {
        a.startup.mode = Mode::Cpu;
        a.startup.approved = Plan::read(&dir).ok();
        refresh_headers(a);
        if let Some(Plan::Cpu(old)) = &a.startup.approved
            && (old.slot != a.profiles.selected || old.curve != a.curve())
        {
            a.message="Your saved profile differs from startup. Load the earlier curve or enable your preferred fans.".into()
        }
    }
    if !resume {
        return Ok(());
    }
    start_approved(a, dir)
}

// A deliberate restart from the protected dashboard gets exactly the
// sign-in checks. Cached names, UI selections and old RPMs grant no access.
pub fn resume_saved(a: &mut App) -> Result<()> {
    let dir = verify_saved(a)?;
    start_approved(a, dir)
}
fn verify_saved(a: &App) -> Result<PathBuf> {
    if !a.startup.can_start(a) {
        return Err("Saved fan controls are unavailable.".into());
    }
    let dir = root()?;
    if !our_task(&dir)?
        || !sync::verified_release()
        || Plan::read(&dir).ok().as_ref() != a.startup.approved.as_ref()
    {
        return Err("Startup settings changed. Reopen RFlow to check your fans.".into());
    }
    Ok(dir)
}
fn approved_plan(a: &App, dir: &Path) -> Result<Plan> {
    if a.startup.mode != Mode::Cpu
        || !a.startup.protected_copy
        || std::env::current_exe().map_err(err)? != dir.join("RFlow.exe")
    {
        return Err("RFlow sign-in task or installation changed.".into());
    }
    let binding = Plan::read(dir)?;
    if Some(&binding) != a.startup.approved.as_ref() {
        return Err("Saved fan selection changed.".into());
    }
    binding.check(a)?;
    Ok(binding)
}
fn approved_scan(binding: &Plan) -> Result<link::Scan> {
    match binding {
        Plan::Cpu(_) => link::Scan::cpu_only(),
        Plan::Fans(_) => link::Scan::approved(),
    }
}
fn open_checked(
    a: &mut App,
    dir: PathBuf,
    binding: Plan,
    mut scan: link::Scan,
    recovering: bool,
) -> Result<()> {
    for fan in &mut scan.fans {
        a.hub.live.risks.protect(fan);
    }
    match &binding {
        Plan::Cpu(_) => {
            let i = pair(&scan.fans)?;
            a.link = Some(scan.open(i)?);
        }
        Plan::Fans(p) => p.open(a, scan)?,
    }
    a.message.clear();
    a.restart();
    a.startup.guard = Some(Guard {
        dir: dir.clone(),
        binding,
        started: Instant::now(),
        low: 0,
        armed: None,
        response: false,
        settled: false,
        recovery_reads: recovering.then_some(0),
    });
    if !recovering {
        a.hub.tab = crate::hub::Tab::Curves;
    }
    report(
        &dir,
        "Checking saved fans before takeover. Pump headers stay read-only.",
    );
    Ok(())
}
fn start_approved(a: &mut App, dir: PathBuf) -> Result<()> {
    let mut start = || -> Result<()> {
        let binding = approved_plan(a, &dir)?;
        sync::refresh_helper(&dir);
        let mut scan = approved_scan(&binding)?;
        while !scan.ready {
            scan.poll()?;
            std::thread::sleep(Duration::from_millis(15));
        }
        open_checked(a, dir.clone(), binding, scan, false)
    };
    let result = start();
    if let Err(e) = &result {
        report(&dir, &format!("Skipped automatic control. {e}"))
    }
    result
}
impl State {
    pub fn control_verified(&mut self) {
        self.recovery.verified();
    }
    pub fn retry_pending(&self) -> bool {
        self.recovery.pending()
    }
    pub fn cancel_retry(&mut self) {
        self.recovery = Default::default();
    }
    pub fn can_start(&self, a: &App) -> bool {
        self.protected_copy
            && a.machine.admin
            && self.mode == Mode::Cpu
            && self.approved.is_some()
            && a.guide_available()
            && !a.dirty()
            && !a.updates.restarting()
    }
    pub fn previous_curve(&self, a: &App) -> Option<(usize, Curve)> {
        let Plan::Cpu(old) = self.approved.as_ref()? else {
            return None;
        };
        (a.link.is_none()
            && !a.dirty()
            && self.job.is_none()
            && old.cpu == a.machine.cpu
            && old.board == a.machine.board
            && old.slot < a.profiles.curves.len()
            && old.curve.valid()
            && (old.slot != a.profiles.selected || old.curve != a.curve()))
        .then_some((old.slot, old.curve))
    }
    pub fn linked(&self, a: &App) -> bool {
        self.mode == Mode::Cpu && self.approved.as_ref().is_some_and(|p| p.linked(a))
    }
    pub fn needs_sync(&self, a: &App) -> bool {
        self.linked(a)
            && (self.approved.as_ref().is_some_and(|p| !p.curves_match(a))
                || a.link
                    .as_ref()
                    .is_some_and(|l| l.grouped() && !a.groups.saved_matches(l)))
    }
    pub fn checkbox(&self, a: &App) -> (bool, bool, String) {
        let busy = self.job.is_some() || a.updates.installing();
        let waiting = self.retry_pending() || self.guard.is_some() && !a.active();
        let active = a.active();
        let checked = if active {
            self.linked(a)
        } else {
            a.link.is_none() && self.mode != Mode::Off
        };
        let verifying = active
            && !checked
            && a.link
                .as_ref()
                .is_some_and(|l| l.targets.iter().any(|t| t.sample.applied == 0));
        let title = if busy {
            "Updating Windows startup…".into()
        } else if active && a.link.as_ref().is_some_and(|l| l.handed_off()) {
            "Windows startup unchanged  ·  NVIDIA automatic".into()
        } else if waiting || verifying {
            "Checking fan speeds…".into()
        } else if active && !checked && self.mode == Mode::Cpu {
            "Replace Windows startup curve settings".into()
        } else if active {
            "Apply these curve settings at Windows sign-in".into()
        } else if a.link.is_some() {
            "You can set up Windows startup after enabling control.".into()
        } else if self.mode == Mode::Cpu {
            match &self.approved {
                Some(Plan::Cpu(_)) if self.previous_curve(a).is_some() => {
                    "CPU_FAN startup paused  ·  Profile changed".into()
                }
                Some(Plan::Cpu(_)) => "Windows startup  ·  CPU_FAN".into(),
                Some(plan) => format!(
                    "Windows startup  ·  {} saved fan{}",
                    plan.count(),
                    if plan.count() > 1 { "s" } else { "" }
                ),
                None => "Windows startup  ·  Check settings".into(),
            }
        } else {
            "Start minimized with Windows  ·  Monitor only".into()
        };
        (
            checked,
            !busy && !waiting && !verifying && (active || a.link.is_none()),
            title,
        )
    }
}

// Replace only the protected snapshot for an existing, verified task. Keep
// its program, sync action and task identity stable across upgrades.
fn save_startup(mode: Mode, previous: Option<&Plan>, plan: &Plan) -> Result<()> {
    if mode == Mode::Cpu {
        let dir = root()?;
        let exe = dir.join("RFlow.exe");
        if !sync::plain(&dir) || !our_task(&dir)? || Plan::read(&dir).ok().as_ref() != previous {
            return Err("Startup changed. Reopen RFlow and review the saved fans.".into());
        }
        let (_, bytes) = release_package()?;
        let version = sync::signed_version(&bytes)
            .ok_or("Invalid RFlow release.")?
            .map(u32::from);
        if sync::read_package(&exe).as_ref() != Some(&bytes) {
            update::install_update(&exe, &bytes, version).map_err(err)?;
        }
        if sync::read_package(&exe).as_ref() != Some(&bytes) {
            return Err("Update your startup copy first.".into());
        }
        curves::replace_plan(&dir, previous, plan)?;
    } else {
        install(plan)?;
        if mode == Mode::Monitor
            && let Err(e) = set_tray(false)
        {
            uninstall()?;
            return Err(e);
        }
    }
    Ok(())
}
pub fn toggle(a: &mut App) -> Result<()> {
    if !a.startup.checkbox(a).1 {
        return Ok(());
    }
    let mode = a.startup.mode;
    if (mode == Mode::Cpu || a.active()) && !a.machine.admin {
        return Err("Open RFlow as administrator once to change automatic fan control.".into());
    }
    if a.active() && !a.startup.linked(a) {
        let next = Plan::Fans(Selection::capture(a)?);
        return curves::start(a, next);
    }
    a.startup.job = Some(
        std::thread::Builder::new()
            .name("RFlow sign-in".into())
            .spawn(move || match mode {
                Mode::Cpu => {
                    uninstall()?;
                    Ok(Mode::Off)
                }
                Mode::Monitor => {
                    set_tray(false)?;
                    Ok(Mode::Off)
                }
                Mode::Off => {
                    set_tray(true)?;
                    Ok(Mode::Monitor)
                }
            })
            .map_err(err)?,
    );
    Ok(())
}
pub fn poll(a: &mut App) {
    recovery::poll(a);
    if a.startup.job.as_ref().is_some_and(|job| job.is_finished()) {
        let result = a
            .startup
            .job
            .take()
            .unwrap()
            .join()
            .unwrap_or_else(|_| Err("Sign-in task failed".into()));
        match result {
            Ok(mode) => {
                a.startup.mode = mode;
                a.startup.approved = if let Some(pending) = a.startup.pending.take() {
                    let (plan, local) = *pending;
                    local.accept(a);
                    Some(plan)
                } else {
                    None
                };
                refresh_headers(a);
                // Only a completed protected write can change the resume
                // baseline. The running thread retains its initial hardware
                // authorization until the next complete handoff.
                if let Some(plan) = &a.startup.approved
                    && plan.matches(a)
                    && a.startup
                        .guard
                        .as_ref()
                        .is_some_and(|g| g.binding.linked(a))
                    && let Some(guard) = &mut a.startup.guard
                    && guard.verified()
                {
                    guard.binding = plan.clone();
                }
                if matches!(
                    a.modal,
                    crate::app::Modal::None | crate::app::Modal::Updates
                ) {
                    a.message = match mode {
                        Mode::Cpu => "Curves saved on this PC and for Windows startup.",
                        Mode::Monitor => "RFlow will open in the tray at sign-in. Monitoring only.",
                        Mode::Off => "Windows startup disabled. This session is unchanged.",
                    }
                    .into()
                }
            }
            Err(e) => {
                a.startup.pending = None;
                if matches!(
                    a.modal,
                    crate::app::Modal::None | crate::app::Modal::Updates
                ) {
                    a.message = e
                }
            }
        }
    }
}
