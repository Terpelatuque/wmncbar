use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, CloseHandle, GENERIC_READ, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Imaging::D2D::IWICImagingFactory2;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeMedianCut, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_BINARY, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::Shutdown::{
    ExitWindowsEx, LockWorkStation, EWX_LOGOFF, SHTDN_REASON_MAJOR_OTHER,
};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN,
};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ShellExecuteW, ABM_GETSTATE, ABM_SETSTATE, ABS_ALWAYSONTOP, ABS_AUTOHIDE,
    APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, GetSystemMetrics, GetWindow,
    GetWindowLongW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, RegisterShellHookWindow, SetForegroundWindow, SetTimer, SetWindowPos,
    ShowWindow, SystemParametersInfoW, GWL_EXSTYLE, GWL_STYLE, GW_OWNER, HWND_TOPMOST,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SPIF_SENDCHANGE,
    SPI_SETWORKAREA, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOW,
    SW_SHOWNA, SW_SHOWNORMAL, WS_CAPTION, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, WS_POPUP,
    WS_SYSMENU, WS_THICKFRAME,
};

use crate::appbar::{
    enumerate_monitors, position_all_bars, register_all_appbars, unregister_all_appbars,
};
use crate::desktop::{create_desktop_window, destroy_desktop_window};
use crate::state::{
    log_msg, AppState, IconBitmap, MonitorBar, ShellMode, StartIconStyle, TIMER_EXPLORER_REBIND_ID,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RUN_KEY_PATH: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const STARTUP_VAL_NAME: PCWSTR = w!("wnmcbar");
const APP_REG_PATH: PCWSTR = w!("Software\\wnmcbar");
const MODE_VAL_NAME: PCWSTR = w!("Mode");
const TOP_FLYOUTS_VAL_NAME: PCWSTR = w!("TopFlyouts");
const START_ICON_STYLE_VAL: PCWSTR = w!("StartIconPreset");
const START_ICON_PATH_VAL: PCWSTR = w!("StartIconPath");

pub fn is_explorer_running() -> bool {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return true;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = false;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case("explorer.exe") {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

fn read_app_dword(name: PCWSTR) -> Option<u32> {
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, APP_REG_PATH, 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let mut val: u32 = 0;
        let mut len: u32 = std::mem::size_of::<u32>() as u32;
        let mut rtype = REG_VALUE_TYPE(0);
        let ok = RegQueryValueExW(
            hkey,
            name,
            None,
            Some(&mut rtype),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut len),
        );
        let _ = RegCloseKey(hkey);
        if ok.is_ok() { Some(val) } else { None }
    }
}

fn write_app_dword(name: PCWSTR, val: u32) {
    unsafe {
        let mut hkey = Default::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            APP_REG_PATH,
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .is_ok()
        {
            let bytes = std::slice::from_raw_parts(
                &val as *const u32 as *const u8,
                std::mem::size_of::<u32>(),
            );
            let _ = RegSetValueExW(hkey, name, 0, REG_DWORD, Some(bytes));
            let _ = RegCloseKey(hkey);
        }
    }
}

fn read_app_string(name: PCWSTR) -> Option<String> {
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, APP_REG_PATH, 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let mut size = 0u32;
        let mut rtype = REG_VALUE_TYPE(0);
        let ok = RegQueryValueExW(hkey, name, None, Some(&mut rtype), None, Some(&mut size));
        if ok.is_err() || rtype != REG_SZ || size < 2 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (size as usize + 1) / 2];
        let ok2 = RegQueryValueExW(
            hkey,
            name,
            None,
            Some(&mut rtype),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        if ok2.is_err() {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

fn write_app_string(name: PCWSTR, val: &str) {
    unsafe {
        let mut hkey = Default::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            APP_REG_PATH,
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .is_ok()
        {
            let wide: Vec<u16> = val.encode_utf16().chain(Some(0)).collect();
            let bytes = std::slice::from_raw_parts(
                wide.as_ptr() as *const u8,
                wide.len() * std::mem::size_of::<u16>(),
            );
            let _ = RegSetValueExW(hkey, name, 0, REG_SZ, Some(bytes));
            let _ = RegCloseKey(hkey);
        }
    }
}

pub fn load_saved_shell_mode() -> ShellMode {
    match read_app_dword(MODE_VAL_NAME) {
        Some(0) | None => ShellMode::HideTaskbar,
        Some(1) => ShellMode::Companion,
        Some(2) => ShellMode::Shell,
        _ => ShellMode::HideTaskbar,
    }
}

pub fn save_shell_mode(mode: ShellMode) {
    let val = match mode {
        ShellMode::HideTaskbar => 0,
        ShellMode::Companion => 1,
        ShellMode::Shell => 2,
    };
    write_app_dword(MODE_VAL_NAME, val);
}

pub fn load_top_flyouts() -> bool {
    read_app_dword(TOP_FLYOUTS_VAL_NAME).map(|v| v != 0).unwrap_or(true)
}

pub fn save_top_flyouts(enabled: bool) {
    write_app_dword(TOP_FLYOUTS_VAL_NAME, if enabled { 1 } else { 0 });
    set_stuck_rects_edge(enabled);
}

// Updates StuckRects3 byte[12]: 0x01 = ABE_TOP, 0x03 = ABE_BOTTOM
pub fn set_stuck_rects_edge(top: bool) {
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StuckRects3"),
            0,
            KEY_READ | KEY_WRITE,
            &mut hkey,
        )
        .is_err()
        {
            return;
        }
        let mut size = 0u32;
        let mut rtype = REG_VALUE_TYPE(0);
        if RegQueryValueExW(hkey, w!("Settings"), None, Some(&mut rtype), None, Some(&mut size)).is_ok()
            && rtype == REG_BINARY
            && size >= 16
        {
            let mut buf = vec![0u8; size as usize];
            if RegQueryValueExW(
                hkey,
                w!("Settings"),
                None,
                Some(&mut rtype),
                Some(buf.as_mut_ptr()),
                Some(&mut size),
            )
            .is_ok()
            {
                buf[12] = if top { 0x01 } else { 0x03 };
                let _ = RegSetValueExW(hkey, w!("Settings"), 0, REG_BINARY, Some(&buf));
            }
        }
        let _ = RegCloseKey(hkey);
    }
}

pub fn load_start_icon_config() -> (StartIconStyle, Option<IconBitmap>) {
    let style = match read_app_dword(START_ICON_STYLE_VAL) {
        Some(0) => StartIconStyle::BentoGrid,
        Some(1) => StartIconStyle::Clover,
        Some(2) => StartIconStyle::Apple,
        Some(3) => StartIconStyle::Custom,
        None => {
            // Auto-detect icon.ico next to wnmcbar.exe if user dropped one there
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    let drop_ico = dir.join("icon.ico");
                    if let Some(bmp) = load_icon_file(&drop_ico) {
                        return (StartIconStyle::Custom, Some(bmp));
                    }
                }
            }
            return (StartIconStyle::BentoGrid, None);
        }
        _ => StartIconStyle::BentoGrid,
    };

    if style == StartIconStyle::Custom {
        if let Some(path) = read_app_string(START_ICON_PATH_VAL) {
            if let Some(bmp) = load_icon_file(Path::new(&path)) {
                return (StartIconStyle::Custom, Some(bmp));
            }
        }
        return (StartIconStyle::BentoGrid, None);
    }
    (style, None)
}

