use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, HINSTANCE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HDC, HMONITOR,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABM_WINDOWPOSCHANGED,
    APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, EnumWindows, FindWindowW, GetClassNameW, GetCursorPos,
    GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, IsZoomed, PostMessageW, SetWindowPos, ShowWindow, SystemParametersInfoW,
    GWL_STYLE, HMENU, HWND_BROADCAST, HWND_TOPMOST, SPI_SETWORKAREA, SWP_NOACTIVATE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SW_HIDE, SW_RESTORE, SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_SETTINGCHANGE, WS_CAPTION, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::brightness;
use crate::dwm;
use crate::state::{
    log_msg, AppState, MonitorBar, PopupKind, ShellMode, BAR_CLASS_NAME, WM_APP_APPBAR,
};
use crate::theme::{dip_to_px, Theme, BAR_HEIGHT_DIP};

#[derive(Debug, Clone, Copy)]
pub struct DetectedMonitor {
    pub hmonitor: isize,
    pub is_primary: bool,
    pub left_px: i32,
    pub top_px: i32,
    pub width_px: i32,
    pub height_px: i32,
    pub dpi: u32,
    pub work_area: RECT,
}

pub fn enumerate_monitors() -> Vec<DetectedMonitor> {
    unsafe extern "system" fn mon_enum_proc(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam.0 as *mut Vec<DetectedMonitor>);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let mut dpix = 96u32;
            let mut dpiy = 96u32;
            let dpi = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpix, &mut dpiy).is_ok()
                && dpix > 0
            {
                dpix
            } else {
                96
            };
            list.push(DetectedMonitor {
                hmonitor: hmon.0 as isize,
                is_primary: (mi.dwFlags & 1) != 0,
                left_px: mi.rcMonitor.left,
                top_px: mi.rcMonitor.top,
                width_px: (mi.rcMonitor.right - mi.rcMonitor.left).max(640),
                height_px: (mi.rcMonitor.bottom - mi.rcMonitor.top).max(480),
                dpi,
                work_area: mi.rcWork,
            });
        }
        BOOL(1)
    }

    let mut list: Vec<DetectedMonitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(mon_enum_proc),
            LPARAM(&mut list as *mut Vec<DetectedMonitor> as isize),
        );
    }

    if list.is_empty() {
        unsafe {
            let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                list.push(DetectedMonitor {
                    hmonitor: hmon.0 as isize,
                    is_primary: true,
                    left_px: mi.rcMonitor.left,
                    top_px: mi.rcMonitor.top,
                    width_px: (mi.rcMonitor.right - mi.rcMonitor.left).max(640),
                    height_px: (mi.rcMonitor.bottom - mi.rcMonitor.top).max(480),
                    dpi: 96,
                    work_area: mi.rcWork,
                });
            }
        }
    }

    // Primary monitor always index 0, followed by secondary monitors ordered left-to-right, top-to-bottom
    list.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.left_px.cmp(&b.left_px))
            .then_with(|| a.top_px.cmp(&b.top_px))
    });
    list
}

fn apply_monitor_metrics(bar: &mut MonitorBar, m: &DetectedMonitor) {
    bar.hmonitor = m.hmonitor;
    bar.is_primary = m.is_primary;
    bar.left_px = m.left_px;
    bar.top_px = m.top_px;
    bar.width_px = m.width_px;
    bar.height_px = m.height_px;
    bar.dpi = m.dpi;
    bar.scale = m.dpi as f32 / 96.0;
    bar.bar_height_px = dip_to_px(BAR_HEIGHT_DIP, bar.scale).max(24);
    if bar.original_work_area.right <= bar.original_work_area.left {
        bar.original_work_area = m.work_area;
    }
}

