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
        a.machine = machine();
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
        render(&mut a, "live");
        if output.is_some() {
            a.action(a.hit([140., 209.]));
            assert!(a.hub.detail.is_some());
            render(&mut a, "detail");
            a.action(Action::Cancel);
        }
        for (x, tab, name) in [
            (350., Tab::Curves, "curves"),
            (456., Tab::Sessions, "sessions"),
            (566., Tab::Compare, "compare"),
        ] {
            let act = a.hit([x, 35.]);
            assert_eq!(act, Action::Go(Nav::Tab(tab)));
            if tab == Tab::Sessions {
                a.hub.tab = tab;
            } else {
                a.action(act)
            }
            render(&mut a, name);
            assert!(!a.active());
            if tab == Tab::Curves {
                assert_eq!(a.hit([900., 90.]), Action::Connect);
                assert_eq!(a.hit([520., 90.]), Action::Startup);
            }
        }
        if output.is_some() {
            a.action(a.hit([140., 215.]));
            assert_eq!(a.hub.picker, Some((0, 0)));
            render(&mut a, "picker");
        }
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        ReleaseDC(null_mut(), desktop);
        GdiplusShutdown(token);
    }
}
