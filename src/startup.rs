//! Windows logon is opt-in. The elevated task runs a protected copy, never
//! an executable or a script in Downloads, AppData or another writable path.
mod desktop;
mod relaunch;
mod replace;
mod signature;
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
<RegistrationInfo><Description>RFlow · guarded CPU_FAN smoothing at sign-in. Disable on the Fan curve tab.</Description></RegistrationInfo>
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
fn install(plan: &Binding) -> Result<()> {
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
    let exe = std::env::current_exe().map_err(err)?;
    let bytes = fs::read(&exe).map_err(err)?;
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
    pub job: Option<std::thread::JoinHandle<Result<Mode>>>,
}
pub struct Guard {
    dir: PathBuf,
    binding: Binding,
    started: Instant,
    low: u32,
    armed: Option<Instant>,
    response: bool,
    settled: bool,
}
fn report(dir: &Path, text: &str) {
    let _ = atomic_file(
        dir,
        "session.txt",
        format!("pid={} {text}\n", std::process::id()).as_bytes(),
    );
}
impl Guard {
    // A configured task alone does not mean this window owns CPU_FAN.
    // Only the verified sign-in controller may request a guarded restart.
    pub fn can_resume(&self, a: &App) -> bool {
        a.startup.mode == Mode::Cpu
            && a.machine.admin
            && self.response
            && self.armed.is_some()
            && self.binding.curve == a.curve()
            && self.binding.slot == a.profiles.selected
            && a.applied >= 42
            && a.link.as_ref().is_some_and(|l| {
                l.targets.len() == 1 && l.armed && !l.gaming && l.targets[0].fan.name == FAN
            })
    }

    pub fn check_restart(&self, a: &App) -> bool {
        self.can_resume(a)
            && std::env::args_os()
                .nth(1)
                .is_some_and(|s| s == "--resume-cpu")
            && self.binding.check(a).is_ok()
            && fs::read(self.dir.join("resume.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Binding>(&b).ok())
                .as_ref()
                == Some(&self.binding)
    }

    pub fn note(&self, text: &str) {
        report(&self.dir, text)
    }
    pub fn update(
        &mut self,
        link: &mut link::Link,
        s: &link::Sample,
        curve: Curve,
        ctl: &mut rflow::Controller,
    ) -> Result<()> {
        if link.targets.len() != 1
            || link.targets[0].fan.name != FAN
            || link.gaming
            || curve != self.binding.curve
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
            if link.reads >= 32 && self.low >= 8 && s.raw < 75. && s.rpm <= 1450 && link.can_arm() {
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
        let exe = std::env::current_exe().map_err(err)?;
        let bytes = fs::read(&exe).map_err(err)?;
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
pub fn initialize(a: &mut App, resume: bool) -> Result<()> {
    if tray_enabled() {
        a.startup.mode = Mode::Monitor
    }
    let dir = root()?;
    if dir.join("resume.json").is_file() && (!a.machine.admin || our_task(&dir).unwrap_or(false)) {
        a.startup.mode = Mode::Cpu;
    }
    if !resume {
        return Ok(());
    }
    if a.startup.mode != Mode::Cpu || std::env::current_exe().map_err(err)? != dir.join("RFlow.exe")
    {
        return Err("CPU_FAN sign-in task or installation changed.".into());
    }
    let mut start = || -> Result<()> {
        let binding: Binding =
            serde_json::from_slice(&fs::read(dir.join("resume.json")).map_err(err)?)
                .map_err(err)?;
        binding.check(a)?;
        sync::refresh_helper(&dir);
        // Use the same scan for choosing and opening the channel. Never reuse
        // a device number from another boot, a file, or another process.
        let scan = scan()?;
        let i = pair(&scan.fans)?;
        a.link = Some(scan.open(i, false)?);
        a.restart();
        a.startup.guard = Some(Guard {
            dir: dir.clone(),
            binding,
            started: Instant::now(),
            low: 0,
            armed: None,
            response: false,
            settled: false,
        });
        a.hub.tab = crate::hub::Tab::Curves;
        report(
            &dir,
            "Checking CPU_FAN and protected CPU_OPT before takeover.",
        );
        Ok(())
    };
    let result = start();
    if let Err(e) = &result {
        report(&dir, &format!("Skipped CPU_FAN. {e}"))
    }
    result
}
pub fn toggle(a: &mut App) -> Result<()> {
    if a.startup.job.is_some() {
        return Ok(());
    }
    let mode = a.startup.mode;
    let plan = if mode == Mode::Off && a.active() {
        if a.header() != FAN
            || a.link
                .as_ref()
                .is_none_or(|l| l.gaming || l.targets.len() != 1)
            || a.applied == 0
        {
            return Err("Sign-in control requires a running CPU-only CPU_FAN profile.".into());
        }
        Some(Binding::capture(a)?)
    } else {
        None
    };
    if mode == Mode::Cpu && !a.machine.admin {
        return Err("Reopen as administrator to disable the CPU_FAN task.".into());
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
                    if let Some(plan) = plan {
                        install(&plan)?;
                        Ok(Mode::Cpu)
                    } else {
                        set_tray(true)?;
                        Ok(Mode::Monitor)
                    }
                }
            })
            .map_err(err)?,
    );
    Ok(())
}
pub fn poll(a: &mut App) {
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
                if matches!(
                    a.modal,
                    crate::app::Modal::None | crate::app::Modal::Updates
                ) {
                    a.message = match mode {
                        Mode::Cpu => {
                            "At sign-in, RFlow will check the hardware before restoring CPU_FAN."
                        }
                        Mode::Monitor => "RFlow will open in the tray at sign-in. Monitoring only.",
                        Mode::Off => "Windows startup disabled. This session is unchanged.",
                    }
                    .into()
                }
            }
            Err(e) => {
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