pub fn save_start_icon_config(style: StartIconStyle, path: Option<&str>) {
    let v = match style {
        StartIconStyle::BentoGrid => 0,
        StartIconStyle::Clover => 1,
        StartIconStyle::Apple => 2,
        StartIconStyle::Custom => 3,
    };
    write_app_dword(START_ICON_STYLE_VAL, v);
    if let Some(p) = path {
        write_app_string(START_ICON_PATH_VAL, p);
    }
}

fn wic_source_to_bitmap(
    factory: &IWICImagingFactory2,
    source: &IWICBitmapSource,
) -> Option<IconBitmap> {
    unsafe {
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )
            .ok()?;
        let mut w = 0u32;
        let mut h = 0u32;
        converter.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || w > 512 || h > 512 {
            return None;
        }
        let stride = w * 4;
        let mut pixels = vec![0u8; (stride * h) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut pixels)
            .ok()?;
        Some(IconBitmap { width: w, height: h, pixels })
    }
}

pub fn decode_png_bytes(bytes: &[u8]) -> Option<IconBitmap> {
    if bytes.is_empty() {
        return None;
    }
    unsafe {
        let factory: IWICImagingFactory2 =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let source: IWICBitmapSource = windows::core::Interface::cast(&frame).ok()?;
        wic_source_to_bitmap(&factory, &source)
    }
}

