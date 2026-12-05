use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::{CloseHandle, COLORREF, HINSTANCE, HWND, POINT};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, HMONITOR, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, RegisterClassExW, SetLayeredWindowAttributes, SetWindowPos,
    ShowWindow, HMENU, HWND_TOPMOST, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE,
    SW_SHOWNOACTIVATE, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::state::DIMMER_CLASS_NAME;

const IOCTL_VIDEO_QUERY_SUPPORTED_BRIGHTNESS: u32 = 0x0023_0498;
const IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS: u32 = 0x0023_049C;
const IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS: u32 = 0x0023_04A0;

#[repr(C)]
#[derive(Default)]
struct DisplayBrightness {
    uc_display_policy: u8,
    uc_ac_brightness: u8,
    uc_dc_brightness: u8,
}

fn resolve_hmonitor(hmonitor_raw: isize) -> HMONITOR {
    if hmonitor_raw != 0 {
        HMONITOR(hmonitor_raw as *mut c_void)
    } else {
        unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }
    }
}

pub fn get_brightness(hmonitor_raw: isize, is_primary: bool, fallback: f32) -> f32 {
    if is_primary {
        if let Some(v) = get_lcd_brightness() {
            return v;
        }
    }
    let hmon = resolve_hmonitor(hmonitor_raw);
    if let Some(v) = get_ddcci_brightness(hmon) {
        return v;
    }
    fallback
}

#[allow(clippy::too_many_arguments)]
pub fn set_brightness(
    hmonitor_raw: isize,
    is_primary: bool,
    level: f32,
    dimmer_hwnd: HWND,
    mon_left: i32,
    mon_top: i32,
    mon_w: i32,
    mon_h: i32,
) -> f32 {
    let clamped = level.clamp(0.05, 1.0);
    if is_primary && set_lcd_brightness(clamped) {
        hide_dimmer(dimmer_hwnd);
        return clamped;
    }
    let hmon = resolve_hmonitor(hmonitor_raw);
    if set_ddcci_brightness(hmon, clamped) {
        hide_dimmer(dimmer_hwnd);
        return clamped;
    }
    let safe_level = clamped.max(0.15);
    apply_software_dimmer(dimmer_hwnd, safe_level, mon_left, mon_top, mon_w, mon_h);
    safe_level
}

fn get_lcd_brightness() -> Option<f32> {
    unsafe {
        let h = CreateFileW(
            w!("\\\\.\\LCD"),
            0x8000_0000 | 0x4000_0000,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            Default::default(),
            None,
        )
        .ok()?;

        let mut levels = [0u8; 256];
        let mut bytes = 0u32;
        let ok_sup = DeviceIoControl(
            h,
            IOCTL_VIDEO_QUERY_SUPPORTED_BRIGHTNESS,
            None,
            0,
            Some(levels.as_mut_ptr() as *mut c_void),
            levels.len() as u32,
            Some(&mut bytes),
            None,
        );
        if ok_sup.is_err() || bytes == 0 {
            let _ = CloseHandle(h);
            return None;
        }

        let mut db = DisplayBrightness::default();
        let mut out_bytes = 0u32;
        let ok_cur = DeviceIoControl(
            h,
            IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
            None,
            0,
            Some(&mut db as *mut DisplayBrightness as *mut c_void),
            std::mem::size_of::<DisplayBrightness>() as u32,
            Some(&mut out_bytes),
            None,
        );
        let _ = CloseHandle(h);
        if ok_cur.is_ok() {
            let cur = db.uc_ac_brightness.max(db.uc_dc_brightness) as f32 / 100.0;
            Some(cur.clamp(0.0, 1.0))
        } else {
            None
        }
    }
}

