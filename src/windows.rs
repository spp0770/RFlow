use crate::paint::{Canvas, Pos};
#[cfg(test)]
mod tests;
use crate::{app::*, link, view};
use std::{
    cell::{Cell, RefCell},
    mem::size_of,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*, GdiPlus::*},
        System::{LibraryLoader::GetModuleHandleW, Registry::*},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

thread_local! {
    static APP:RefCell<App>=RefCell::new(App::new());
    static SCALE:Cell<f32>=const {Cell::new(1.)};
    static TASKBAR:Cell<u32>=const {Cell::new(0)};
    static LAST_HOVER:Cell<Option<Instant>>=const {Cell::new(None)};
}

const WM_MOUSELEAVE: u32 = 0x02a3;
const TRAY: u32 = WM_APP + 10;
const CONTROL_DONE: u32 = WM_APP + 11;

fn value(path: *const u16, key: *const u16) -> String {
    let mut buf = [0u16; 256];
    let mut len = size_of::<[u16; 256]>() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            path,
            key,
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if rc != 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())])
        .trim()
        .to_owned()
}
pub fn board_vendor() -> String {
    value(
        w!("HARDWARE\\DESCRIPTION\\System\\BIOS"),
        w!("BaseBoardManufacturer"),
    )
}
pub fn machine() -> Machine {
    let mut driver = value(
        w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\PawnIO"),
        w!("DisplayVersion"),
    );
    let probe = crate::access::detect(&driver);
    if driver.is_empty() && probe != crate::access::Probe::Missing {
        driver = "Detected".into();
    }
    Machine {
        probe,
        board: value(
            w!("HARDWARE\\DESCRIPTION\\System\\BIOS"),
            w!("BaseBoardProduct"),
        ),
        cpu: value(
            w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"),
            w!("ProcessorNameString"),
        ),
        driver,
        installed: !link::legacy()
            || link::adapter().exists()
                && link::adapter()
                    .with_file_name("LibreHardwareMonitorLib.dll")
                    .exists(),
        admin: unsafe { IsUserAnAdmin() != 0 },
    }
}

fn icon(small: bool) -> HICON {
    unsafe {
        let size = GetSystemMetrics(if small { SM_CXSMICON } else { SM_CXICON });
        LoadImageW(
            GetModuleHandleW(null()),
            std::ptr::without_provenance(1),
            IMAGE_ICON,
            size,
            size,
            LR_SHARED,
        )
    }
}

fn tray(hwnd: HWND, action: u32) -> bool {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    if action == NIM_DELETE {
        return unsafe { Shell_NotifyIconW(action, &data) != 0 };
    }
    data.uFlags = NIF_TIP;
    if action == NIM_ADD {
        LAST_HOVER.set(None);
        data.uFlags |= NIF_ICON | NIF_MESSAGE;
        data.uCallbackMessage = TRAY;
        data.hIcon = icon(true);
    }
    let tip = APP.with_borrow(|a| {
        if a.startup.retry_pending() {
            "RFlow   Waiting to check saved fans…".into()
        } else if a.active() && a.link.as_ref().is_some_and(|l| l.handed_off()) {
            let count = a
                .link
                .as_ref()
                .unwrap()
                .targets
                .iter()
                .filter(|t| t.sample.applied > 0)
                .count();
            format!("RFlow   {count} active   NVIDIA automatic after 0 RPM")
        } else if a.active() && a.applied == 0 {
            format!("RFlow   {}   Starting control…", a.header())
        } else if a.active() {
            format!(
                "RFlow   {}   {:.0}°C   {}%   {} RPM",
                a.header(),
                a.latest.map_or(0., |r| r.raw),
                a.applied,
                a.rpm
            )
        } else if a.link.is_some() {
            format!("RFlow   {}   Read only", a.header())
        } else {
            "RFlow   Fan curve".into()
        }
    });
    for (out, ch) in data.szTip.iter_mut().zip(tip.encode_utf16()) {
        *out = ch;
    }
    unsafe { Shell_NotifyIconW(action, &data) != 0 }
}

