use super::*;
use crate::layout::Layout;

const CLASS: *const u16 = w!("RFlowResizeTest");

// Use the production procedure for sizing and pointer input only. DefWindowProc
// handles creation and destruction so there is no timer, tray icon or WM_QUIT.
unsafe extern "system" fn resize_only(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_GETMINMAXINFO | WM_SIZE | WM_DPICHANGED | WM_LBUTTONDOWN | WM_CAPTURECHANGED => {
                window(hwnd, msg, wp, lp)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

struct HiddenWindow(HWND, HINSTANCE);

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        unsafe {
            if !self.0.is_null() {
                DestroyWindow(self.0);
            }
            UnregisterClassW(CLASS, self.1);
        }
    }
}

#[test]
fn hidden_window_resizes_and_releases_drag_capture() {
    // Keep APP, mouse capture and DPI awareness on a dedicated UI thread.
    std::thread::spawn(|| unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            hInstance: instance,
            lpfnWndProc: Some(resize_only),
            lpszClassName: CLASS,
            ..Default::default()
        };
        assert_ne!(RegisterClassExW(&class), 0);
        let hwnd = CreateWindowExW(
            0,
            CLASS,
            CLASS,
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            1000,
            700,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        let _window = HiddenWindow(hwnd, instance);
        assert!(!hwnd.is_null());
        assert_eq!(IsWindowVisible(hwnd), 0);

        let mut info = MINMAXINFO::default();
        SendMessageW(hwnd, WM_GETMINMAXINFO, 0, (&raw mut info) as LPARAM);
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        assert_ne!(
            GetMonitorInfoW(
                MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                &mut monitor
            ),
            0
        );
        let min = info.ptMinTrackSize;
        assert_eq!(
            (min.x, min.y),
            window_size(monitor.rcWork, GetDpiForWindow(hwnd), true)
        );

        // A wide client exercises both the nonzero origin and fractional scale.
        SendMessageW(hwnd, WM_SIZE, SIZE_MAXIMIZED as WPARAM, 2400 | (600 << 16));
        let layout = Layout::new(2400, 600);
        APP.with_borrow_mut(|app| {
            assert_eq!(app.layout, layout);
            app.zones.push(([180., 220., 20., 20.], Action::Point(1)));
        });
        let x = (layout.origin[0] + 190. * layout.scale).round() as LPARAM;
        let y = (layout.origin[1] + 230. * layout.scale).round() as LPARAM;
        SendMessageW(hwnd, WM_LBUTTONDOWN, 0, x | (y << 16));
        APP.with_borrow(|app| assert_eq!(app.drag, Action::Point(1)));
        assert_eq!(GetCapture(), hwnd);

        // SetWindowPos should deliver a real WM_SIZE with the new client area.
        let suggested = RECT {
            left: 0,
            top: 0,
            right: min.x + 32,
            bottom: min.y.max(min.x) + 240,
        };
        SendMessageW(
            hwnd,
            WM_DPICHANGED,
            144 | (144 << 16),
            (&raw const suggested) as LPARAM,
        );
        let mut outer = RECT::default();
        let mut client = RECT::default();
        assert_ne!(GetWindowRect(hwnd, &mut outer), 0);
        assert_ne!(GetClientRect(hwnd, &mut client), 0);
        assert_eq!(
            (outer.right, outer.bottom),
            (suggested.right, suggested.bottom)
        );
        assert_eq!(IsWindowVisible(hwnd), 0);
        assert!(GetCapture().is_null());
        APP.with_borrow(|app| {
            assert_eq!(
                app.layout,
                Layout::new(client.right as u32, client.bottom as u32)
            );
            assert!(app.layout.stacked);
            assert_eq!(app.drag, Action::Nothing);
            assert!(app.zones.is_empty());
        });
    })
    .join()
    .unwrap();
}
