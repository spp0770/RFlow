use super::*;
use crate::hub::{Nav, Tab};
use std::{
    path::Path,
    time::{Duration, Instant},
};

#[test]
fn fan_editor_and_sensor_navigation() {
    let mut a = App::new();
    let output = std::env::var_os("RFLOW_RENDER_TESTS");
    assert_eq!(a.hub.tab, Tab::Curves);
    a.machine.cpu = "AMD Ryzen 7 7800X3D 8-Core Processor".into();
    a.machine.board = "X870 AORUS ELITE WIFI7 ICE".into();
    a.machine.admin = true;
    a.machine.installed = true;
    a.machine.driver = "2.2.0.0".into();
    a.machine.probe = crate::access::Probe::Ready;
    let live = &mut a.hub.live;
    live.names = [
        "CPU_FAN_RPM",
        "CPU_OPT_RPM",
        "SYS_FAN1_RPM",
        "SYS_FAN2_RPM",
        "SYS_FAN3_RPM",
        "GPU 1 fan 1_RPM",
        "GPU 1 fan 2_RPM",
        "CPU package_C",
        "CPU die_C",
        "GPU core_C",
        "GPU hotspot_C",
        "GPU memory_junction_C",
        "Motherboard_C",
        "Chipset_C",
        "VRM_C",
        "Core 0_C",
        "Core 1_C",
        "Core 2_C",
        "Core 3_C",
    ]
    .map(String::from)
    .to_vec();
    live.values = [
        924., 2970., 650., 630., 478., 1148., 1151., 53., 50., 61., 74., 66., 38., 49., 51., 47.,
        45., 41., 44.,
    ]
    .map(Some)
    .to_vec();
    live.likely_pump = Some("CPU_OPT".into());
    live.hint = "Pump labels are estimates based on fan speed.".into();
    unsafe {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            SuppressExternalCodecs: 1,
            ..Default::default()
        };
        let mut token = 0;
        assert_eq!(GdiplusStartup(&mut token, &input, null_mut()), 0);
        let desktop = GetDC(null_mut());
        let dc = CreateCompatibleDC(desktop);
        let (w, h) = (WIDTH as i32, HEIGHT as i32);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: 40,
                biWidth: w,
                biHeight: h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut data = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut data, null_mut(), 0);
        assert!(!data.is_null());
        let old = SelectObject(dc, bmp);
        let draw = |a: &mut App, title: &str, info: &BITMAPINFO, data: *mut std::ffi::c_void| {
            let (w, h) = (info.bmiHeader.biWidth, info.bmiHeader.biHeight);
            a.resize(w as u32, h as u32);
            Canvas::render(dc, w, h, a.layout, |c| view::draw(a, c));
            if output.is_some() {
                GdiFlush();
                let len = (w * h * 4) as u32;
                let mut file = b"BM".to_vec();
                file.extend((len + 54).to_le_bytes());
                file.extend([0; 4]);
                file.extend(54u32.to_le_bytes());
                file.extend(std::slice::from_raw_parts(
                    (&info.bmiHeader as *const BITMAPINFOHEADER).cast::<u8>(),
                    40,
                ));
                file.extend(std::slice::from_raw_parts(data.cast::<u8>(), len as usize));
                std::fs::write(format!("target/test-{title}.bmp"), file).unwrap();
            }
        };
        let render = |a: &mut App, title: &str| draw(a, title, &info, data);
        let resized = |a: &mut App, title: &str, width: i32, height: i32| {
            let mut size = info;
            size.bmiHeader.biWidth = width;
            size.bmiHeader.biHeight = height;
            let mut bits = null_mut();
            let surface = CreateDIBSection(dc, &size, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!bits.is_null());
            let previous = SelectObject(dc, surface);
            draw(a, title, &size, bits);
            SelectObject(dc, previous);
            DeleteObject(surface);
            for &([x, y, w, h], action) in &a.zones {
                assert!(
                    x >= -0.01
                        && y >= -0.01
                        && w > 0.
                        && h > 0.
                        && x + w <= a.layout.width + 0.01
                        && y + h <= a.layout.height + 0.01,
                    "{title} {action:?} outside window at {x},{y} {w}x{h}"
                );
            }
        };
        // Optional isolated, off-screen render benchmark. No live sensors or fan writes.
        if std::env::var_os("RFLOW_PAINT_BENCH").is_some() {
            assert!(output.is_some());
            for tab in [Tab::Live, Tab::Curves] {
                a.hub.tab = tab;
                for _ in 0..10 {
                    Canvas::render(dc, w, h, a.layout, |c| view::draw(&mut a, c));
                }
                let start = Instant::now();
                for _ in 0..250 {
                    Canvas::render(dc, w, h, a.layout, |c| view::draw(&mut a, c));
                }
                GdiFlush();
                eprintln!(
                    "{tab:?}: {:.3} ms/frame",
                    start.elapsed().as_secs_f64() * 4.
                );
            }
            SelectObject(dc, old);
            DeleteObject(bmp);
            DeleteDC(dc);
            ReleaseDC(null_mut(), desktop);
            GdiplusShutdown(token);
            return;
        }
        let title_pixels = || {
            GdiFlush();
            let pixels = std::slice::from_raw_parts(data.cast::<u32>(), (w * h) as usize);
            pixels
                .chunks_exact(w as usize)
                .rev()
                .take(72)
                .flat_map(|row| row[26..300].iter().copied())
                .collect::<Vec<_>>()
        };
        // Exercise integer client coordinates, including pillarboxing and the
        // change from side-by-side to stacked settings, without live hardware.
        for (width, height) in [
            (480, 380),
            (512, 960),
            (800, 800),
            (800, 801),
            (1440, 810),
            (2130, 510),
            (510, 1440),
        ] {
            let mut test = App::new();
            test.action(Action::Smoothing(true));
            resized(
                &mut test,
                &format!("sliders-{width}-{height}"),
                width,
                height,
            );
            let l = test.layout;
            let pixel = |[x, y]: Pos| {
                l.pointer(
                    (x * l.scale + l.origin[0]).round(),
                    (y * l.scale + l.origin[1]).round(),
                )
            };
            let [t, d] = test.curve().points[5].map(f32::from);
            assert_eq!(
                test.press(pixel(l.xy(t, d, test.minimum()))),
                Action::Point(5)
            );
            test.motion(pixel(l.xy(85., 95., test.minimum())));
            assert_eq!(test.curve().points[5], [85, 95]);
            for (i, (lo, hi)) in rflow::LIMITS.into_iter().enumerate() {
                let [x, y, w] = l.slider(i);
                assert_eq!(test.press(pixel([x, y])), Action::Slider(i));
                assert_eq!(test.curve().response[i], lo);
                test.motion(pixel([x + w, y]));
                assert_eq!(test.curve().response[i], hi);
            }
            test.resize(width as u32 + 10, height as u32);
            assert_eq!(test.drag, Action::Nothing);
            assert!(test.zones.is_empty());
            assert!(!test.active());
        }
        resized(&mut a, "tall-home", 680, 1000);
        render(&mut a, "home");
        let brand = title_pixels();
        assert!(brand.iter().any(|&p| p & 0x00ffffff == 0x97efbc));
        assert!(brand.iter().any(|&p| p & 0x00ffffff == 0xf1f3fc));
        assert_eq!(
            a.hit([630., 102.]),
            Action::Guide(crate::guide::Command::Open)
        );
        assert_eq!(a.hit([272., 102.]), Action::Nothing);
        assert_eq!(a.hit([360., 102.]), Action::Go(Nav::Tab(Tab::Live)));
        a.action(a.hit([360., 102.]));
        resized(&mut a, "tall-live", 680, 1000);
        resized(&mut a, "wide-live", 1520, 780);
        render(&mut a, "live");
        assert!(
            title_pixels() == brand,
            "Navigation changed the RFlow title"
        );
        a.hub.live.risks.usb = Some(
            "NZXT Kraken X53–X73 on USB · Pump 2800 RPM · Motherboard fans are read-only.".into(),
        );
        render(&mut a, "usb");
        a.hub.live.risks.usb = None;
        let original = a.profiles;
        // The version label opens the panel without contacting GitHub.
        assert_eq!(a.hit([913., 102.]), Action::CheckUpdates);
        assert_eq!(a.hit([963., 52.]), Action::Updates);
        a.action(a.hit([963., 52.]));
        assert!(a.modal == Modal::Updates && !a.updates.busy());
        resized(&mut a, "tall-updates", 680, 1000);
        render(&mut a, "updates");
        assert_eq!(a.hit([697., 450.]), Action::CheckUpdates);
        assert_eq!(a.hit([369., 36.]), Action::Cancel);
        assert_eq!(a.hit([308., 450.]), Action::Cancel);
        // All update states are fixtures. Never download, install or launch
        // a binary from this off-screen navigation test.
        let admin = std::mem::replace(&mut a.machine.admin, false);
        a.updates.offer_for_test();
        render(&mut a, "update-available");
        assert_eq!(a.hit([697., 450.]), Action::InstallUpdate);
        assert_eq!(a.hit([550., 450.]), Action::OpenRelease);
        a.updates.fail_for_test();
        render(&mut a, "update-retry");
        assert_eq!(a.hit([697., 450.]), Action::InstallUpdate);
        assert_eq!(a.hit([550., 450.]), Action::OpenRelease);
        assert_eq!(a.hit([398., 450.]), Action::CheckUpdates);
        a.updates = Default::default();
        a.updates.offer_for_test();
        a.profiles.selected = (original.selected + 1) % rflow::CHANNELS.len();
        render(&mut a, "update-unsaved");
        assert_eq!(a.hit([697., 450.]), Action::Nothing);
        a.profiles = original;
        a.startup.mode = crate::startup::Mode::Cpu;
        render(&mut a, "update-startup");
        assert_eq!(a.hit([697., 450.]), Action::InstallUpdate);
        assert_eq!(a.hit([550., 450.]), Action::OpenRelease);
        a.machine.admin = true;
        render(&mut a, "update-elevated");
        assert_eq!(a.hit([697., 450.]), Action::InstallUpdate);
        assert_eq!(a.hit([550., 450.]), Action::Nothing);
        a.updates.installed_for_test();
        render(&mut a, "update-signin");
        assert_eq!(a.hit([697., 450.]), Action::RestartUpdated);
        assert!(!a.resumable());
        a.startup.mode = crate::startup::Mode::Off;
        a.machine.admin = false;
        render(&mut a, "update-installed");
        assert_eq!(a.hit([697., 450.]), Action::RestartUpdated);
        assert_eq!(a.hit([550., 450.]), Action::Nothing);
        a.action(a.hit([308., 450.]));
        assert!(a.modal == Modal::None && !a.updates.busy());
        assert!(!a.updates.reopening);
        render(&mut a, "update-later");
        assert_eq!(a.hit([913., 102.]), Action::Updates);
        a.machine.admin = admin;
        a.updates = Default::default();
        assert_eq!(a.profiles, original);
        render(&mut a, "live");
        let open = a.hit([630., 102.]);
        assert_eq!(open, Action::Guide(crate::guide::Command::Open));
        a.action(open);
        use crate::access::{Origin, Probe, Request};
        assert_eq!(a.access.page, Some(Origin::Guide));
        let original_machine = std::mem::take(&mut a.machine);
        a.machine.cpu = original_machine.cpu.clone();
        a.machine.board = original_machine.board.clone();
        a.machine.installed = true;
        for (name, probe, admin, request) in [
            ("access-missing", Probe::Missing, false, Request::Elevate),
            ("access-install", Probe::Missing, true, Request::Install),
            (
                "access-unavailable",
                Probe::Installed,
                true,
                Request::Recheck,
            ),
            ("access-ready", Probe::Ready, true, Request::Recheck),
            ("access-elevate", Probe::Installed, false, Request::Elevate),
        ] {
            a.machine.admin = admin;
            a.machine.probe = probe;
            a.machine.driver = if probe == Probe::Missing {
                String::new()
            } else {
                "2.2.0.0".into()
            };
            a.hub.live.gpu_only = a.machine.limited();
            render(&mut a, name);
            assert_eq!(a.hit([280., 540.]), Action::Access(request));
            assert_eq!(
                a.hit([788., 694.]),
                Action::Guide(crate::guide::Command::Next)
            );
        }
        a.machine = original_machine;
        a.hub.live.gpu_only = false;
        a.action(a.hit([788., 694.]));
        assert!(a.access.page.is_none() && !a.access.busy());
        use crate::guide::{Command, FINAL_STEP};
        for i in 0..=FINAL_STEP {
            assert!(a.modal == Modal::Guide);
            assert_eq!(a.guide.step, i);
            render(&mut a, &format!("guide{i}"));
            assert!(
                title_pixels() == brand,
                "Guide step {i} changed the RFlow title"
            );
            assert!(
                a.zones
                    .iter()
                    .all(|(_, action)| matches!(action, Action::Guide(_)))
            );
            if i < 2 {
                assert_eq!(a.hit([788., 694.]), Action::Nothing);
                // Choose unsure on both questions.
                a.action(a.hit([411., 478.]));
                render(&mut a, &format!("guide{i}-picked"));
            } else if i == 2 {
                assert_eq!(a.guide.selection(), Some(1));
                assert_eq!(a.hit([411., 360.]), Action::Guide(Command::Pick(1)));
                assert_eq!(a.hit([788., 694.]), Action::Guide(Command::Next));
            } else {
                assert!(
                    a.zones
                        .iter()
                        .all(|(_, action)| !matches!(action, Action::Guide(Command::Pick(_))))
                );
                assert_eq!(a.hit([411., 250.]), Action::Nothing);
                assert_eq!(a.hit([788., 694.]), Action::Guide(Command::Next));
                render(&mut a, "guide-summary");
            }
            a.action(a.hit([788., 694.]));
        }
        assert!(a.modal == Modal::None);
        assert_eq!(a.hub.tab, Tab::Curves);
        assert_eq!(original, a.profiles);
        assert!(a.link.is_none());
        a.action(Action::Go(Nav::Tab(Tab::Live)));
        a.action(open);
        assert_eq!(a.guide.selection(), Some(2));
        a.action(Action::Cancel);
        a.guide = Default::default();
        a.action(Action::Go(Nav::Tab(Tab::Live)));
        a.hub.live.gpu_only = true;
        render(&mut a, "limited");
        assert_eq!(a.hit([817., 157.]), Action::Access(Request::Show));
        a.action(a.hit([817., 157.]));
        assert_eq!(a.access.page, Some(Origin::Live));
        render(&mut a, "access-live");
        a.action(a.hit([788., 694.]));
        assert!(a.modal == Modal::None);
        a.hub.live.gpu_only = false;
        render(&mut a, "live");
        assert_eq!(a.hit([140., 413.]), Action::Nothing);
        assert!(!a.turn_page(false));
        assert_eq!(a.hit([991., 212.]), Action::Go(Nav::LivePage(1, 1)));
        assert!(a.turn_page(true));
        render(&mut a, "temperatures-page2");
        assert_eq!(a.hub.pages, [0, 1]);
        assert!(a.turn_page(false));
        render(&mut a, "live");
        assert_eq!(a.hub.pages, [0, 0]);
        let act = a.hit([170., 102.]);
        assert_eq!(act, Action::Go(Nav::Tab(Tab::Curves)));
        a.action(act);
        render(&mut a, "curves");
        assert!(!a.turn_page(true));
        assert_eq!(a.hit([900., 158.]), Action::Connect);
        assert_eq!(a.hit([80., 709.]), Action::Startup);
        assert!(a.latest.is_none());
        assert_eq!(a.hit([911., 205.]), Action::Smoothing(true));
        assert_eq!(a.hit([724., 442.]), Action::Preset(0));
        assert_eq!(a.hit([724., 514.]), Action::Preset(1));
        assert_eq!(a.hit([724., 586.]), Action::Preset(2));
        assert!(
            !a.zones
                .iter()
                .any(|(_, act)| matches!(act, Action::Slider(_)))
        );
        a.action(a.hit([911., 205.]));
        render(&mut a, "smoothing");
        assert_eq!(a.hit([724., 293.]), Action::Slider(0));
        assert_eq!(a.hit([723., 590.]), Action::Nothing);
        for i in 0..4 {
            let action = a.hit([705., 262. + 76. * i as f32]);
            assert_eq!(action, Action::Info(i));
            a.action(action);
            render(&mut a, &format!("help-{i}"));
            assert_eq!(a.selected, action);
            a.action(action);
        }
        let [x, y] = a.layout.xy(87., 100., a.minimum());
        assert_eq!(a.hit([x, y]), Action::Point(5));
        assert!(
            !a.zones
                .iter()
                .any(|(_, act)| matches!(act, Action::Preset(_) | Action::Confirm | Action::Arm))
        );
        a.focus_next();
        render(&mut a, "point");
        a.selected = Action::Nothing;
        render(&mut a, "presets");
        assert_eq!(a.hit([136., 158.]), Action::Pick);
        a.action(Action::Pick);
        render(&mut a, "profiles");
        assert_eq!(a.hit([133., 204.]), Action::Channel(0));
        a.action(Action::Cancel);
        a.modal = Modal::Devices;
        render(&mut a, "scanning");
        assert_eq!(a.hit([198., 622.]), Action::Cancel);
        a.action(Action::Cancel);
        render(&mut a, "curves");
        assert!(!a.active());
        // The off-screen screenshot run also exercises the connected editor
        // using only a disposable test worker.
        if output.is_some() {
            let mock = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/mock.exe");
            a.modal = Modal::Guide;
            a.guide.open();
            for cmd in [
                Command::Pick(0),
                Command::Next,
                Command::Pick(2),
                Command::Next,
            ] {
                a.setup_action(cmd, || mock.clone());
                if cmd == Command::Pick(2) {
                    resized(&mut a, "tall-setup-fans", 680, 1000);
                    resized(&mut a, "wide-setup-fans", 1520, 780);
                    render(&mut a, "setup-fans");
                    assert_eq!(a.hit([106., 586.]), Action::Guide(Command::ToggleCase));
                    a.action(a.hit([106., 586.]));
                    assert!(!a.guide.include_case);
                    a.action(Action::Guide(Command::ToggleCase));
                    assert!(a.guide.include_case);
                }
            }
            render(&mut a, "setup-presets");
            a.setup_action(Command::Next, || mock.clone());
            render(&mut a, "setup-scanning");
            let start = Instant::now();
            while !a.guide.review.ready() {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(20));
                a.tick();
            }
            resized(&mut a, "tall-setup-review", 680, 1000);
            render(&mut a, "setup-review");
            assert_eq!(a.hit([788., 694.]), Action::Nothing);
            assert_eq!(a.hit([188., 516.]), Action::Guide(Command::Verify));
            a.action(a.hit([188., 516.]));
            render(&mut a, "setup-verified");
            assert_eq!(a.hit([788., 694.]), Action::Guide(Command::Enable));
            a.hub.live.likely_pump = Some("CPU_FAN".into());
            assert!(a.refresh());
            render(&mut a, "setup-blocked");
            assert_eq!(a.hit([758., 496.]), Action::Guide(Command::Rescan));
            assert_eq!(a.hit([788., 694.]), Action::Guide(Command::Next));
            assert!(a.hub.live.risks.contains("CPU_FAN"));
            // The following tests simulate a different PC with a known CPU fan.
            // A real session keeps the pump veto even after closing the guide.
            a.hub.live.risks = Default::default();
            a.hub.live.likely_pump = Some("CPU_OPT".into());
            a.action(Action::Cancel);
            assert!(!a.active() && a.link.is_none());
            a.guide = Default::default();
            a.start_scan(mock.clone());
            let start = Instant::now();
            while !a.scan.as_ref().unwrap().ready {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(10));
                a.tick();
            }
            render(&mut a, "choose-fan");
            assert!(a.fan.is_none() && a.link.is_none());
            assert_eq!(a.hit([230., 280.]), Action::Fan(0));
            a.action(a.hit([230., 280.]));
            render(&mut a, "fan-selected");
            assert!(a.link.is_none());
            a.action(Action::Monitor);
            assert!(a.link.is_some() && !a.active());
            render(&mut a, "waiting");
            assert!(a.latest.is_none());
            let start = Instant::now();
            while a.link.as_ref().unwrap().reads < crate::worker::READS {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(20));
                assert!(a.refresh());
            }
            assert_eq!(a.rpm, 900);
            assert_eq!(a.latest.unwrap().raw, 53.);
            render(&mut a, "readings");
            assert_eq!(a.hit([911., 205.]), Action::Smoothing(true));
            a.action(a.hit([911., 205.]));
            render(&mut a, "connected-smoothing");
            assert_eq!(a.hit([724., 293.]), Action::Slider(0));
            a.action(a.hit([743., 205.]));
            assert!(!a.smoothing && !a.active());
            a.action(Action::Disconnect);
            render(&mut a, "disconnected");
            a.start_scan(mock);
            let start = Instant::now();
            while !a.scan.as_ref().unwrap().ready {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(10));
                a.tick();
            }
            for n in [0, 2, 3, 4] {
                a.action(Action::Fan(n));
            }
            resized(&mut a, "tall-group-picker", 680, 1000);
            render(&mut a, "group-picker");
            assert_eq!(a.hit([707., 370.]), Action::Source(2, true));
            a.action(a.hit([707., 370.]));
            render(&mut a, "source-picker");
            assert!(a.groups.sources.hotter(2) && !a.groups.sources.hotter(0));
            assert_eq!(a.hit([710., 420.]), Action::Nothing);
            assert_eq!(a.hit([811., 418.]), Action::GroupMenu(3));
            a.action(Action::GroupMenu(3));
            render(&mut a, "group-choice");
            a.action(Action::Assign(1));
            a.action(Action::Monitor);
            let start = Instant::now();
            while a.link.as_ref().unwrap().reads < crate::worker::READS {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(20));
                a.tick()
            }
            assert_eq!(a.groups.controllers[0].reading.raw, 53.);
            assert_eq!(a.groups.controllers[2].reading.raw, 79.);
            assert_eq!(a.groups.controllers[1].reading.raw, 67.);
            a.action(Action::Focus(1));
            render(&mut a, "source-preview");
            a.action(Action::Focus(2));
            render(&mut a, "group-editor");
            assert_eq!(a.hit([638., 160.]), Action::Focus(3));
            assert_eq!(a.hit([857., 401.]), Action::Focus(0));
            assert_eq!(a.hit([630., 102.]), Action::Nothing);
            assert_eq!(a.rpm, 2850);
            a.action(Action::Confirm);
            assert!(a.modal == Modal::Arm);
            resized(&mut a, "tall-group-confirm", 680, 1000);
            render(&mut a, "group-confirm");
            a.action(Action::Arm);
            while a
                .link
                .as_ref()
                .unwrap()
                .targets
                .iter()
                .any(|t| t.sample.applied == 0)
            {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(20));
                a.tick()
            }
            resized(&mut a, "tall-group-startup", 680, 1000);
            resized(&mut a, "wide-group-startup", 1520, 780);
            render(&mut a, "group-startup");
            assert!(
                title_pixels() == brand,
                "Active control changed the RFlow title"
            );
            assert_eq!(a.hit([583., 710.]), Action::Calibrate);
            a.action(Action::Calibrate);
            resized(&mut a, "tall-calibrate-review", 680, 1000);
            render(&mut a, "calibrate-review");
            assert_eq!(a.test_mask, 3);
            a.action(Action::Include(2));
            assert_eq!(a.test_mask, 3);
            a.action(Action::Include(1));
            assert_eq!(a.test_mask, 1);
            {
                let cpu = &mut a.link.as_mut().unwrap().targets[0];
                cpu.sample.cal.stage = crate::worker::calibration::Stage::Done;
                cpu.sample.cal.limit = Some(crate::worker::calibration::Limit {
                    tested: 25,
                    rpm: 515,
                    reference: 850,
                });
            }
            a.testing = true;
            render(&mut a, "calibrate-results");
            assert!(a.test_finished());
            a.link.as_mut().unwrap().targets[0].sample.cal = Default::default();
            a.action(Action::Cancel);
            render(&mut a, "group-back");
            assert_eq!(a.hit([912., 40.]), Action::Disconnect);
            assert_eq!(a.hit([763., 52.]), Action::Updates);
            assert!(a.can_edit());
            a.action(Action::Smoothing(true));
            a.action(Action::Slider(1));
            a.drag_to([860., 0.]);
            resized(&mut a, "tall-group-live-edit", 680, 1000);
            resized(&mut a, "wide-group-live-edit", 1520, 780);
            render(&mut a, "group-live-edit");
            assert_eq!(a.hit([897., 704.]), Action::Save);
            a.action(Action::Revert);
            a.action(Action::Smoothing(false));
            a.action(Action::Updates);
            a.updates.offer_for_test();
            render(&mut a, "update-manual");
            assert_eq!(a.hit([912., 40.]), Action::Disconnect);
            assert_eq!(a.hit([360., 102.]), Action::Cancel);
            assert_eq!(a.hit([720., 450.]), Action::InstallUpdate);
            a.action(a.hit([273., 450.]));
            assert!(a.active() && !a.updates.installing());
            a.updates = Default::default();
            render(&mut a, "group-after-cancel");
            assert_eq!(a.hit([80., 707.]), Action::Startup);
            a.action(Action::Disconnect);
            render(&mut a, "group-stopped");
            assert!(a.link.is_none() && a.latest.is_none());
            a.modal = Modal::Devices;
            a.scan = Some(crate::link::Scan::fixture("--saved-sources"));
            let start = Instant::now();
            while !a.scan.as_ref().unwrap().ready {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(10));
                a.tick();
            }
            for n in [0, 2, 3] {
                a.action(Action::Fan(n));
            }
            render(&mut a, "intake-cpu");
            a.action(a.hit([700., 421.]));
            render(&mut a, "intake-sources");
            assert_eq!(a.groups.picks, [(0, 0), (2, 2), (3, 2)]);
            assert!(a.groups.sources.hotter(2) && !a.groups.sources.hotter(0));
            a.action(a.hit([581., 370.]));
            assert!(!a.groups.sources.hotter(2));
            a.action(Action::Cancel);
            render(&mut a, "after-picker");
            assert_eq!(a.hit([911., 205.]), Action::Smoothing(true));
            assert!(crate::startup::retry(&mut a, crate::worker::HEARTBEAT));
            resized(&mut a, "tall-retry", 680, 1000);
            render(&mut a, "retry");
            assert_eq!(a.hit([903., 35.]), Action::Disconnect);
            assert_eq!(a.hit([899., 119.]), Action::Nothing);
            a.action(Action::Disconnect);
            assert!(!a.startup.retry_pending());
            render(&mut a, "retry-canceled");
        }
        assert_eq!(a.hit([500., 36.]), Action::Nothing);
        assert_eq!(
            a.zones
                .iter()
                .filter(|(_, act)| matches!(act, Action::Go(Nav::Tab(_))))
                .count(),
            2
        );
        assert!(!a.active());
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        ReleaseDC(null_mut(), desktop);
        GdiplusShutdown(token);
    }
}
