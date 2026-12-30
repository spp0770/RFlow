use crate::{app::*, paint::Canvas, view};
use cairo::{Context, Format, ImageSurface};
use sdl2::{
    event::{Event, WindowEvent},
    keyboard::{Keycode, Mod},
    mouse::MouseButton,
    pixels::PixelFormatEnum,
};
use std::{
    fs,
    time::{Duration, Instant},
};

pub fn machine() -> Machine {
    let board = fs::read_to_string("/sys/devices/virtual/dmi/id/board_name")
        .unwrap_or_else(|_| "Unknown board".into());
    let info = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let cpu = info
        .lines()
        .find(|line| line.starts_with("model name"))
        .and_then(|line| line.split_once(':'))
        .map_or(std::env::consts::ARCH, |(_, v)| v.trim());
    Machine {
        board: board.trim().into(),
        cpu: cpu.into(),
        driver: "/sys/class/hwmon".into(),
        admin: true,
        installed: std::path::Path::new("/sys/class/hwmon").is_dir(),
    }
}

fn key(a: &mut App, key: Keycode, mods: Mod) {
    use crate::guide::Command;
    if a.modal == Modal::Guide {
        a.action(Action::Guide(match key {
            Keycode::Escape => Command::Skip,
            Keycode::Left | Keycode::Backspace => Command::Back,
            Keycode::Space if a.guide.step == 1 => Command::ToggleCase,
            Keycode::Space => Command::Verify,
            Keycode::Return => a.guide.enter(),
            Keycode::Right => Command::Next,
            Keycode::Up => Command::Move(false),
            Keycode::Down => Command::Move(true),
            Keycode::Num1 => Command::Pick(0),
            Keycode::Num2 => Command::Pick(1),
            Keycode::Num3 => Command::Pick(2),
            Keycode::Num4 => Command::Pick(3),
            _ => return,
        }));
        return;
    }
    match key {
        Keycode::Escape if a.active() && a.modal != Modal::Updates => a.stop(),
        Keycode::Escape => a.action(Action::Cancel),
        Keycode::PageUp | Keycode::PageDown => {
            a.turn_page(key == Keycode::PageDown);
        }
        Keycode::Left => a.adjust(-1, 0),
        Keycode::Right => a.adjust(1, 0),
        Keycode::Up => a.adjust(0, 1),
        Keycode::Down => a.adjust(0, -1),
        Keycode::S if mods.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD) && a.editing() => {
            a.action(Action::Save)
        }
        Keycode::Tab if a.editing() && a.can_edit() => {
            a.focus_next();
        }
        _ => {}
    }
}

