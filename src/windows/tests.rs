use super::*;
use crate::hub::{Nav, Tab};
use std::{
    path::Path,
    time::{Duration, Instant},
};

#[test]
fn dashboard_navigation_and_replay() {
    let mut a = App::new();
    let output = std::env::var_os("RFLOW_TEST_LOGS");
    if let Some(dir) = &output {
        let mut files = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "csv"))
            .collect::<Vec<_>>();
        files.sort();
        a.hub.init_for_test(Path::new(dir));
        a.hub.drop_file(files[0].clone());
        a.hub.drop_file(files[1].clone());
        let now = Instant::now();
        while a.hub.reading() {
            assert!(now.elapsed() < Duration::from_secs(5));
            a.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        a.machine.cpu = "AMD Ryzen 7 7800X3D 8-Core Processor".into();
        a.machine.board = "X870 AORUS ELITE WIFI7 ICE".into();
        a.machine.admin = true;
        a.machine.installed = true;
        a.machine.driver = "2.2.0.0".into();
        a.machine.probe = crate::access::Probe::Ready;
        for (i, key) in ["A", "B"].iter().enumerate() {
            let log = a.hub.logs[i].as_ref().expect(&a.hub.message);
            let fan = a.hub.signal(0, i).unwrap();
            eprintln!(
                "{key} {} samples, {} bursts, {} peak, {}",
                log.samples, fan.bursts, fan.max, log.hint
            );
        }
        let log = a.hub.logs[0].as_ref().unwrap();
        let l = &mut a.hub.live;
        l.hint = log.hint.clone();
        if let Some(name) = log
            .hint
            .strip_prefix("Likely pump on ")
            .and_then(|s| s.split_once("   ·"))
        {
            l.likely_pump = Some(name.0.to_owned());
        }
        l.names = log.signals.iter().map(|s| s.name.clone()).collect();
        for j in (0..240).step_by(2) {
            l.history.push_back(
                log.signals
                    .iter()
                    .map(|s| {
                        s.bins
                            .get(j)
                            .map(|b| b.last as f64)
                            .filter(|v| v.is_finite())
                    })
                    .collect(),
            );
        }
        a.hub.tab = Tab::Live;
    } else {
        a.hub.live.names = (0..10).map(|id| format!("Sensor{id}_C")).collect();
        a.hub.live.names.push("FAN1_RPM".into());
        a.hub.live.history.push_back(vec![Some(55.); 11]);
    }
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
        let render = |a: &mut App, title: &str| {
            Canvas::render(dc, w, h, 1., |c| view::draw(a, c));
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
        // Optional isolated, off-screen render benchmark. No live sensors or fan writes.
        if std::env::var_os("RFLOW_PAINT_BENCH").is_some() {
            assert!(output.is_some());
            for tab in [Tab::Live, Tab::Curves] {
                a.hub.tab = tab;
                for _ in 0..10 {
                    Canvas::render(dc, w, h, 1., |c| view::draw(&mut a, c));
                }
                let start = Instant::now();
                for _ in 0..250 {
                    Canvas::render(dc, w, h, 1., |c| view::draw(&mut a, c));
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
        render(&mut a, "live");
        let original = a.profiles;
        // The version label opens the panel without contacting GitHub.
        assert_eq!(a.hit([913., 713.]), Action::CheckUpdates);
        assert_eq!(a.hit([788., 713.]), Action::Updates);
        a.action(a.hit([788., 713.]));
        assert!(a.modal == Modal::Updates && !a.updates.busy());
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
        a.hub.live.pending = true;
        render(&mut a, "update-recording");
        assert_eq!(a.hit([697., 450.]), Action::Nothing);
        a.hub.live.pending = false;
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
        assert_eq!(a.hit([697., 450.]), Action::Nothing);
        a.startup.mode = crate::startup::Mode::Off;
        a.machine.admin = false;
        render(&mut a, "update-installed");
        assert_eq!(a.hit([697., 450.]), Action::RestartUpdated);
        assert_eq!(a.hit([550., 450.]), Action::Nothing);
        a.action(a.hit([308., 450.]));
        assert!(a.modal == Modal::None && !a.updates.busy());
        assert!(!a.updates.reopening);
        render(&mut a, "update-later");
        assert_eq!(a.hit([913., 713.]), Action::Updates);
        a.machine.admin = admin;
        a.updates = Default::default();
        assert_eq!(a.profiles, original);
        render(&mut a, "live");
        let open = a.hit([830., 119.]);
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
                a.zones
                    .iter()
                    .all(|(_, action)| matches!(action, Action::Guide(_)))
            );
            if i < FINAL_STEP {
                assert_eq!(a.hit([788., 694.]), Action::Nothing);
                // Third choice on each question opens curves with both answers unsure.
                a.action(a.hit([411., 478.]));
                render(&mut a, &format!("guide{i}-picked"));
            } else {
                assert!(
                    a.zones
                        .iter()
                        .all(|(_, action)| !matches!(action, Action::Guide(Command::Pick(_))))
                );
                assert_eq!(a.hit([411., 250.]), Action::Nothing);
                assert_eq!(a.hit([788., 694.]), Action::Guide(Command::Next));
                assert_eq!(a.guide.destination(false), Tab::Curves);
                render(&mut a, "guide-curves");
                // Go back and choose Overview. Keep the two cooling answers.
                for _ in 0..FINAL_STEP {
                    a.action(Action::Guide(Command::Back));
                }
                a.action(Action::Guide(Command::Pick(3)));
                for _ in 0..FINAL_STEP {
                    a.action(Action::Guide(Command::Next));
                }
                render(&mut a, "guide-summary");
            }
            a.action(a.hit([788., 694.]));
        }
        assert!(a.modal == Modal::None);
        assert_eq!(a.hub.tab, Tab::Live);
        assert_eq!(original, a.profiles);
        assert!(a.link.is_none() && !a.hub.live.busy());
        a.action(open);
        assert_eq!(a.guide.selection(), Some(3));
        a.action(Action::Cancel);
        a.guide = Default::default();
        a.hub.live.gpu_only = true;
        render(&mut a, "limited");
        assert_eq!(a.hit([673., 120.]), Action::Access(Request::Show));
        a.action(a.hit([673., 120.]));
        assert_eq!(a.access.page, Some(Origin::Live));
        render(&mut a, "access-live");
        a.action(a.hit([788., 694.]));
        assert!(a.modal == Modal::None);
        a.hub.live.gpu_only = false;
        render(&mut a, "live");
        if !a.hub.live.history.is_empty() {
            a.action(a.hit([140., 413.]));
            assert!(a.hub.detail.is_some());
            render(&mut a, "detail");
            a.action(Action::Cancel);
            render(&mut a, "live");
            assert_eq!(
                a.hit([224., 355.]),
                Action::Go(Nav::Group(crate::logs::Unit::Celsius))
            );
            a.action(a.hit([224., 355.]));
            render(&mut a, "temperatures");
            assert!(!a.turn_page(false));
            if a.hub.live.count(crate::logs::Unit::Celsius) > crate::hub::LIVE_ROWS {
                assert_eq!(a.hit([972., 355.]), Action::Go(Nav::LivePage(1)));
                assert!(a.turn_page(true));
                render(&mut a, "temperatures-page2");
                assert_eq!(a.hub.live_page, 1);
                assert!(a.turn_page(false));
                render(&mut a, "temperatures");
                assert_eq!(a.hub.live_page, 0);
            }
        }
        let act = a.hit([370., 36.]);
        assert_eq!(act, Action::Go(Nav::Tab(Tab::Curves)));
        a.action(act);
        render(&mut a, "curves");
        assert!(!a.turn_page(true));
        assert_eq!(a.hit([900., 121.]), Action::Connect);
        assert_eq!(a.hit([80., 709.]), Action::Startup);
        assert!(a.history.is_empty());
        assert_eq!(a.hit([911., 205.]), Action::Nothing);
        assert_eq!(a.hit([724., 293.]), Action::Slider(0));
        assert_eq!(a.hit([723., 590.]), Action::Nothing);
        assert!(
            !a.zones.iter().any(|(_, act)| matches!(
                act,
                Action::Smoothing(_) | Action::Confirm | Action::Arm
            ))
        );
        a.focus_next();
        render(&mut a, "point");
        a.selected = Action::Nothing;
        render(&mut a, "smoothing");
        assert_eq!(a.hit([284., 120.]), Action::Pick);
        a.action(Action::Pick);
        render(&mut a, "profiles");
        assert_eq!(a.hit([248., 168.]), Action::Channel(0));
        a.action(Action::Cancel);
        a.modal = Modal::Setup;
        render(&mut a, "setup");
        assert_eq!(a.hit([280., 540.]), Action::Cancel);
        a.action(Action::Cancel);
        render(&mut a, "curves");
        assert!(!a.active());
        // The off-screen screenshot run also exercises the connected editor
        // using the test worker. Never call Scan or open a hardware device.
        if output.is_some() {
            let mock = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/mock.exe");
            a.link = Some(crate::link::Link::spawn(0, mock).unwrap());
            a.restart();
            render(&mut a, "waiting");
            assert!(a.history.is_empty());
            let start = Instant::now();
            while a.history.len() < 3 {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(20));
                assert!(a.refresh());
            }
            assert_eq!(a.rpm, 900);
            assert_eq!(a.history.back().unwrap().raw, 53.);
            render(&mut a, "readings");
            assert_eq!(a.hit([911., 205.]), Action::Smoothing(true));
            a.action(a.hit([911., 205.]));
            render(&mut a, "connected-smoothing");
            assert_eq!(a.hit([724., 293.]), Action::Slider(0));
            a.action(a.hit([743., 205.]));
            assert!(!a.smoothing && !a.active());
            a.action(Action::Disconnect);
            render(&mut a, "disconnected");
            assert!(a.link.is_none() && a.history.is_empty());
            assert_eq!(a.hit([911., 205.]), Action::Nothing);
        }
        assert_eq!(a.hit([500., 36.]), Action::Go(Nav::Tab(Tab::Sessions)));
        // Avoid opening the user's profile folder. The replay has its own file listing.
        a.hub.tab = Tab::Sessions;
        render(&mut a, "sessions");
        if output.is_some() {
            let act = a.hit([910., 695.]);
            assert_eq!(act, Action::Go(Nav::Tab(Tab::Compare)));
            a.action(act);
            render(&mut a, "compare");
            a.action(a.hit([148., 235.]));
            assert_eq!(a.hub.picker, Some((0, 0)));
            render(&mut a, "picker");
            a.action(a.hit([920., 114.]));
            assert_eq!(a.hub.picker, None);
            render(&mut a, "compare");
            a.action(a.hit([920., 114.]));
            assert_eq!(a.hub.tab, Tab::Sessions);
        }
        assert!(!a.active());
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        ReleaseDC(null_mut(), desktop);
        GdiplusShutdown(token);
    }
}