fn show(hwnd: HWND) {
    APP.with_borrow_mut(|a| {
        a.sync_control();
        a.updates.hidden = false;
        a.hub.live.pause(false);
        // A monitor-only tray launch still owes the user their walkthrough.
        // Existing dialogs and a running fan controller take precedence.
        a.offer_guide(true);
    });
    tray(hwnd, NIM_DELETE);
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
        SetTimer(hwnd, 1, REFRESH_MS, None);
        InvalidateRect(hwnd, null(), 0);
    }
}

fn hover_tray(hwnd: HWND) {
    let now = Instant::now();
    if LAST_HOVER
        .get()
        .is_some_and(|last| now.duration_since(last) < Duration::from_secs(1))
    {
        return;
    }
    LAST_HOVER.set(Some(now));
    // Let CONTROL_DONE handle a fault even if it races a hover.
    let changed = APP.with_borrow_mut(|a| {
        a.sync_control();
        a.modal == Modal::Error || a.startup.retry_pending()
    });
    if changed {
        unsafe {
            SetTimer(hwnd, 1, REFRESH_MS, None);
        }
    }
    tray(hwnd, NIM_MODIFY);
}

fn pos(l: LPARAM) -> Pos {
    let s = SCALE.get();
    [l as i16 as f32 / s, (l >> 16) as i16 as f32 / s]
}

fn paint(hwnd: HWND, dc: HDC) {
    let mut rect = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut rect);
    }
    if rect.right > 0 && rect.bottom > 0 {
        Canvas::render(dc, rect.right, rect.bottom, SCALE.get(), |c| {
            APP.with_borrow_mut(|a| view::draw(a, c))
        });
    }
}

fn stop(hwnd: HWND, closing: bool) {
    let failed = APP.with_borrow_mut(|a| {
        let live = a.active();
        a.stop();
        live && a.modal == Modal::Error
    });
    if failed && closing {
        unsafe {
            MessageBoxW(
                hwnd,
                w!("Restore unverified. Check fan speed and reboot if necessary."),
                w!("RFlow"),
                MB_OK | MB_ICONWARNING,
            );
        }
    } else if failed {
        show(hwnd);
    }
}