pub fn sync_monitors(state: &mut AppState, hinstance: HINSTANCE) {
    let detected = enumerate_monitors();
    if detected.is_empty() {
        return;
    }

    let theme = Theme::for_mode(state.is_dark);
    let mut old_bars = std::mem::take(&mut state.bars);
    let mut old_primary = if !old_bars.is_empty() {
        Some(old_bars.remove(0))
    } else {
        None
    };

    let mut new_bars: Vec<MonitorBar> = Vec::with_capacity(detected.len());

    for (idx, det) in detected.iter().enumerate() {
        if idx == 0 {
            let mut primary = old_primary.take().unwrap_or_else(|| MonitorBar {
                bar_hwnd: state.bar_hwnd,
                dimmer_hwnd: state.dimmer_hwnd,
                brightness: brightness::get_brightness(det.hmonitor, true, state.status.brightness),
                ..Default::default()
            });
            primary.bar_hwnd = state.bar_hwnd;
            primary.dimmer_hwnd = state.dimmer_hwnd;
            apply_monitor_metrics(&mut primary, det);
            new_bars.push(primary);
        } else {
            // Reuse existing secondary bar with matching hmonitor, or take first unused secondary bar
            let reused = old_bars
                .iter()
                .position(|b| b.hmonitor == det.hmonitor)
                .or_else(|| if !old_bars.is_empty() { Some(0) } else { None })
                .map(|pos| old_bars.remove(pos));

            let mut sec_bar = match reused {
                Some(b) => b,
                None => {
                    let cls: Vec<u16> = BAR_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
                    let title: Vec<u16> = format!("wnmcbar Display {}", idx + 1)
                        .encode_utf16()
                        .chain(Some(0))
                        .collect();
                    let scale = det.dpi as f32 / 96.0;
                    let bh = dip_to_px(BAR_HEIGHT_DIP, scale).max(24);
                    let hwnd = unsafe {
                        CreateWindowExW(
                            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                            PCWSTR(cls.as_ptr()),
                            PCWSTR(title.as_ptr()),
                            WS_POPUP,
                            det.left_px,
                            det.top_px,
                            det.width_px,
                            bh,
                            None,
                            HMENU::default(),
                            hinstance,
                            None,
                        )
                        .unwrap_or_default()
                    };
                    if !hwnd.0.is_null() {
                        dwm::apply_acrylic_blur(hwnd, state.is_dark, theme.bar_tint_abgr, false);
                    }
                    let dimmer = brightness::create_dimmer_window(hinstance);
                    MonitorBar {
                        bar_hwnd: hwnd,
                        dimmer_hwnd: dimmer,
                        brightness: brightness::get_brightness(det.hmonitor, false, 1.0),
                        ..Default::default()
                    }
                }
            };
            apply_monitor_metrics(&mut sec_bar, det);
            new_bars.push(sec_bar);
        }
    }

    // Destroy any disconnected secondary monitor bars cleanly
    for mut orphan in old_bars {
        unregister_bar_appbar(&mut orphan);
        unsafe {
            if !orphan.bar_hwnd.0.is_null() {
                let _ = DestroyWindow(orphan.bar_hwnd);
            }
            if !orphan.dimmer_hwnd.0.is_null() {
                let _ = DestroyWindow(orphan.dimmer_hwnd);
            }
        }
    }

    state.bars = new_bars;
    if state.active_monitor_idx >= state.bars.len() {
        state.active_monitor_idx = 0;
    }
    if state.popup_monitor_idx >= state.bars.len() {
        state.popup_monitor_idx = 0;
    }

    if state.shell_mode != ShellMode::Shell {
        register_all_appbars(state);
    }
    position_all_bars(state);
    log_msg(&format!("sync_monitors complete: count={}", state.bars.len()));
}

pub fn register_bar_appbar(bar: &mut MonitorBar, mode: ShellMode) {
    if mode == ShellMode::Shell || bar.bar_hwnd.0.is_null() || bar.appbar_registered {
        return;
    }
    unsafe {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: bar.bar_hwnd,
            uCallbackMessage: WM_APP_APPBAR,
            ..Default::default()
        };
        let res = SHAppBarMessage(ABM_NEW, &mut abd);
        bar.appbar_registered = res != 0;
        log_msg(&format!(
            "SHAppBarMessage(ABM_NEW) hwnd=0x{:X} -> {}",
            bar.bar_hwnd.0 as usize, bar.appbar_registered
        ));
    }
}

