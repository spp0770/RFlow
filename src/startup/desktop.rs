//! Ask the interactive desktop's Explorer to reopen a verified portable
//! update. A child of our elevated process would inherit its privileges.
//! https://devblogs.microsoft.com/oldnewthing/20131118-00/?p=2643
use ::windows::{
    Win32::{
        System::{
            Com::{
                CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
                CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, IServiceProvider,
            },
            Variant::VARIANT,
        },
        UI::Shell::{
            CSIDL_DESKTOP, IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows,
            SID_STopLevelBrowser, SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows,
        },
    },
    core::{BSTR, Interface},
};
use std::path::Path;

const FAILED: &str = "Update installed. Please reopen RFlow from your desktop.";

// The caller authenticates and locks the installed image through dispatch.
// Never pass a command line, an alias or the old process's arguments.
pub(super) fn launch(path: &Path, hidden: bool) -> Result<(), &'static str> {
    let exe = path.to_str().ok_or(FAILED)?;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        || exe.contains(['\0', '"', '%'])
        || !super::sync::plain(path)
        || !path.is_file()
    {
        return Err(FAILED);
    }
    let dir = path.parent().and_then(Path::to_str).ok_or(FAILED)?;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
            .ok()
            .map_err(|_| FAILED)?;
        // All COM references drop inside dispatch, including on early errors.
        let result = dispatch(exe, dir, hidden);
        CoUninitialize();
        result.map_err(|_| FAILED)
    }
}

fn dispatch(exe: &str, dir: &str, hidden: bool) -> ::windows::core::Result<()> {
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let mut hwnd = 0;
        let desktop = windows.FindWindowSW(
            &VARIANT::from(CSIDL_DESKTOP as i32),
            &VARIANT::default(),
            SWC_DESKTOP,
            &mut hwnd,
            SWFO_NEEDDISPATCH,
        )?;
        let services: IServiceProvider = desktop.cast()?;
        let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser)?;
        let view = browser.QueryActiveShellView()?;
        let background: IDispatch = view.GetItemObject(SVGIO_BACKGROUND)?;
        let folder: IShellFolderViewDual = background.cast()?;
        let shell: IShellDispatch2 = folder.Application()?.cast()?;
        shell.ShellExecute(
            &BSTR::from(exe),
            &VARIANT::from(if hidden { "--tray" } else { "" }),
            &VARIANT::from(dir),
            &VARIANT::from("open"),
            &VARIANT::from(1i32),
        )
    }
}