unsafe extern "system" fn window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Drop every APP borrow before calling Win32 functions which may pump messages.
    unsafe {
        match msg {
            WM_CREATE => {
                let dark = 1i32;
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                    (&dark as *const i32).cast(),
                    4,
                );
                SetTimer(hwnd, 1, REFRESH_MS, None);
            }
            WM_ERASEBKGND => return 1,
            WM_PRINTCLIENT => paint(hwnd, wp as HDC),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                paint(hwnd, dc);
                EndPaint(hwnd, &ps);
            }
            WM_TIMER if wp == 2 => {
                if APP.with_borrow(|a| {
                    a.startup.job.is_none() && !a.access.busy() && !a.updates.installing()
                }) {
                    KillTimer(hwnd, 2);
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
            }
            CONTROL_DONE if !APP.with_borrow(App::control_ended) => return 0,
            WM_TIMER | CONTROL_DONE => {
                let hidden = IsWindowVisible(hwnd) == 0;
                let (error, idle, repaint) = APP.with_borrow_mut(|a| {
                    let repaint = a.refresh();
                    (a.modal == Modal::Error, hidden && a.can_park(), repaint)
                });
                if APP.with_borrow(|a| a.access.reopened || a.updates.reopening) {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                } else if hidden {
                    if error {
                        show(hwnd);
                    } else if idle {
                        KillTimer(hwnd, 1);
                    } else if msg == CONTROL_DONE {
                        // A verified, temporary interruption scheduled a retry.
                        SetTimer(hwnd, 1, REFRESH_MS, None);
                        tray(hwnd, NIM_MODIFY);
                    }
                } else if repaint {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_MOUSEWHEEL => {
                let delta = (wp >> 16) as i16;
                if delta != 0 && APP.with_borrow_mut(|a| a.turn_page(delta < 0)) {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_LBUTTONDOWN => {
                let p = pos(lp);
                let act = APP.with_borrow_mut(|a| {
                    let act = a.hit(p);
                    a.action(act);
                    if matches!(act, Action::Slider(_)) {
                        a.drag_to(p);
                    }
                    act
                });
                if matches!(act, Action::Point(_) | Action::Slider(_)) {
                    SetCapture(hwnd);
                }
                if APP.with_borrow(|a| a.updates.reopening) {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                InvalidateRect(hwnd, null(), 0);
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                APP.with_borrow_mut(|a| a.drag = Action::Nothing);
                if msg == WM_LBUTTONUP {
                    ReleaseCapture();
                }
            }
            WM_MOUSEMOVE => {
                let p = pos(lp);
                let (redraw, hand) = APP.with_borrow_mut(|a| {
                    let prev = a.hover;
                    a.hover = a.hit(p);
                    a.drag_to(p);
                    (
                        prev != a.hover || a.drag != Action::Nothing,
                        a.hover != Action::Nothing,
                    )
                });
                SetCursor(LoadCursorW(
                    null_mut(),
                    if hand { IDC_HAND } else { IDC_ARROW },
                ));
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    ..Default::default()
                };
                TrackMouseEvent(&mut track);
                if redraw {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_MOUSELEAVE => {
                APP.with_borrow_mut(|a| a.hover = Action::Nothing);
                InvalidateRect(hwnd, null(), 0);
            }
            WM_KEYDOWN => {
                use crate::guide::Command;
                let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
                APP.with_borrow_mut(|a| match wp as u16 {
                    k if a.modal == Modal::Guide => {
                        if lp & (1 << 30) != 0 {
                            return;
                        }
                        if ctrl && a.access.page.is_some() {
                            use crate::access::Request;
                            a.action(Action::Access(match k {
                                VK_A => Request::Elevate,
                                VK_I => Request::Install,
                                VK_R => Request::Recheck,
                                _ => return,
                            }));
                            return;
                        }
                        a.action(Action::Guide(match k {
                            VK_ESCAPE => Command::Skip,
                            VK_LEFT | VK_BACK => Command::Back,
                            VK_SPACE if a.guide.step == 1 => Command::ToggleCase,
                            VK_SPACE => Command::Verify,
                            VK_RETURN => a.guide.enter(),
                            VK_RIGHT => Command::Next,
                            VK_UP => Command::Move(false),
                            VK_DOWN => Command::Move(true),
                            VK_1..=VK_4 => Command::Pick((k - VK_1) as usize),
                            _ => return,
                        }));
                    }
                    VK_ESCAPE if a.active() && a.modal != Modal::Updates => a.stop(),
                    VK_ESCAPE => a.action(Action::Cancel),
                    VK_PRIOR | VK_NEXT => {
                        a.turn_page(wp as u16 == VK_NEXT);
                    }
                    VK_LEFT => a.adjust(-1, 0),
                    VK_RIGHT => a.adjust(1, 0),
                    VK_UP => a.adjust(0, 1),
                    VK_DOWN => a.adjust(0, -1),
                    VK_S if ctrl && a.editing() => a.action(Action::Save),
                    VK_TAB if a.editing() && a.can_edit() => {
                        a.focus_next();
                    }
                    _ => {}
                });
                InvalidateRect(hwnd, null(), 0);
            }
            WM_SYSCOMMAND if wp as u32 & 0xfff0 == SC_MINIMIZE => {
                if tray(hwnd, NIM_ADD) {
                    ShowWindow(hwnd, SW_HIDE);
                    APP.with_borrow_mut(|a| {
                        a.updates.hidden = true;
                        a.hub.live.pause(true);
                    });
                    // The next timer drains any last sensor frame and parks
                    // only after the overview confirms it is asleep.
                } else {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
            }
            TRAY => match lp as u32 {
                WM_MOUSEMOVE => hover_tray(hwnd),
                WM_LBUTTONUP => show(hwnd),
                WM_RBUTTONUP => {
                    let menu = CreatePopupMenu();
                    AppendMenuW(menu, MF_STRING, 1, w!("Open RFlow"));
                    AppendMenuW(menu, MF_STRING, 2, w!("Restore and exit"));
                    let mut p = POINT::default();
                    GetCursorPos(&mut p);
                    SetForegroundWindow(hwnd);
                    let item = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON,
                        p.x,
                        p.y,
                        0,
                        hwnd,
                        null(),
                    );
                    DestroyMenu(menu);
                    match item {
                        1 => show(hwnd),
                        2 => {
                            PostMessageW(hwnd, WM_CLOSE, 0, 0);
                        }
                        _ => {}
                    }
                }
                _ => {}
            },
            WM_POWERBROADCAST if wp as u32 == PBT_APMSUSPEND => {
                let failed = APP.with_borrow_mut(|a| {
                    a.updates.cancel_restart();
                    crate::startup::suspend(a);
                    a.modal == Modal::Error
                });
                if failed {
                    show(hwnd);
                }
                return 1;
            }
            WM_POWERBROADCAST if wp as u32 == PBT_APMRESUMEAUTOMATIC => {
                APP.with_borrow_mut(crate::startup::wake);
                SetTimer(hwnd, 1, REFRESH_MS, None);
                InvalidateRect(hwnd, null(), 0);
                return 1;
            }
            WM_QUERYENDSESSION => {
                APP.with_borrow_mut(|a| a.updates.cancel_restart());
                stop(hwnd, false);
                return 1;
            }
            WM_CLOSE => {
                if APP.with_borrow_mut(|a| {
                    a.updates.cancel_restart();
                    a.access.cancel();
                    a.startup.job.is_some() || a.access.busy() || a.updates.installing()
                }) {
                    SetTimer(hwnd, 2, 200, None);
                    return 0;
                }
                KillTimer(hwnd, 1);
                stop(hwnd, true);
                APP.with_borrow_mut(|a| a.hub.live.shutdown());
                DestroyWindow(hwnd);
            }
            WM_DESTROY => {
                tray(hwnd, NIM_DELETE);
                PostQuitMessage(0);
            }
            _ if msg == TASKBAR.get() && msg != 0 && IsWindowVisible(hwnd) == 0 => {
                tray(hwnd, NIM_ADD);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

pub fn run(setup: Option<crate::access::Origin>) {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let mut token = 0;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            SuppressExternalCodecs: 1,
            ..Default::default()
        };
        if GdiplusStartup(&mut token, &input, null_mut()) != 0 {
            return;
        }
        let instance = GetModuleHandleW(null());
        let class = w!("RFlowStudio");
        TASKBAR.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            hInstance: instance,
            lpfnWndProc: Some(window),
            lpszClassName: class,
            hIcon: icon(false),
            hIconSm: icon(true),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut work = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
        let (w, h) = (work.right - work.left, work.bottom - work.top);
        let dpi = GetDpiForSystem() as f32 / 96.;
        let scale = dpi
            .min((w as f32 - 36. * dpi) / WIDTH)
            .min((h as f32 - 64. * dpi) / HEIGHT)
            .max(0.6);
        SCALE.set(scale);
        let mut rect = RECT {
            right: (WIDTH * scale).round() as i32,
            bottom: (HEIGHT * scale).round() as i32,
            ..Default::default()
        };
        AdjustWindowRect(&mut rect, style, 0);
        let (cx, cy) = (rect.right - rect.left, rect.bottom - rect.top);
        let hwnd = CreateWindowExW(
            0,
            class,
            w!("RFlow  ·  Dashboard"),
            style,
            work.left + (w - cx) / 2,
            work.top + (h - cy) / 2,
            cx,
            cy,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if !hwnd.is_null() {
            let resume = std::env::args_os()
                .nth(1)
                .is_some_and(|s| s == "--resume-cpu");
            let show = resume && std::env::args_os().nth(2).is_some_and(|s| s == "--show");
            let tray_start =
                resume && !show || std::env::args_os().nth(1).is_some_and(|s| s == "--tray");
            let minimize = APP.with_borrow_mut(|a| {
                let window_id = hwnd as usize;
                a.wake = Some(std::sync::Arc::new(move || {
                    PostMessageW(window_id as HWND, CONTROL_DONE, 0, 0);
                }));
                a.initialize(!tray_start && !resume && setup.is_none());
                if let Err(e) = crate::startup::initialize(a, resume) {
                    a.error(e);
                    return false;
                }
                if let Some(origin) = setup {
                    a.guide.open();
                    crate::access::show(a, origin);
                }
                tray_start
            });
            if minimize && tray(hwnd, NIM_ADD) {
                APP.with_borrow_mut(|a| {
                    a.updates.hidden = true;
                    a.hub.live.pause(true);
                });
            } else {
                ShowWindow(hwnd, SW_SHOWNORMAL);
                if IsWindowVisible(hwnd) == 0 {
                    ShowWindow(hwnd, SW_SHOWNORMAL);
                }
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        GdiplusShutdown(token);
    }
}