pub fn unregister_bar_appbar(bar: &mut MonitorBar) {
    if !bar.appbar_registered || bar.bar_hwnd.0.is_null() {
        return;
    }
    unsafe {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: bar.bar_hwnd,
            ..Default::default()
        };
        let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
        bar.appbar_registered = false;
    }
}

pub fn register_all_appbars(state: &mut AppState) {
    if state.shell_mode == ShellMode::Shell {
        return;
    }
    let mode = state.shell_mode;
    for bar in &mut state.bars {
        register_bar_appbar(bar, mode);
    }
    position_all_bars(state);
}

pub fn unregister_all_appbars(state: &mut AppState) {
    for bar in &mut state.bars {
        unregister_bar_appbar(bar);
    }
}

pub fn position_all_bars(state: &mut AppState) {
    if state.in_position_bar || state.bars.is_empty() {
        return;
    }
    state.in_position_bar = true;

    // Refresh current monitor rects/DPI
    let detected = enumerate_monitors();
    for bar in &mut state.bars {
        if let Some(m) = detected.iter().find(|d| d.hmonitor == bar.hmonitor) {
            apply_monitor_metrics(bar, m);
        }
    }

    let mode = state.shell_mode;
    for bar in &mut state.bars {
        position_single_bar(bar, mode);
    }

    state.in_position_bar = false;
}