pub fn pick_best_ico_frame_index(sizes: &[(u32, u32)]) -> u32 {
    let mut best_idx = 0u32;
    let mut best_score = i32::MIN;
    for (idx, &(w, h)) in sizes.iter().enumerate() {
        let dim = w.max(h) as i32;
        // Prefer crisp 32..64px frames for 16..32px HiDPI menu bar rendering
        let score = if (32..=64).contains(&dim) {
            1000 - (dim - 48).abs()
        } else if dim > 64 {
            500 - (dim - 64)
        } else {
            dim
        };
        if score > best_score {
            best_score = score;
            best_idx = idx as u32;
        }
    }
    best_idx
}

pub fn load_icon_file(path: &Path) -> Option<IconBitmap> {
    if !path.exists() {
        return None;
    }
    let wide: Vec<u16> = path.to_string_lossy().encode_utf16().chain(Some(0)).collect();
    unsafe {
        let factory: IWICImagingFactory2 =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
            .ok()?;
        let count = decoder.GetFrameCount().unwrap_or(1).max(1);
        let mut sizes = Vec::with_capacity(count as usize);
        for i in 0..count {
            if let Ok(fr) = decoder.GetFrame(i) {
                let mut w = 0u32;
                let mut h = 0u32;
                let _ = fr.GetSize(&mut w, &mut h);
                sizes.push((w, h));
            } else {
                sizes.push((0, 0));
            }
        }
        let chosen = pick_best_ico_frame_index(&sizes);
        let frame = decoder.GetFrame(chosen).ok()?;
        let source: IWICBitmapSource = windows::core::Interface::cast(&frame).ok()?;
        wic_source_to_bitmap(&factory, &source)
    }
}

pub fn pick_custom_icon_dialog(owner: HWND) -> Option<PathBuf> {
    let filter: Vec<u16> = "Icon & Image Files (*.ico;*.png)\0*.ico;*.png\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "Choose Start Icon (.ico 16-48px or .png 32-64px)"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut file_buf = [0u16; 520];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    unsafe {
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let len = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
            if len > 0 {
                return Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..len])));
            }
        }
    }
    None
}