fn set_lcd_brightness(level: f32) -> bool {
    unsafe {
        let Ok(h) = CreateFileW(
            w!("\\\\.\\LCD"),
            0x8000_0000 | 0x4000_0000,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            Default::default(),
            None,
        ) else {
            return false;
        };
        let pct = (level.clamp(0.0, 1.0) * 100.0).round() as u8;
        let db = DisplayBrightness {
            uc_display_policy: 3,
            uc_ac_brightness: pct,
            uc_dc_brightness: pct,
        };
        let mut out_bytes = 0u32;
        let ok = DeviceIoControl(
            h,
            IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
            Some(&db as *const DisplayBrightness as *const c_void),
            std::mem::size_of::<DisplayBrightness>() as u32,
            None,
            0,
            Some(&mut out_bytes),
            None,
        );
        let _ = CloseHandle(h);
        ok.is_ok()
    }
}

fn get_ddcci_brightness(hmon: HMONITOR) -> Option<f32> {
    unsafe {
        let mut count = 0u32;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_err() || count == 0 {
            return None;
        }
        let mut mons = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmon, &mut mons).is_err() {
            return None;
        }
        let mut min_b = 0u32;
        let mut cur_b = 0u32;
        let mut max_b = 0u32;
        let ok = GetMonitorBrightness(mons[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b);
        let _ = DestroyPhysicalMonitors(&mons);
        if ok != 0 && max_b > min_b {
            Some(((cur_b - min_b) as f32 / (max_b - min_b) as f32).clamp(0.0, 1.0))
        } else {
            None
        }
    }
}

fn set_ddcci_brightness(hmon: HMONITOR, level: f32) -> bool {
    unsafe {
        let mut count = 0u32;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_err() || count == 0 {
            return false;
        }
        let mut mons = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmon, &mut mons).is_err() {
            return false;
        }
        let mut min_b = 0u32;
        let mut cur_b = 0u32;
        let mut max_b = 0u32;
        let ok_q = GetMonitorBrightness(mons[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b);
        let mut success = false;
        if ok_q != 0 && max_b > min_b {
            let new_val = min_b + ((max_b - min_b) as f32 * level.clamp(0.0, 1.0)).round() as u32;
            success = SetMonitorBrightness(mons[0].hPhysicalMonitor, new_val) != 0;
        }
        let _ = DestroyPhysicalMonitors(&mons);
        success
    }
}

pub fn create_dimmer_window(hinstance: HINSTANCE) -> HWND {
    unsafe {
        let cls: Vec<u16> = DIMMER_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(dimmer_wndproc),
            hInstance: hinstance,
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                windows::Win32::Graphics::Gdi::GetStockObject(
                    windows::Win32::Graphics::Gdi::BLACK_BRUSH,
                )
                .0,
            ),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(cls.as_ptr()),
            w!(""),
            WS_POPUP,
            0,
            0,
            100,
            100,
            None,
            HMENU::default(),
            hinstance,
            None,
        )
        .unwrap_or_default()
    }
}

unsafe extern "system" fn dimmer_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn hide_dimmer(dimmer_hwnd: HWND) {
    if !dimmer_hwnd.0.is_null() {
        unsafe {
            let _ = ShowWindow(dimmer_hwnd, SW_HIDE);
        }
    }
}

fn apply_software_dimmer(
    dimmer_hwnd: HWND,
    brightness: f32,
    mon_left: i32,
    mon_top: i32,
    mon_w: i32,
    mon_h: i32,
) {
    if dimmer_hwnd.0.is_null() {
        return;
    }
    unsafe {
        if brightness >= 0.99 {
            let _ = ShowWindow(dimmer_hwnd, SW_HIDE);
            return;
        }
        let alpha = ((1.0 - brightness) * 200.0).clamp(0.0, 175.0).round() as u8;
        let _ = SetLayeredWindowAttributes(dimmer_hwnd, COLORREF(0), alpha, LWA_ALPHA);
        let _ = SetWindowPos(
            dimmer_hwnd,
            HWND_TOPMOST,
            mon_left,
            mon_top,
            mon_w,
            mon_h,
            SWP_NOACTIVATE,
        );
        let _ = ShowWindow(dimmer_hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            dimmer_hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        );
    }
}