pub fn run(smoke: bool) -> Result<(), String> {
    let sdl = sdl2::init()?;
    let video = sdl.video()?;
    let bounds = video
        .display_usable_bounds(0)
        .or_else(|_| video.display_bounds(0))?;
    let scale = ((bounds.width() as f32 - 36.) / WIDTH)
        .min((bounds.height() as f32 - 60.) / HEIGHT)
        .clamp(0.6, 1.);
    let (w, h) = (
        (WIDTH * scale).round() as u32,
        (HEIGHT * scale).round() as u32,
    );
    let mut window = video
        .window("RFlow", w, h)
        .position_centered()
        .hidden()
        .build()
        .map_err(|e| e.to_string())?;
    let mut icon = sdl2::surface::Surface::new(48, 48, PixelFormatEnum::RGBA32)?;
    icon.with_lock_mut(|pixels| {
        pixels.copy_from_slice(include_bytes!(concat!(env!("OUT_DIR"), "/rflow.rgba")))
    });
    window.set_icon(&icon);
    drop(icon);
    window.show();
    let mut surface =
        ImageSurface::create(Format::ARgb32, w as i32, h as i32).map_err(|e| e.to_string())?;
    let pitch = surface.stride() as u32;
    let mut app = App::new();
    struct ControlDone;
    let subsystem = sdl.event()?;
    subsystem.register_custom_event::<ControlDone>()?;
    let sender = subsystem.event_sender();
    app.wake = Some(std::sync::Arc::new(move || {
        let _ = sender.push_custom_event(ControlDone);
    }));
    if smoke {
        app.action(Action::Guide(crate::guide::Command::Open));
    } else {
        app.initialize(true);
    }
    let mut events = sdl.event_pump()?;
    let refresh = Duration::from_millis(crate::app::REFRESH_MS.into());
    let mut deadline = Instant::now() + refresh;
    let mut hidden = false;
    let mut redraw = true;
    let pos = |x: i32, y: i32| [x as f32 / scale, y as f32 / scale];
    let mut closing = false;
    let mut visited_sensors = false;
    loop {
        if app.updates.reopening || closing && !app.updates.installing() {
            break;
        }
        if redraw && !hidden {
            let c = Canvas(Context::new(&surface).map_err(|e| e.to_string())?);
            c.0.scale(scale as f64, scale as f64);
            view::draw(&mut app, &c);
            drop(c);
            // A direct software blit avoids the renderer's SDL 2.28 surface APIs.
            let mut bytes = surface.data().map_err(|e| e.to_string())?;
            let frame = sdl2::surface::Surface::from_data(
                &mut bytes,
                w,
                h,
                pitch,
                PixelFormatEnum::ARGB8888,
            )?;
            let mut screen = window.surface(&events)?;
            frame.blit(None, &mut screen, None)?;
            screen.update_window()?;
            redraw = false;
            if smoke {
                if app.modal == Modal::Guide {
                    let step = app.guide.step;
                    if step < crate::guide::FINAL_STEP {
                        let pick = if step == 1 {
                            Keycode::Num4
                        } else {
                            Keycode::Num3
                        };
                        key(&mut app, pick, Mod::NOMOD);
                    }
                    key(&mut app, Keycode::Return, Mod::NOMOD);
                    if app.modal == Modal::Guide && app.guide.step == step {
                        return Err("Setup guide did not advance".into());
                    }
                    redraw = true;
                    continue;
                }
                if app.modal == Modal::Devices {
                    if app.hit([198., 622.]) != Action::Cancel {
                        return Err("Missing fan picker".into());
                    }
                    break;
                }
                use crate::hub::{Nav, Tab};
                if !visited_sensors || app.hub.tab != Tab::Curves {
                    let dest = if visited_sensors {
                        Tab::Curves
                    } else {
                        Tab::Live
                    };
                    visited_sensors = true;
                    let act = Action::Go(Nav::Tab(dest));
                    if !app.zones.iter().any(|(_, a)| *a == act) {
                        return Err("Missing navigation link".into());
                    }
                    app.action(act);
                    redraw = true;
                    continue;
                }
                if app.hit([900., 158.]) != Action::Connect {
                    return Err("Missing connection button".into());
                }
                // Exercise the picker without launching a hardware adapter.
                app.modal = Modal::Devices;
                redraw = true;
                continue;
            }
        }
        let parked = hidden && app.can_park() && !app.control_ended();
        let event = if parked {
            Some(events.wait_event())
        } else {
            let timeout = deadline
                .saturating_duration_since(Instant::now())
                .as_millis() as u32;
            events.wait_event_timeout(timeout.max(1))
        };
        if let Some(event) = event {
            match event {
                Event::User { .. } => {
                    let _ = event.as_user_event_type::<ControlDone>();
                }
                Event::Quit { .. }
                | Event::Window {
                    win_event: WindowEvent::Close,
                    ..
                } => {
                    app.updates.cancel_restart();
                    closing = true;
                }
                Event::Window {
                    win_event: WindowEvent::Minimized | WindowEvent::Hidden,
                    ..
                } => {
                    hidden = true;
                    app.hub.live.pause(true);
                }
                Event::Window {
                    win_event: WindowEvent::Shown | WindowEvent::Restored | WindowEvent::Exposed,
                    ..
                } => {
                    if hidden {
                        app.hub.live.pause(false);
                        app.sync_control();
                    }
                    hidden = false;
                    redraw = true;
                }
                Event::Window {
                    win_event: WindowEvent::FocusLost,
                    ..
                } => {
                    app.drag = Action::Nothing;
                    app.hover = Action::Nothing;
                }
                Event::MouseWheel { y, direction, .. } if y != 0 => {
                    let flipped = direction == sdl2::mouse::MouseWheelDirection::Flipped;
                    redraw |= app.turn_page((y < 0) != flipped);
                }
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } => {
                    let p = pos(x, y);
                    let act = app.hit(p);
                    app.action(act);
                    if matches!(act, Action::Slider(_)) {
                        app.drag_to(p)
                    }
                    redraw = true;
                }
                Event::MouseButtonUp {
                    mouse_btn: MouseButton::Left,
                    ..
                } => app.drag = Action::Nothing,
                Event::MouseMotion { x, y, .. } => {
                    let p = pos(x, y);
                    let hit = app.hit(p);
                    redraw |= app.hover != hit || app.drag != Action::Nothing;
                    app.hover = hit;
                    app.drag_to(p);
                }
                Event::KeyDown {
                    keycode: Some(k),
                    keymod,
                    repeat,
                    ..
                } if !repeat || app.modal != Modal::Guide => {
                    key(&mut app, k, keymod);
                    redraw = true;
                }
                _ => {}
            }
        }
        if app.control_ended() || ((!parked || !hidden) && Instant::now() >= deadline) {
            redraw |= app.refresh();
            if hidden && app.modal == Modal::Error {
                window.restore();
            }
            deadline = Instant::now() + refresh;
        }
    }
    app.stop();
    app.hub.live.shutdown();
    if app.modal == Modal::Error {
        return Err(app.message);
    }
    Ok(())
}