pub fn open_native_notification_calendar(in_shell: bool) {
    if in_shell {
        open_shell_uri("ms-actioncenter:");
        return;
    }
    // Native Windows 11 Notification Center + Calendar shortcut: Win + N
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_LWIN,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(b'N' as u16),
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(b'N' as u16),
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_LWIN,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

// ponytail: Win11 24H2 XAML flyouts often ignore StuckRects3; snapping visible flyout HWNDs directly
// keeps Notification+Calendar & Wi-Fi flyouts anchored cleanly beneath wnmcbar without Explorer patching.
pub fn snap_windows_flyouts_to_top(bar: &MonitorBar) {
    struct SnapCtx<'a> {
        bar: &'a MonitorBar,
        own_pid: u32,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &*(lparam.0 as *const SnapCtx<'_>);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == ctx.own_pid {
            return BOOL(1);
        }
        let mut cls = [0u16; 64];
        let clen = GetClassNameW(hwnd, &mut cls) as usize;
        let cls_name = String::from_utf16_lossy(&cls[..clen]);
        if !matches!(
            cls_name.as_str(),
            "ControlCenterWindow"
                | "TopLevelWindowForOverflowXamlIsland"
                | "NotifyIconOverflowWindow"
                | "XamlExplorerHostIslandWindow"
                | "Windows.UI.Core.CoreWindow"
        ) {
            return BOOL(1);
        }

        let mut rc = RECT::default();
        if GetWindowRect(hwnd, &mut rc).is_err() {
            return BOOL(1);
        }
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        let b = ctx.bar;
        if w < 180 || h < 120 || w >= b.width_px - 40 || h >= b.height_px - 20 {
            return BOOL(1);
        }

        let target_y = b.top_px + b.bar_height_px + 8;
        let target_x = b.left_px + b.width_px - w - 12;
        if (rc.top - target_y).abs() > 16 || (rc.left - target_x).abs() > 24 {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                target_x,
                target_y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        BOOL(1)
    }

    let ctx = SnapCtx {
        bar,
        own_pid: std::process::id(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&ctx as *const SnapCtx<'_> as isize));
    }
}

pub fn activate_tray_app(pid: u32, exe_path: &str) {
    struct FindCtx {
        pid: u32,
        visible_hwnd: HWND,
        hidden_main_hwnd: HWND,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut FindCtx);
        let mut wpid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut wpid));
        if wpid != ctx.pid {
            return BOOL(1);
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
            if !owner.0.is_null() {
                return BOOL(1);
            }
        }
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }

        let mut title = [0u16; 128];
        let tlen = GetWindowTextW(hwnd, &mut title) as usize;
        if tlen == 0 {
            return BOOL(1);
        }
        let title_str = String::from_utf16_lossy(&title[..tlen]);
        if matches!(
            title_str.as_str(),
            "Default IME" | "MSCTFIME UI" | "GDI+ Window" | "CiceroUIWndFrame"
        ) {
            return BOOL(1);
        }

        let iconic = IsIconic(hwnd).as_bool();
        let mut rc = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rc);
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;

        if IsWindowVisible(hwnd).as_bool() {
            if iconic || (w >= 120 && h >= 80) {
                ctx.visible_hwnd = hwnd;
                return BOOL(0);
            }
            return BOOL(1);
        }

        if ctx.hidden_main_hwnd.0.is_null() && (iconic || (w >= 180 && h >= 100)) {
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let main_mask = WS_OVERLAPPEDWINDOW.0
                | WS_CAPTION.0
                | WS_THICKFRAME.0
                | WS_SYSMENU.0
                | WS_POPUP.0;
            if (style & main_mask) != 0 {
                ctx.hidden_main_hwnd = hwnd;
            }
        }
        BOOL(1)
    }

    let mut ctx = FindCtx {
        pid,
        visible_hwnd: HWND::default(),
        hidden_main_hwnd: HWND::default(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut FindCtx as isize));
        if !ctx.visible_hwnd.0.is_null() {
            if IsIconic(ctx.visible_hwnd).as_bool() {
                let _ = ShowWindow(ctx.visible_hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(ctx.visible_hwnd);
            return;
        }
        if !ctx.hidden_main_hwnd.0.is_null() {
            let _ = ShowWindow(ctx.hidden_main_hwnd, SW_SHOW);
            if IsIconic(ctx.hidden_main_hwnd).as_bool() {
                let _ = ShowWindow(ctx.hidden_main_hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(ctx.hidden_main_hwnd);
            return;
        }
    }
    if !exe_path.is_empty() && Path::new(exe_path).exists() {
        let stem = Path::new(exe_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(
            stem.as_str(),
            "rundll32" | "svchost" | "dllhost" | "conhost" | "nvcontainer"
        ) {
            open_shell_uri(exe_path);
        }
    }
}

fn for_each_secondary_taskbar<F: FnMut(HWND)>(mut f: F) {
    unsafe {
        let mut prev = HWND::default();
        for _ in 0..16 {
            let Ok(next) = FindWindowExW(HWND::default(), prev, w!("Shell_SecondaryTrayWnd"), None)
            else {
                break;
            };
            if next.0.is_null() {
                break;
            }
            f(next);
            prev = next;
        }
    }
}

pub fn hide_windows_taskbars(state: &mut AppState) {
    unsafe {
        if let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), None) {
            if !tray.0.is_null() {
                let mut abd = APPBARDATA {
                    cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                    hWnd: tray,
                    ..Default::default()
                };
                if state.saved_taskbar_state.is_none() {
                    let cur = SHAppBarMessage(ABM_GETSTATE, &mut abd) as u32;
                    state.saved_taskbar_state = Some(cur);
                }
                abd.lParam = LPARAM(ABS_AUTOHIDE as isize);
                let _ = SHAppBarMessage(ABM_SETSTATE, &mut abd);
                if state.top_flyouts {
                    if let Some(primary) = state.bars.first() {
                        let _ = SetWindowPos(
                            tray,
                            None,
                            primary.left_px,
                            primary.top_px,
                            primary.width_px,
                            48,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
                let _ = ShowWindow(tray, SW_HIDE);
            }
        }
        for_each_secondary_taskbar(|sec| {
            let _ = ShowWindow(sec, SW_HIDE);
        });
    }
}

pub fn enforce_taskbars_hidden() {
    unsafe {
        if let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), None) {
            if !tray.0.is_null() && IsWindowVisible(tray).as_bool() {
                let _ = ShowWindow(tray, SW_HIDE);
            }
        }
        for_each_secondary_taskbar(|sec| {
            if IsWindowVisible(sec).as_bool() {
                let _ = ShowWindow(sec, SW_HIDE);
            }
        });
    }
}

pub fn restore_windows_taskbars(state: &mut AppState) {
    let saved = state.saved_taskbar_state.take().unwrap_or(ABS_ALWAYSONTOP);
    restore_windows_taskbars_raw(saved);
}

fn restore_windows_taskbars_raw(saved_state: u32) {
    unsafe {
        if let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), None) {
            if !tray.0.is_null() {
                let restore_flag = if (saved_state & ABS_AUTOHIDE) != 0 {
                    ABS_AUTOHIDE
                } else {
                    ABS_ALWAYSONTOP
                };
                let mut abd = APPBARDATA {
                    cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                    hWnd: tray,
                    lParam: LPARAM(restore_flag as isize),
                    ..Default::default()
                };
                let _ = SHAppBarMessage(ABM_SETSTATE, &mut abd);
                let _ = ShowWindow(tray, SW_SHOWNA);
            }
        }
        for_each_secondary_taskbar(|sec| {
            let _ = ShowWindow(sec, SW_SHOWNA);
        });
    }
}