fn position_single_bar(bar: &mut MonitorBar, mode: ShellMode) {
    if bar.bar_hwnd.0.is_null() {
        return;
    }
    let left = bar.left_px;
    let top = bar.top_px;
    let right = left + bar.width_px;
    let bottom = top + bar.bar_height_px;

    match mode {
        ShellMode::HideTaskbar | ShellMode::Companion => {
            if bar.appbar_registered && !bar.hidden_for_fullscreen {
                unsafe {
                    let mut abd = APPBARDATA {
                        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                        hWnd: bar.bar_hwnd,
                        uEdge: ABE_TOP,
                        rc: RECT { left, top, right, bottom },
                        ..Default::default()
                    };
                    let _ = SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                    // Clamp explicitly to this monitor's exact bounds so Windows never shifts secondary bars
                    abd.rc = RECT { left, top, right, bottom };
                    let _ = SHAppBarMessage(ABM_SETPOS, &mut abd);
                }
            }

            // Guarantee WorkArea top >= bottom (and full bottom height in HideTaskbar mode)
            // on BOTH primary and secondary monitors so Windows 11 Snap Layouts fills cleanly!
            if !bar.hidden_for_fullscreen {
                unsafe {
                    let hmon = HMONITOR(bar.hmonitor as *mut c_void);
                    let mut mi = MONITORINFO {
                        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                        let desired_bottom = if mode == ShellMode::HideTaskbar {
                            top + bar.height_px
                        } else {
                            mi.rcWork.bottom
                        };
                        if mi.rcWork.top < bottom
                            || (mode == ShellMode::HideTaskbar && mi.rcWork.bottom < desired_bottom)
                        {
                            let work_rc = RECT {
                                left,
                                top: bottom,
                                right,
                                bottom: desired_bottom,
                            };
                            let _ = SystemParametersInfoW(
                                SPI_SETWORKAREA,
                                0,
                                Some(&work_rc as *const RECT as *mut _),
                                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                            );
                            let _ = PostMessageW(
                                HWND_BROADCAST,
                                WM_SETTINGCHANGE,
                                WPARAM(SPI_SETWORKAREA.0 as usize),
                                LPARAM(0),
                            );
                        }
                    }
                }
            }

            let flags = if bar.hidden_for_fullscreen && !bar.revealed_by_cursor {
                SWP_NOACTIVATE
            } else {
                SWP_NOACTIVATE | SWP_SHOWWINDOW
            };
            unsafe {
                let _ = SetWindowPos(
                    bar.bar_hwnd,
                    HWND_TOPMOST,
                    left,
                    top,
                    bar.width_px,
                    bar.bar_height_px,
                    flags,
                );
            }
        }
        ShellMode::Shell => unsafe {
            let work_top = if bar.hidden_for_fullscreen { top } else { bottom };
            let work_rc = RECT {
                left,
                top: work_top,
                right,
                bottom: top + bar.height_px,
            };
            let _ = SystemParametersInfoW(
                SPI_SETWORKAREA,
                0,
                Some(&work_rc as *const RECT as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
            let _ = PostMessageW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(SPI_SETWORKAREA.0 as usize),
                LPARAM(0),
            );
            let flags = if bar.hidden_for_fullscreen && !bar.revealed_by_cursor {
                SWP_NOACTIVATE
            } else {
                SWP_NOACTIVATE | SWP_SHOWWINDOW
            };
            let _ = SetWindowPos(
                bar.bar_hwnd,
                HWND_TOPMOST,
                left,
                top,
                bar.width_px,
                bar.bar_height_px,
                flags,
            );
        },
    }
}

pub fn notify_appbar_pos_changed(state: &AppState, hwnd: HWND) {
    if state.in_position_bar {
        return;
    }
    if let Some(bar) = state.bars.iter().find(|b| b.bar_hwnd == hwnd) {
        if bar.appbar_registered && !bar.bar_hwnd.0.is_null() {
            unsafe {
                let mut abd = APPBARDATA {
                    cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                    hWnd: bar.bar_hwnd,
                    ..Default::default()
                };
                let _ = SHAppBarMessage(ABM_WINDOWPOSCHANGED, &mut abd);
            }
        }
    }
}

fn is_window_fullscreen_on_monitor(hwnd: HWND, bar: &MonitorBar, own_pid: u32) -> bool {
    unsafe {
        if hwnd.0.is_null() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == own_pid {
            return false;
        }
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return false;
        }
        let mut cls = [0u16; 64];
        let clen = GetClassNameW(hwnd, &mut cls) as usize;
        let cls_name = String::from_utf16_lossy(&cls[..clen]);
        if matches!(
            cls_name.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
        ) {
            return false;
        }

        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if mon.0 as isize != bar.hmonitor {
            return false;
        }

        let mut rc = RECT::default();
        if GetWindowRect(hwnd, &mut rc).is_err() {
            return false;
        }
        let covers_mon = rc.left <= bar.left_px
            && rc.top <= bar.top_px
            && rc.right >= bar.left_px + bar.width_px
            && rc.bottom >= bar.top_px + bar.height_px;
        if !covers_mon {
            return false;
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        (style & WS_CAPTION.0) == 0
    }
}

fn is_monitor_fullscreen(bar: &MonitorBar) -> bool {
    let own_pid = std::process::id();
    unsafe {
        let fg = GetForegroundWindow();
        if is_window_fullscreen_on_monitor(fg, bar, own_pid) {
            return true;
        }
    }

    // Also detect fullscreen apps on secondary monitors when the user focuses another monitor
    struct FsCtx<'a> {
        bar: &'a MonitorBar,
        own_pid: u32,
        found_top_on_mon: bool,
        is_fs: bool,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut FsCtx<'_>);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == ctx.own_pid {
            return BOOL(1);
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
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if mon.0 as isize != ctx.bar.hmonitor {
            return BOOL(1);
        }
        let mut cls = [0u16; 64];
        let clen = GetClassNameW(hwnd, &mut cls) as usize;
        let cls_name = String::from_utf16_lossy(&cls[..clen]);
        if matches!(
            cls_name.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
        ) {
            return BOOL(1);
        }
        if !ctx.found_top_on_mon {
            ctx.found_top_on_mon = true;
            if is_window_fullscreen_on_monitor(hwnd, ctx.bar, ctx.own_pid) {
                ctx.is_fs = true;
            }
            return BOOL(0);
        }
        BOOL(0)
    }

    let mut ctx = FsCtx {
        bar,
        own_pid,
        found_top_on_mon: false,
        is_fs: false,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut FsCtx<'_> as isize));
    }
    ctx.is_fs
}

