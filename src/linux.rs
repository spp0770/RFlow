use crate::{
    app::*,
    layout,
    paint::{Canvas, Pos},
    view,
};
use cairo::{Context, Format, ImageSurface};
use sdl2::{
    EventPump, VideoSubsystem,
    event::{Event, WindowEvent},
    keyboard::{Keycode, Mod},
    mouse::MouseButton,
    pixels::PixelFormatEnum,
    video::Window,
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

// SDL reports window and mouse positions in screen units. Only the software
// surface tells us how many drawable pixels those units currently span.
#[derive(Default)]
struct Frame {
    buffer: Option<ImageSurface>,
    pixels: Pos,
}

impl Frame {
    fn draw(&mut self, app: &mut App, window: &Window, events: &EventPump) -> Result<(), String> {
        let (width, height) = window.size();
        if width == 0 || height == 0 {
            return Ok(());
        }
        let mut screen = window.surface(events)?;
        let (w, h) = screen.size();
        if w == 0 || h == 0 {
            return Ok(());
        }
        self.pixels = [w as f32 / width as f32, h as f32 / height as f32];
        let surface = match &mut self.buffer {
            Some(s) if (s.width(), s.height()) == (w as i32, h as i32) => s,
            slot => slot.insert(
                ImageSurface::create(Format::ARgb32, w as i32, h as i32)
                    .map_err(|e| e.to_string())?,
            ),
        };
        app.resize(w, h);
        let c = Canvas(Context::new(&*surface).map_err(|e| e.to_string())?);
        let [x, y] = app.layout.origin;
        let scale = f64::from(app.layout.scale);
        c.0.translate(x.into(), y.into());
        c.0.scale(scale, scale);
        view::draw(app, &c);
        drop(c);

        // A direct software blit avoids the renderer's SDL 2.28 surface APIs.
        let pitch = surface.stride() as u32;
        let mut bytes = surface.data().map_err(|e| e.to_string())?;
        let frame =
            sdl2::surface::Surface::from_data(&mut bytes, w, h, pitch, PixelFormatEnum::ARGB8888)?;
        frame.blit(None, &mut screen, None)?;
        screen.update_window()
    }

    fn pointer(&self, app: &App, x: i32, y: i32) -> Pos {
        app.layout
            .pointer(x as f32 * self.pixels[0], y as f32 * self.pixels[1])
    }

    // Exercise the same integer window-coordinate conversion used by SDL clicks.
    fn check_hit(&self, app: &App, window: &Window, target: Action) -> Result<Pos, String> {
        let (width, height) = window.size();
        let layout = app.layout;
        for &([x, y, w, h], action) in app.zones.iter().rev() {
            if action != target {
                continue;
            }
            let x =
                ((layout.origin[0] + (x + w * 0.5) * layout.scale) / self.pixels[0]).round() as i32;
            let y =
                ((layout.origin[1] + (y + h * 0.5) * layout.scale) / self.pixels[1]).round() as i32;
            let p = self.pointer(app, x, y);
            if (0..width as i32).contains(&x)
                && (0..height as i32).contains(&y)
                && app.hit(p) == target
            {
                return Ok(p);
            }
        }
        Err(format!("Missing {target:?} at {width}x{height}"))
    }
}

fn smoke_test(app: &mut App, window: &mut Window, events: &mut EventPump) -> Result<(), String> {
    use crate::hub::{Nav, Tab};
    let mut frame = Frame::default();
    app.action(Action::Guide(crate::guide::Command::Open));
    while app.modal == Modal::Guide {
        frame.draw(app, window, events)?;
        let step = app.guide.step;
        if step < crate::guide::FINAL_STEP {
            // "Unsure" skips the hardware scan and keeps this test read-only.
            let pick = if step == 1 {
                Keycode::Num4
            } else {
                Keycode::Num3
            };
            key(app, pick, Mod::NOMOD);
        }
        key(app, Keycode::Return, Mod::NOMOD);
        if app.modal == Modal::Guide && app.guide.step == step {
            return Err("Setup guide did not advance".into());
        }
    }

    let (w, h) = window.size();
    let (min_w, min_h) = window.minimum_size();
    let mut resized = false;
    for (width, height) in [(min_w, h), (w, min_h), (w, h)] {
        window.set_size(width, height).map_err(|e| e.to_string())?;
        events.pump_events();
        resized |= window.size() != (w, h);
        for dest in [Tab::Live, Tab::Curves] {
            frame.draw(app, window, events)?;
            let p = frame.check_hit(app, window, Action::Go(Nav::Tab(dest)))?;
            app.press(p);
            if app.hub.tab != dest {
                return Err("Navigation failed after resize".into());
            }
        }
        frame.draw(app, window, events)?;
        frame.check_hit(app, window, Action::Connect)?;
        // Open a mock picker without dispatching Connect to a hardware adapter.
        app.modal = Modal::Devices;
        frame.draw(app, window, events)?;
        let p = frame.check_hit(app, window, Action::Cancel)?;
        app.press(p);
        if app.modal != Modal::None {
            return Err("Could not close the fan picker".into());
        }
    }
    if !resized && (min_w, min_h) != (w, h) {
        return Err("The window did not resize".into());
    }
    Ok(())
}

fn display_area(video: &VideoSubsystem, index: i32) -> Result<(u32, u32, f32), String> {
    let bounds = video
        .display_usable_bounds(index)
        .or_else(|_| video.display_bounds(index))?;
    // Wayland already scales logical window sizes. X11 usually reports pixels.
    let scale = if video.current_video_driver() == "x11" {
        video
            .display_dpi(index)
            .ok()
            .map(|(dpi, _, _)| dpi / 96.)
            .filter(|s| s.is_finite())
            .unwrap_or(1.)
            .clamp(1., 2.)
    } else {
        1.
    };
    Ok((
        bounds.width().saturating_sub(36).max(1),
        bounds.height().saturating_sub(60).max(1),
        scale,
    ))
}

pub fn run(smoke: bool) -> Result<(), String> {
    let sdl = sdl2::init()?;
    let video = sdl.video()?;
    let (width, height, dpi) = display_area(&video, 0)?;
    let (w, h) = layout::initial_size(width, height, dpi);
    let mut window = video
        .window("RFlow", w, h)
        .position_centered()
        .resizable()
        .allow_highdpi()
        .hidden()
        .build()
        .map_err(|e| e.to_string())?;
    let (min_w, min_h) = layout::minimum_size(width, height, dpi);
    window
        .set_minimum_size(min_w, min_h)
        .map_err(|e| e.to_string())?;
    let mut icon = sdl2::surface::Surface::new(48, 48, PixelFormatEnum::RGBA32)?;
    icon.with_lock_mut(|pixels| {
        pixels.copy_from_slice(include_bytes!(concat!(env!("OUT_DIR"), "/rflow.rgba")))
    });
    window.set_icon(&icon);
    drop(icon);
    window.show();
    let mut events = sdl.event_pump()?;
    let mut app = App::new();
    if smoke {
        return smoke_test(&mut app, &mut window, &mut events);
    }
    let subsystem = sdl.event()?;
    subsystem.register_custom_event::<ControlDone>()?;
    let sender = subsystem.event_sender();
    app.wake = Some(std::sync::Arc::new(move || {
        let _ = sender.push_custom_event(ControlDone);
    }));
    app.initialize(true);
    let result = event_loop(&mut app, &mut window, &mut events);
    // Rendering can fail during a resize. Always finish the controller first.
    app.stop();
    app.hub.live.shutdown();
    if app.modal == Modal::Error {
        return Err(app.message);
    }
    result
}

struct ControlDone;

fn event_loop(app: &mut App, window: &mut Window, events: &mut EventPump) -> Result<(), String> {
    let refresh = Duration::from_millis(REFRESH_MS.into());
    let mut deadline = Instant::now() + refresh;
    let mut frame = Frame::default();
    let mut hidden = false;
    let mut redraw = true;
    let mut closing = false;
    let mut pending = None;
    let mut batch = 0;
    while !app.updates.reopening && (!closing || app.updates.installing()) {
        // Merge consecutive geometry events, but paint before processing input.
        // Bound each batch so a long resize never starves rendering or workers.
        if redraw && !hidden && !matches!(pending, Some(Event::Window { .. })) {
            frame.draw(app, window, events)?;
            redraw = false;
        }
        let parked = hidden && app.can_park() && !app.control_ended();
        let event = pending.take().or_else(|| {
            if parked {
                Some(events.wait_event())
            } else {
                let timeout = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis() as u32;
                events.wait_event_timeout(timeout.max(1))
            }
        });
        if let Some(event) = event {
            if batch < 32 && matches!(event, Event::Window { .. }) {
                pending = events.poll_event();
                batch += 1;
            } else {
                batch = 0;
            }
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
                Event::Window { win_event, .. } => match win_event {
                    WindowEvent::Minimized | WindowEvent::Hidden => {
                        hidden = true;
                        app.reset_pointer();
                        app.hub.live.pause(true);
                        frame.buffer = None;
                    }
                    WindowEvent::Shown | WindowEvent::Maximized | WindowEvent::Restored => {
                        if hidden && !window.is_minimized() {
                            app.hub.live.pause(false);
                            app.sync_control();
                            hidden = false;
                        }
                        redraw = true;
                    }
                    WindowEvent::DisplayChanged(index) => {
                        if let Ok((w, h, dpi)) = display_area(window.subsystem(), index) {
                            let (w, h) = layout::minimum_size(w, h, dpi);
                            window.set_minimum_size(w, h).map_err(|e| e.to_string())?;
                        }
                        redraw = true;
                    }
                    WindowEvent::Exposed
                    | WindowEvent::Resized(..)
                    | WindowEvent::SizeChanged(..) => {
                        redraw = true;
                    }
                    WindowEvent::FocusLost => {
                        redraw |= app.hover != Action::Nothing || app.drag != Action::Nothing;
                        app.reset_pointer();
                    }
                    WindowEvent::Leave => {
                        redraw |= app.hover != Action::Nothing;
                        app.hover = Action::Nothing;
                    }
                    _ => {}
                },
                _ if hidden => {}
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
                    app.press(frame.pointer(app, x, y));
                    redraw = true;
                }
                Event::MouseButtonUp {
                    mouse_btn: MouseButton::Left,
                    ..
                } => {
                    redraw |= app.drag != Action::Nothing;
                    app.drag = Action::Nothing;
                }
                Event::MouseMotion { x, y, .. } => {
                    redraw |= app.motion(frame.pointer(app, x, y));
                }
                Event::KeyDown {
                    keycode: Some(k),
                    keymod,
                    repeat,
                    ..
                } if !repeat || app.modal != Modal::Guide => {
                    key(app, k, keymod);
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
    Ok(())
}