fn restore_saved_work_areas(state: &AppState) {
    unsafe {
        for bar in &state.bars {
            let rc = if bar.original_work_area.right > bar.original_work_area.left {
                bar.original_work_area
            } else {
                RECT {
                    left: bar.left_px,
                    top: bar.top_px,
                    right: bar.left_px + bar.width_px,
                    bottom: bar.top_px + bar.height_px,
                }
            };
            let _ = SystemParametersInfoW(
                SPI_SETWORKAREA,
                0,
                Some(&rc as *const RECT as *mut _),
                SPIF_SENDCHANGE,
            );
        }
    }
}

fn spawn_explorer_if_needed() {
    if !is_explorer_running() {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| String::from("C:\\Windows"));
        let explorer_exe = format!("{windir}\\explorer.exe");
        let _ = Command::new(&explorer_exe).spawn();
    }
}

pub fn set_shell_mode(state: &mut AppState, target: ShellMode, persist: bool) {
    if persist {
        save_shell_mode(target);
    }
    log_msg(&format!(
        "set_shell_mode: {:?} -> {:?}",
        state.shell_mode, target
    ));

    let was_shell = state.shell_mode == ShellMode::Shell || !is_explorer_running();

    match target {
        ShellMode::HideTaskbar => {
            if !state.desktop_hwnd.0.is_null() {
                destroy_desktop_window(state.desktop_hwnd);
                state.desktop_hwnd = HWND::default();
            }
            state.shell_mode = ShellMode::HideTaskbar;
            if was_shell {
                restore_saved_work_areas(state);
                spawn_explorer_if_needed();
                if !state.bar_hwnd.0.is_null() {
                    unsafe {
                        let _ = SetTimer(state.bar_hwnd, TIMER_EXPLORER_REBIND_ID, 850, None);
                    }
                }
            } else {
                hide_windows_taskbars(state);
                register_all_appbars(state);
                position_all_bars(state);
            }
        }
        ShellMode::Companion => {
            if !state.desktop_hwnd.0.is_null() {
                destroy_desktop_window(state.desktop_hwnd);
                state.desktop_hwnd = HWND::default();
            }
            state.shell_mode = ShellMode::Companion;
            if was_shell {
                restore_saved_work_areas(state);
                spawn_explorer_if_needed();
                if !state.bar_hwnd.0.is_null() {
                    unsafe {
                        let _ = SetTimer(state.bar_hwnd, TIMER_EXPLORER_REBIND_ID, 850, None);
                    }
                }
            } else {
                restore_windows_taskbars(state);
                register_all_appbars(state);
                position_all_bars(state);
            }
        }
        ShellMode::Shell => {
            if state.shell_mode == ShellMode::HideTaskbar {
                restore_windows_taskbars(state);
            }
            unregister_all_appbars(state);

            let _ = Command::new("taskkill")
                .args(["/F", "/IM", "explorer.exe"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();

            unsafe {
                let hinst = GetModuleHandleW(None).unwrap_or_default();
                let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
                let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
                let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(640);
                let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(480);
                if state.desktop_hwnd.0.is_null() {
                    state.desktop_hwnd =
                        create_desktop_window(hinst.into(), state.bar_hwnd, vx, vy, vw, vh);
                }
                let _ = RegisterShellHookWindow(state.bar_hwnd);
            }
            state.shell_mode = ShellMode::Shell;
            position_all_bars(state);
        }
    }
}

pub fn complete_explorer_rebind(state: &mut AppState) {
    match state.shell_mode {
        ShellMode::HideTaskbar => {
            hide_windows_taskbars(state);
            register_all_appbars(state);
            position_all_bars(state);
        }
        ShellMode::Companion => {
            restore_windows_taskbars(state);
            register_all_appbars(state);
            position_all_bars(state);
        }
        ShellMode::Shell => {}
    }
}

pub fn panic_restore_explorer(state: &mut AppState) {
    log_msg("Emergency Panic Restore triggered!");
    set_stuck_rects_edge(false);
    set_shell_mode(state, ShellMode::Companion, true);
}

pub fn shutdown_cleanup(state: &mut AppState) {
    unregister_all_appbars(state);
    match state.shell_mode {
        ShellMode::HideTaskbar => {
            restore_windows_taskbars(state);
            restore_saved_work_areas(state);
        }
        ShellMode::Shell => {
            if !state.desktop_hwnd.0.is_null() {
                destroy_desktop_window(state.desktop_hwnd);
                state.desktop_hwnd = HWND::default();
            }
            restore_saved_work_areas(state);
            spawn_explorer_if_needed();
        }
        ShellMode::Companion => {
            if !is_explorer_running() {
                restore_saved_work_areas(state);
                spawn_explorer_if_needed();
            }
        }
    }
}

pub fn restore_explorer_cli() {
    set_stuck_rects_edge(false);
    restore_windows_taskbars_raw(ABS_ALWAYSONTOP);
    for m in enumerate_monitors() {
        let rc = RECT {
            left: m.left_px,
            top: m.top_px,
            right: m.left_px + m.width_px,
            bottom: m.top_px + m.height_px,
        };
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_SETWORKAREA,
                0,
                Some(&rc as *const RECT as *mut _),
                SPIF_SENDCHANGE,
            );
        }
    }
    spawn_explorer_if_needed();
}