pub fn check_fullscreen_and_cursor(state: &mut AppState) -> bool {
    // Auto-bind to Explorer AppBar server if Explorer wasn't ready yet during fast login
    if state.shell_mode != ShellMode::Shell && state.bars.iter().any(|b| !b.appbar_registered) {
        unsafe {
            if let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), None) {
                if !tray.0.is_null() {
                    register_all_appbars(state);
                }
            }
        }
    }

    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    let popup_open_mon = if !matches!(state.popup, PopupKind::None) {
        Some(state.popup_monitor_idx)
    } else {
        None
    };
    let mode = state.shell_mode;
    let mut any_changed = false;

    for (idx, bar) in state.bars.iter_mut().enumerate() {
        let fs = is_monitor_fullscreen(bar);
        let cursor_on_mon = pt.x >= bar.left_px && pt.x < bar.left_px + bar.width_px;
        let at_top_edge = cursor_on_mon && pt.y <= bar.top_px + 1 && pt.y >= bar.top_px - 2;
        let within_reveal_band =
            cursor_on_mon && pt.y >= bar.top_px && pt.y <= bar.top_px + bar.bar_height_px * 2;
        let popup_here = popup_open_mon == Some(idx);

        unsafe {
            if fs {
                let prev_hidden = bar.hidden_for_fullscreen;
                let prev_rev = bar.revealed_by_cursor;
                bar.hidden_for_fullscreen = true;

                if at_top_edge || popup_here {
                    bar.revealed_by_cursor = true;
                } else if bar.revealed_by_cursor && !within_reveal_band {
                    bar.revealed_by_cursor = false;
                }

                if !prev_hidden || bar.revealed_by_cursor != prev_rev {
                    if bar.revealed_by_cursor {
                        let _ = ShowWindow(bar.bar_hwnd, SW_SHOWNOACTIVATE);
                        let _ = SetWindowPos(
                            bar.bar_hwnd,
                            HWND_TOPMOST,
                            bar.left_px,
                            bar.top_px,
                            bar.width_px,
                            bar.bar_height_px,
                            SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                    } else {
                        let _ = ShowWindow(bar.bar_hwnd, SW_HIDE);
                    }
                    any_changed = true;
                }
            } else if bar.hidden_for_fullscreen {
                bar.hidden_for_fullscreen = false;
                bar.revealed_by_cursor = false;
                let _ = ShowWindow(bar.bar_hwnd, SW_SHOWNOACTIVATE);
                position_single_bar(bar, mode);
                any_changed = true;
            }
        }
    }

    any_changed
}

pub fn handle_appbar_callback(state: &mut AppState, hwnd: HWND, wparam: WPARAM, lparam: LPARAM) {
    const ABN_POSCHANGED: usize = 1;
    const ABN_FULLSCREENAPP: usize = 2;
    let mode = state.shell_mode;
    let Some(bar) = state.bars.iter_mut().find(|b| b.bar_hwnd == hwnd) else {
        return;
    };
    match wparam.0 {
        ABN_POSCHANGED => {
            if !bar.hidden_for_fullscreen && !state.in_position_bar {
                position_single_bar(bar, mode);
            }
        }
        ABN_FULLSCREENAPP => {
            let entering = lparam.0 != 0;
            // Verify fullscreen actually belongs to this monitor before hiding it
            if entering && !is_monitor_fullscreen(bar) {
                return;
            }
            unsafe {
                if entering {
                    bar.hidden_for_fullscreen = true;
                    bar.revealed_by_cursor = false;
                    let _ = ShowWindow(bar.bar_hwnd, SW_HIDE);
                } else {
                    bar.hidden_for_fullscreen = false;
                    bar.revealed_by_cursor = false;
                    let _ = ShowWindow(bar.bar_hwnd, SW_SHOWNOACTIVATE);
                    position_single_bar(bar, mode);
                }
            }
        }
        _ => {}
    }
}