pub fn open_shell_uri(uri: &str) {
    let wide: Vec<u16> = uri.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let _ = ShellExecuteW(
            HWND::default(),
            w!("open"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

pub fn open_run_dialog() {
    let _ = Command::new("explorer.exe")
        .arg("Shell:::{2559a1f3-21d7-11d4-bdaf-00c04f60b9f0}")
        .spawn();
}

pub fn open_file_explorer() {
    let _ = Command::new("explorer.exe")
        .arg("/e,::{20D04FE0-3AEA-1069-A2D8-08002B30309D}")
        .spawn();
}

pub fn open_terminal() {
    if Command::new("wt.exe").spawn().is_err() {
        let _ = Command::new("powershell.exe").spawn();
    }
}

pub fn open_task_manager() {
    open_shell_uri("taskmgr.exe");
}

pub fn lock_screen() {
    unsafe {
        let _ = LockWorkStation();
    }
}

pub fn log_out() {
    unsafe {
        let _ = ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_MAJOR_OTHER);
    }
}

pub fn sleep_pc() {
    let _ = Command::new("rundll32.exe")
        .args(["powrprof.dll,SetSuspendState", "0,1,0"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn restart_pc() {
    let _ = Command::new("shutdown")
        .args(["/r", "/t", "0"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn shutdown_pc() {
    let _ = Command::new("shutdown")
        .args(["/s", "/t", "0"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn is_startup_enabled() -> bool {
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY_PATH, 0, KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let exists = RegQueryValueExW(hkey, STARTUP_VAL_NAME, None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn toggle_startup() {
    let enabled = is_startup_enabled();
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY_PATH, 0, KEY_WRITE, &mut hkey).is_err() {
            return;
        }
        if enabled {
            let _ = RegDeleteValueW(hkey, STARTUP_VAL_NAME);
        } else if let Ok(exe) = std::env::current_exe() {
            let val = format!("\"{}\"", exe.display());
            let wide: Vec<u16> = val.encode_utf16().chain(Some(0)).collect();
            let bytes = std::slice::from_raw_parts(
                wide.as_ptr() as *const u8,
                wide.len() * std::mem::size_of::<u16>(),
            );
            let _ = RegSetValueExW(hkey, STARTUP_VAL_NAME, 0, REG_SZ, Some(bytes));
        }
        let _ = RegCloseKey(hkey);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pick_best_ico_frame_index() {
        let frames = [(16, 16), (24, 24), (32, 32), (48, 48), (256, 256)];
        assert_eq!(pick_best_ico_frame_index(&frames), 3); // 48x48 ideal
        let small_only = [(16, 16), (24, 24)];
        assert_eq!(pick_best_ico_frame_index(&small_only), 1); // 24x24
    }
}