pub fn map_rect_between_monitors(win_rc: RECT, src_work: RECT, dst_work: RECT) -> RECT {
    let src_w = (src_work.right - src_work.left).max(1) as f32;
    let src_h = (src_work.bottom - src_work.top).max(1) as f32;
    let dst_w = (dst_work.right - dst_work.left).max(1) as f32;
    let dst_h = (dst_work.bottom - dst_work.top).max(1) as f32;

    let win_w = (win_rc.right - win_rc.left).max(200);
    let win_h = (win_rc.bottom - win_rc.top).max(150);

    let new_w = win_w.min(dst_w as i32);
    let new_h = win_h.min(dst_h as i32);

    let rel_x = ((win_rc.left - src_work.left) as f32 / src_w).clamp(0.0, 1.0);
    let rel_y = ((win_rc.top - src_work.top) as f32 / src_h).clamp(0.0, 1.0);

    let max_left = (dst_work.right - new_w).max(dst_work.left);
    let max_top = (dst_work.bottom - new_h).max(dst_work.top);

    let new_left = (dst_work.left + (rel_x * dst_w).round() as i32).clamp(dst_work.left, max_left);
    let new_top = (dst_work.top + (rel_y * dst_h).round() as i32).clamp(dst_work.top, max_top);

    RECT {
        left: new_left,
        top: new_top,
        right: new_left + new_w,
        bottom: new_top + new_h,
    }
}

pub fn move_window_to_next_monitor(state: &AppState, hwnd_raw: isize) {
    if state.bars.len() < 2 || hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    unsafe {
        let cur_mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let cur_idx = state
            .bars
            .iter()
            .position(|b| b.hmonitor == cur_mon.0 as isize)
            .unwrap_or(0);
        let next_idx = (cur_idx + 1) % state.bars.len();

        let src_hmon = HMONITOR(state.bars[cur_idx].hmonitor as *mut c_void);
        let dst_hmon = HMONITOR(state.bars[next_idx].hmonitor as *mut c_void);

        let mut src_mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut dst_mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(src_hmon, &mut src_mi).as_bool()
            || !GetMonitorInfoW(dst_hmon, &mut dst_mi).as_bool()
        {
            return;
        }

        let was_max = IsZoomed(hwnd).as_bool();
        if was_max {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        let mut win_rc = RECT::default();
        if GetWindowRect(hwnd, &mut win_rc).is_ok() {
            let target = map_rect_between_monitors(win_rc, src_mi.rcWork, dst_mi.rcWork);
            let _ = SetWindowPos(
                hwnd,
                None,
                target.left,
                target.top,
                target.right - target.left,
                target.bottom - target.top,
                SWP_NOZORDER,
            );
        }

        if was_max {
            let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_map_rect_between_monitors() {
        // Left monitor at negative coordinates (-1920..0) -> Right monitor (0..2560)
        let src_work = RECT { left: -1920, top: 28, right: 0, bottom: 1080 };
        let dst_work = RECT { left: 0, top: 35, right: 2560, bottom: 1440 };
        let win_rc = RECT { left: -1720, top: 128, right: -920, bottom: 728 }; // 800x600

        let mapped = map_rect_between_monitors(win_rc, src_work, dst_work);
        assert!(mapped.left >= dst_work.left && mapped.right <= dst_work.right);
        assert!(mapped.top >= dst_work.top && mapped.bottom <= dst_work.bottom);
        assert_eq!(mapped.right - mapped.left, 800);
        assert_eq!(mapped.bottom - mapped.top, 600);

        // Oversized window gets clamped cleanly inside smaller destination monitor
        let big_win = RECT { left: 0, top: 35, right: 2400, bottom: 1300 };
        let clamped = map_rect_between_monitors(big_win, dst_work, src_work);
        assert_eq!(clamped.left, -1920);
        assert_eq!(clamped.right, 0);
        assert_eq!(clamped.top, 28);
        assert_eq!(clamped.bottom, 1080);
    }
}
