#![windows_subsystem = "windows"]

mod appbar;
mod audio;
mod brightness;
mod desktop;
mod dwm;
mod render;
mod shell;
mod state;
mod system_status;
mod theme;
mod uia_menu;

use std::cell::RefCell;
use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, MonitorFromWindow, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SendInput, TrackMouseEvent, UnregisterHotKey, INPUT, INPUT_0, INPUT_KEYBOARD,
    KEYBDINPUT, KEYEVENTF_KEYUP, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, TME_LEAVE,
    TRACKMOUSEEVENT, VIRTUAL_KEY, VK_CONTROL, VK_F4, VK_MENU, VK_SHIFT,
};
const WM_MOUSELEAVE: u32 = 0x02A3;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW,
    GetForegroundWindow, GetMessageW, GetWindowRect, GetWindowThreadProcessId, KillTimer,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassExW, SetForegroundWindow, SetTimer,
    SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage, UnhookWindowsHookEx, CS_DBLCLKS,
    CS_HREDRAW, CS_VREDRAW, EVENT_SYSTEM_FOREGROUND, HMENU, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE,
    MSG, MSLLHOOKSTRUCT, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_MINIMIZE, SW_RESTORE,
    SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE, WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_ERASEBKGND, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP, WM_SETTINGCHANGE,
    WM_TIMER, WM_WINDOWPOSCHANGED, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

use render::{
    month_short_id, weekday_short_id, Renderer, CC_BRIGHTNESS_CARD, CC_BRIGHTNESS_SLIDER,
    CC_BT_RECT, CC_MEDIA_CARD, CC_MEDIA_NEXT, CC_MEDIA_PLAY, CC_MEDIA_PREV, CC_MUTE_BTN,
    CC_VOLUME_CARD, CC_VOLUME_SLIDER, CC_WIFI_RECT, CONTROL_CENTER_H, CONTROL_CENTER_W,
};
use state::{
    enable_logging, log_msg, AppState, MenuAction, MenuItemEntry, PopupKind, RightItemKind,
    ShellMode, StartIconStyle, BAR_CLASS_NAME, FLYOUT_CLASS_NAME, HOTKEY_FILE_EXPLORER,
    HOTKEY_MOVE_NEXT_MON, HOTKEY_PANIC_RESTORE, HOTKEY_RUN_DIALOG, TIMER_CC_HOLD_ID,
    TIMER_CLOCK_ID, TIMER_EXPLORER_REBIND_ID, TIMER_FULLSCREEN_ID, TIMER_SNAP_FLYOUT_ID,
    WM_APP_APPBAR, WM_APP_DESKTOP_CONTEXT, WM_APP_FOREGROUND, WM_APP_MENU_UPDATED, WM_APP_REPAINT,
    WM_APP_STATUS_UPDATED,
};
use system_status::{StatusCmd, StatusController};
use theme::{detect_system_dark_mode, dip_to_px, px_to_dip, Theme, BAR_HEIGHT_DIP};
use uia_menu::{
    build_desktop_context_menu, build_tray_item_context_menu, build_tray_overflow_menu,
    enumerate_open_windows, get_friendly_app_name, rebuild_left_menus, MenuWorker, MenuWorkerCmd,
};

const SUBMENU_CLASS_NAME: &str = "WnMcSubmenuWindowClass";

struct AppRuntime {
    state: AppState,
    renderer: Renderer,
    status_ctrl: Option<StatusController>,
    menu_worker: Option<MenuWorker>,
}

thread_local! {
    static RUNTIME: RefCell<Option<AppRuntime>> = const { RefCell::new(None) };
}

fn with_runtime<F: FnOnce(&mut AppRuntime) -> R, R>(f: F) -> Option<R> {
    RUNTIME.with(|cell| match cell.try_borrow_mut() {
        Ok(mut borrow) => borrow.as_mut().map(f),
        Err(_) => None,
    })
}

fn invalidate_all_bars(state: &AppState) {
    unsafe {
        for bar in &state.bars {
            if !bar.bar_hwnd.0.is_null() {
                let _ = InvalidateRect(bar.bar_hwnd, None, false);
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--log") {
        enable_logging(true);
    }
    if args.iter().any(|a| a == "--restore-explorer") {
        shell::restore_explorer_cli();
        return;
    }
    if args.iter().any(|a| a == "--quit") {
        unsafe {
            let cls: Vec<u16> = BAR_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
            if let Ok(hwnd) = FindWindowW(PCWSTR(cls.as_ptr()), None) {
                if !hwnd.0.is_null() {
                    let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        }
        return;
    }

    let initial_mode = if args.iter().any(|a| a == "--shell") {
        ShellMode::Shell
    } else if args.iter().any(|a| a == "--companion") {
        ShellMode::Companion
    } else if args.iter().any(|a| a == "--hide-taskbar") {
        ShellMode::HideTaskbar
    } else {
        shell::load_saved_shell_mode()
    };

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        // Desktop-scoped single-instance check
        let existing_cls: Vec<u16> = BAR_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
        if let Ok(existing) = FindWindowW(PCWSTR(existing_cls.as_ptr()), None) {
            if !existing.0.is_null() {
                CoUninitialize();
                return;
            }
        }

        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        register_window_classes(hinstance);
        desktop::register_desktop_class(hinstance);

        let renderer = match Renderer::new() {
            Ok(r) => r,
            Err(e) => {
                log_msg(&format!("Renderer::new failed: {e:?}"));
                CoUninitialize();
                return;
            }
        };

        let mut state = AppState::default();
        state.is_dark = detect_system_dark_mode();
        state.shell_mode = initial_mode;
        state.top_flyouts = shell::load_top_flyouts();
        let (icon_style, custom_icon) = shell::load_start_icon_config();
        state.start_icon_style = icon_style;
        state.custom_start_icon = custom_icon;
        refresh_clock(&mut state);

        RUNTIME.with(|cell| {
            *cell.borrow_mut() = Some(AppRuntime {
                state,
                renderer,
                status_ctrl: None,
                menu_worker: None,
            });
        });

        let primary_mon = appbar::enumerate_monitors().into_iter().next();
        let (mx, my, mw, bh) = match primary_mon {
            Some(m) => {
                let scale = m.dpi as f32 / 96.0;
                (
                    m.left_px,
                    m.top_px,
                    m.width_px,
                    dip_to_px(BAR_HEIGHT_DIP, scale).max(24),
                )
            }
            None => (0, 0, 1920, 28),
        };

        let bar_cls: Vec<u16> = BAR_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
        let bar_title: Vec<u16> = "wnmcbar".encode_utf16().chain(Some(0)).collect();
        let bar_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(bar_cls.as_ptr()),
            PCWSTR(bar_title.as_ptr()),
            WS_POPUP,
            mx,
            my,
            mw,
            bh,
            None,
            HMENU::default(),
            hinstance,
            None,
        )
        .unwrap_or_default();

        if bar_hwnd.0.is_null() {
            log_msg("Failed to create primary bar window");
            CoUninitialize();
            return;
        }

        let fly_cls: Vec<u16> = FLYOUT_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
        let flyout_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(fly_cls.as_ptr()),
            w!("wnmcbar Flyout"),
            WS_POPUP,
            0,
            0,
            200,
            200,
            None,
            HMENU::default(),
            hinstance,
            None,
        )
        .unwrap_or_default();

        let sub_cls: Vec<u16> = SUBMENU_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
        let submenu_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(sub_cls.as_ptr()),
            w!("wnmcbar Submenu"),
            WS_POPUP,
            0,
            0,
            200,
            200,
            None,
            HMENU::default(),
            hinstance,
            None,
        )
        .unwrap_or_default();

        let dimmer_hwnd = brightness::create_dimmer_window(hinstance);

        with_runtime(|rt| {
            rt.state.bar_hwnd = bar_hwnd;
            rt.state.flyout_hwnd = flyout_hwnd;
            rt.state.submenu_hwnd = submenu_hwnd;
            rt.state.dimmer_hwnd = dimmer_hwnd;

            let theme = Theme::for_mode(rt.state.is_dark);
            dwm::apply_acrylic_blur(bar_hwnd, rt.state.is_dark, theme.bar_tint_abgr, false);
            dwm::apply_acrylic_blur(flyout_hwnd, rt.state.is_dark, theme.flyout_tint_abgr, true);
            dwm::apply_acrylic_blur(submenu_hwnd, rt.state.is_dark, theme.flyout_tint_abgr, true);

            rt.status_ctrl = Some(StatusController::start(bar_hwnd));
            rt.menu_worker = Some(MenuWorker::start(bar_hwnd));

            appbar::sync_monitors(&mut rt.state, hinstance);

            let effective_mode = if !shell::is_explorer_running() {
                ShellMode::Shell
            } else {
                initial_mode
            };
            shell::set_shell_mode(&mut rt.state, effective_mode, false);
            rebuild_left_menus(&mut rt.state);
        });

        // Global hotkeys: Panic Restore (Ctrl+Alt+Shift+E), Run (Ctrl+Alt+R), Explorer (Ctrl+Alt+E), Move Monitor (Ctrl+Alt+M)
        let _ = RegisterHotKey(
            bar_hwnd,
            HOTKEY_PANIC_RESTORE,
            MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
            b'E' as u32,
        );
        let _ = RegisterHotKey(
            bar_hwnd,
            HOTKEY_RUN_DIALOG,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            b'R' as u32,
        );
        let _ = RegisterHotKey(
            bar_hwnd,
            HOTKEY_FILE_EXPLORER,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            b'E' as u32,
        );
        let _ = RegisterHotKey(
            bar_hwnd,
            HOTKEY_MOVE_NEXT_MON,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            b'M' as u32,
        );

        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        with_runtime(|rt| {
            rt.state.win_event_hook = hook;
        });

        let fg = GetForegroundWindow();
        if !fg.0.is_null() {
            let _ = PostMessageW(bar_hwnd, WM_APP_FOREGROUND, WPARAM(fg.0 as usize), LPARAM(0));
        }

        let _ = SetTimer(bar_hwnd, TIMER_CLOCK_ID, 1000, None);
        let _ = SetTimer(bar_hwnd, TIMER_FULLSCREEN_ID, 350, None);

        with_runtime(|rt| {
            for bar in &rt.state.bars {
                let _ = ShowWindow(bar.bar_hwnd, SW_SHOWNOACTIVATE);
                let _ = InvalidateRect(bar.bar_hwnd, None, false);
            }
        });

        if args.iter().any(|a| a == "--log") {
            with_runtime(|rt| {
                let vis = windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(bar_hwnd).as_bool();
                let mut bar_rc = RECT::default();
                let _ = GetWindowRect(bar_hwnd, &mut bar_rc);
                log_msg(&format!(
                    "Startup ready: mode={:?} monitors={} primary_hwnd=0x{:X} IsWindowVisible={} BarRect=({},{})..({},{})",
                    rt.state.shell_mode,
                    rt.state.bars.len(),
                    bar_hwnd.0 as usize,
                    vis,
                    bar_rc.left,
                    bar_rc.top,
                    bar_rc.right,
                    bar_rc.bottom,
                ));
            });
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }

        CoUninitialize();
    }
}

unsafe fn register_window_classes(hinstance: HINSTANCE) {
    let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();

    let bar_cls: Vec<u16> = BAR_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
    let _ = RegisterClassExW(&WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(bar_wndproc),
        hInstance: hinstance,
        hCursor: cursor,
        lpszClassName: PCWSTR(bar_cls.as_ptr()),
        ..Default::default()
    });

    let fly_cls: Vec<u16> = FLYOUT_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
    let _ = RegisterClassExW(&WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(flyout_wndproc),
        hInstance: hinstance,
        hCursor: cursor,
        lpszClassName: PCWSTR(fly_cls.as_ptr()),
        ..Default::default()
    });

    let sub_cls: Vec<u16> = SUBMENU_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
    let _ = RegisterClassExW(&WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(submenu_wndproc),
        hInstance: hinstance,
        hCursor: cursor,
        lpszClassName: PCWSTR(sub_cls.as_ptr()),
        ..Default::default()
    });
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if event != EVENT_SYSTEM_FOREGROUND || hwnd.0.is_null() {
        return;
    }
    let cls: Vec<u16> = BAR_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
    if let Ok(bar) = FindWindowW(PCWSTR(cls.as_ptr()), None) {
        if !bar.0.is_null() {
            let _ = PostMessageW(bar, WM_APP_FOREGROUND, WPARAM(hwnd.0 as usize), LPARAM(0));
        }
    }
}

unsafe extern "system" fn ll_mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0
        && (wparam.0 as u32 == WM_LBUTTONDOWN
            || wparam.0 as u32 == windows::Win32::UI::WindowsAndMessaging::WM_RBUTTONDOWN)
    {
        let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        let pt = info.pt;
        with_runtime(|rt| {
            if !matches!(rt.state.popup, PopupKind::None) {
                let inside_any_bar = rt.state.bars.iter().any(|b| point_in_hwnd(b.bar_hwnd, pt));
                let inside = inside_any_bar
                    || point_in_hwnd(rt.state.flyout_hwnd, pt)
                    || point_in_hwnd(rt.state.submenu_hwnd, pt);
                if !inside {
                    close_popup(rt);
                }
            }
        });
    }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe fn point_in_hwnd(hwnd: HWND, pt: POINT) -> bool {
    if hwnd.0.is_null()
        || !windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool()
    {
        return false;
    }
    let mut rc = RECT::default();
    if GetWindowRect(hwnd, &mut rc).is_err() {
        return false;
    }
    pt.x >= rc.left && pt.x <= rc.right && pt.y >= rc.top && pt.y <= rc.bottom
}

fn refresh_clock(state: &mut AppState) {
    unsafe {
        let st = GetLocalTime();
        let wd = weekday_short_id(st.wDayOfWeek);
        let mon = month_short_id(st.wMonth);
        state.clock_text = format!(
            "{wd} {} {mon}  {:02}.{:02}",
            st.wDay, st.wHour, st.wMinute
        );
    }
}

fn arm_flyout_top_snap(rt: &mut AppRuntime, bar_idx: usize) {
    if rt.state.top_flyouts && rt.state.shell_mode != ShellMode::Shell {
        rt.state.popup_monitor_idx = bar_idx;
        rt.state.snap_flyout_ticks = 14;
        unsafe {
            let _ = SetTimer(rt.state.bar_hwnd, TIMER_SNAP_FLYOUT_ID, 45, None);
        }
    }
}

fn ensure_mouse_hook(state: &mut AppState) {
    if state.mouse_hook.0.is_null() {
        unsafe {
            if let Ok(h) = SetWindowsHookExW(WH_MOUSE_LL, Some(ll_mouse_proc), None, 0) {
                state.mouse_hook = h;
            }
        }
    }
}

fn remove_mouse_hook(state: &mut AppState) {
    if !state.mouse_hook.0.is_null() {
        unsafe {
            let _ = UnhookWindowsHookEx(state.mouse_hook);
        }
        state.mouse_hook = Default::default();
    }
}

fn close_popup(rt: &mut AppRuntime) {
    if matches!(rt.state.popup, PopupKind::None) {
        return;
    }
    rt.state.popup = PopupKind::None;
    remove_mouse_hook(&mut rt.state);
    unsafe {
        let _ = KillTimer(rt.state.flyout_hwnd, TIMER_CC_HOLD_ID);
        let _ = ShowWindow(rt.state.submenu_hwnd, SW_HIDE);
        let _ = ShowWindow(rt.state.flyout_hwnd, SW_HIDE);
    }
    invalidate_all_bars(&rt.state);
}

fn show_dropdown(rt: &mut AppRuntime, bar_idx: usize, menu_index: usize) {
    rebuild_left_menus(&mut rt.state);
    rt.renderer.layout_bar_for_monitor(&mut rt.state, bar_idx);
    let Some(bar) = rt.state.bars.get(bar_idx) else { return };
    let Some(menu) = rt.state.left_menus.get(menu_index) else { return };
    let Some(&menu_rect) = bar.left_rects.get(menu_index) else { return };

    let (w_dip, h_dip) = rt.renderer.measure_menu_items(&menu.items);
    let scale = bar.scale;
    let x_px = bar.left_px + dip_to_px(menu_rect.x, scale);
    let y_px = bar.top_px + bar.bar_height_px + dip_to_px(3.0, scale);
    let w_px = dip_to_px(w_dip, scale);
    let h_px = dip_to_px(h_dip, scale);

    rt.state.popup_monitor_idx = bar_idx;
    rt.state.active_monitor_idx = bar_idx;
    rt.state.popup = PopupKind::Dropdown {
        menu_index,
        hover_item: None,
        submenu_open: None,
        hover_subitem: None,
    };
    ensure_mouse_hook(&mut rt.state);
    unsafe {
        let _ = ShowWindow(rt.state.submenu_hwnd, SW_HIDE);
        let _ = SetWindowPos(
            rt.state.flyout_hwnd,
            HWND_TOPMOST,
            x_px,
            y_px,
            w_px,
            h_px,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(rt.state.flyout_hwnd, None, false);
    }
    invalidate_all_bars(&rt.state);
}

fn show_context_menu_at(
    rt: &mut AppRuntime,
    bar_idx: usize,
    x_px: i32,
    y_px: i32,
    items: Vec<MenuItemEntry>,
) {
    let Some(bar) = rt.state.bars.get(bar_idx) else { return };
    let (w_dip, h_dip) = rt.renderer.measure_menu_items(&items);
    let scale = bar.scale;
    let w_px = dip_to_px(w_dip, scale);
    let h_px = dip_to_px(h_dip, scale);
    let max_x = bar.left_px + bar.width_px - w_px - 4;
    let max_y = bar.top_px + bar.height_px - h_px - 4;
    let fx = x_px.clamp(bar.left_px + 4, max_x.max(bar.left_px + 4));
    let fy = y_px.clamp(
        bar.top_px + bar.bar_height_px + 2,
        max_y.max(bar.top_px + bar.bar_height_px + 2),
    );

    rt.state.popup_monitor_idx = bar_idx;
    rt.state.active_monitor_idx = bar_idx;
    rt.state.popup = PopupKind::DesktopContext {
        hover_item: None,
        submenu_open: None,
        hover_subitem: None,
        last_click_item: None,
        context_items: Vec::new(),
        items,
    };
    ensure_mouse_hook(&mut rt.state);
    unsafe {
        let _ = ShowWindow(rt.state.submenu_hwnd, SW_HIDE);
        let _ = SetWindowPos(
            rt.state.flyout_hwnd,
            HWND_TOPMOST,
            fx,
            fy,
            w_px,
            h_px,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(rt.state.flyout_hwnd, None, false);
    }
    invalidate_all_bars(&rt.state);
}

fn show_desktop_context(rt: &mut AppRuntime, x_px: i32, y_px: i32) {
    let bar_idx = rt
        .state
        .bars
        .iter()
        .position(|b| {
            x_px >= b.left_px
                && x_px < b.left_px + b.width_px
                && y_px >= b.top_px
                && y_px < b.top_px + b.height_px
        })
        .unwrap_or(0);
    let items = build_desktop_context_menu(&rt.state);
    show_context_menu_at(rt, bar_idx, x_px, y_px, items);
}

fn show_control_center(rt: &mut AppRuntime, bar_idx: usize) {
    if let Some(ctrl) = &rt.status_ctrl {
        let _ = ctrl.tx.send(StatusCmd::Refresh);
    }
    if let Some(bar) = rt.state.bars.get_mut(bar_idx) {
        bar.brightness = brightness::get_brightness(bar.hmonitor, bar.is_primary, bar.brightness);
    }
    let Some(bar) = rt.state.bars.get(bar_idx) else { return };
    let scale = bar.scale;
    let w_px = dip_to_px(CONTROL_CENTER_W, scale);
    let h_px = dip_to_px(CONTROL_CENTER_H, scale);
    let x_px = bar.left_px + bar.width_px - w_px - dip_to_px(8.0, scale);
    let y_px = bar.top_px + bar.bar_height_px + dip_to_px(4.0, scale);

    rt.state.popup_monitor_idx = bar_idx;
    rt.state.active_monitor_idx = bar_idx;
    rt.state.popup = PopupKind::ControlCenter {
        dragging_brightness: false,
        dragging_volume: false,
        hover_target: None,
        hold_target: None,
        hold_fired: false,
    };
    ensure_mouse_hook(&mut rt.state);
    unsafe {
        let _ = ShowWindow(rt.state.submenu_hwnd, SW_HIDE);
        let _ = SetWindowPos(
            rt.state.flyout_hwnd,
            HWND_TOPMOST,
            x_px,
            y_px,
            w_px,
            h_px,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(rt.state.flyout_hwnd, None, false);
    }
    invalidate_all_bars(&rt.state);
}

fn execute_menu_action(rt: &mut AppRuntime, action: MenuAction) {
    close_popup(rt);
    match action {
        MenuAction::NoOp => {}
        MenuAction::AppleAbout => shell::open_shell_uri("ms-settings:about"),
        MenuAction::AppleSettings => shell::open_shell_uri("ms-settings:"),
        MenuAction::AppleTaskManager => shell::open_task_manager(),
        MenuAction::AppleRunDialog => shell::open_run_dialog(),
        MenuAction::AppleFileExplorer => shell::open_file_explorer(),
        MenuAction::AppleSetMode(mode) => {
            shell::set_shell_mode(&mut rt.state, mode, true);
            rebuild_left_menus(&mut rt.state);
            invalidate_all_bars(&rt.state);
        }
        MenuAction::AppleToggleTopFlyouts => {
            rt.state.top_flyouts = !rt.state.top_flyouts;
            shell::save_top_flyouts(rt.state.top_flyouts);
            if rt.state.shell_mode == ShellMode::HideTaskbar {
                shell::hide_windows_taskbars(&mut rt.state);
            }
            rebuild_left_menus(&mut rt.state);
            invalidate_all_bars(&rt.state);
        }
        MenuAction::StartIconPickFile => {
            if let Some(path) = shell::pick_custom_icon_dialog(rt.state.bar_hwnd) {
                if let Some(bmp) = shell::load_icon_file(&path) {
                    let pstr = path.to_string_lossy().to_string();
                    shell::save_start_icon_config(StartIconStyle::Custom, Some(&pstr));
                    rt.state.start_icon_style = StartIconStyle::Custom;
                    rt.state.custom_start_icon = Some(bmp);
                    rebuild_left_menus(&mut rt.state);
                    invalidate_all_bars(&rt.state);
                }
            }
        }
        MenuAction::StartIconSetStyle(style) => {
            shell::save_start_icon_config(style, None);
            rt.state.start_icon_style = style;
            rebuild_left_menus(&mut rt.state);
            invalidate_all_bars(&rt.state);
        }
        MenuAction::AppleToggleStartup => shell::toggle_startup(),
        MenuAction::AppleSleep => shell::sleep_pc(),
        MenuAction::AppleConfirmRestart => shell::restart_pc(),
        MenuAction::AppleConfirmShutdown => shell::shutdown_pc(),
        MenuAction::AppleLockScreen => shell::lock_screen(),
        MenuAction::AppleLogOut => shell::log_out(),
        MenuAction::AppleQuit => unsafe {
            let _ = PostMessageW(rt.state.bar_hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        },
        MenuAction::AppMinimize => {
            if rt.state.active_hwnd != 0 {
                unsafe {
                    let _ = ShowWindow(HWND(rt.state.active_hwnd as *mut c_void), SW_MINIMIZE);
                }
            }
        }
        MenuAction::AppMaximizeRestore => {
            if rt.state.active_hwnd != 0 {
                unsafe {
                    let target = HWND(rt.state.active_hwnd as *mut c_void);
                    let is_max =
                        windows::Win32::UI::WindowsAndMessaging::IsZoomed(target).as_bool();
                    let _ = ShowWindow(target, if is_max { SW_RESTORE } else { SW_SHOWMAXIMIZED });
                }
            }
        }
        MenuAction::AppBringToFront => {
            if rt.state.active_hwnd != 0 {
                unsafe {
                    let target = HWND(rt.state.active_hwnd as *mut c_void);
                    let _ = ShowWindow(target, SW_RESTORE);
                    let _ = SetForegroundWindow(target);
                }
            }
        }
        MenuAction::AppClose => {
            if rt.state.active_hwnd != 0 {
                unsafe {
                    let _ = PostMessageW(
                        HWND(rt.state.active_hwnd as *mut c_void),
                        WM_CLOSE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        }
        MenuAction::AppForceQuit => {
            if rt.state.active_hwnd != 0 {
                unsafe {
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(
                        HWND(rt.state.active_hwnd as *mut c_void),
                        Some(&mut pid),
                    );
                    if pid != 0 && pid != std::process::id() {
                        if let Ok(proc) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                            let _ = TerminateProcess(proc, 1);
                            let _ = windows::Win32::Foundation::CloseHandle(proc);
                        }
                    }
                }
            }
        }
        MenuAction::Win32Command { target_hwnd, cmd_id } => unsafe {
            let target = HWND(target_hwnd as *mut c_void);
            let _ = SetForegroundWindow(target);
            let _ = PostMessageW(target, WM_COMMAND, WPARAM(cmd_id as usize), LPARAM(0));
        },
        MenuAction::UiaInvoke { target_hwnd, runtime_id } => {
            if let Some(worker) = &rt.menu_worker {
                let _ = worker.tx.send(MenuWorkerCmd::InvokeUia { target_hwnd, runtime_id });
            }
        }
        MenuAction::FallbackShortcut { target_hwnd, vk, ctrl, shift, alt } => {
            send_shortcut_to(target_hwnd, vk, ctrl, shift, alt);
        }
        MenuAction::WindowFocus(target_raw) => unsafe {
            let target = HWND(target_raw as *mut c_void);
            if windows::Win32::UI::WindowsAndMessaging::IsIconic(target).as_bool() {
                let _ = ShowWindow(target, SW_RESTORE);
            }
            let _ = SetForegroundWindow(target);
        },
        MenuAction::WindowMoveNextMonitor => {
            appbar::move_window_to_next_monitor(&rt.state, rt.state.active_hwnd);
        }
        MenuAction::WindowShowDesktop => {
            for (h_raw, _, minimized) in enumerate_open_windows(std::process::id()) {
                if !minimized {
                    unsafe {
                        let _ = ShowWindow(HWND(h_raw as *mut c_void), SW_MINIMIZE);
                    }
                }
            }
        }
        MenuAction::DesktopTerminal => shell::open_terminal(),
        MenuAction::DesktopDisplaySettings => shell::open_shell_uri("ms-settings:display"),
        MenuAction::DesktopPersonalize => shell::open_shell_uri("ms-settings:personalization"),
        MenuAction::TrayActivate { pid, exe_path } => {
            shell::activate_tray_app(pid, &exe_path);
        }
        MenuAction::TrayOverflowApp(entry) => {
            shell::activate_tray_app(entry.pid, &entry.exe_path);
        }
        MenuAction::TrayTogglePromote { reg_key, promoted } => {
            for t in &mut rt.state.status.tray_icons {
                if t.reg_key == reg_key {
                    t.promoted = promoted;
                }
            }
            invalidate_all_bars(&rt.state);
            if let Some(ctrl) = &rt.status_ctrl {
                let _ = ctrl.tx.send(StatusCmd::SetTrayPromoted { reg_key, promoted });
            }
        }
        MenuAction::TrayQuitProcess(pid) => {
            if pid != 0 && pid != std::process::id() {
                unsafe {
                    if let Ok(proc) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                        let _ = TerminateProcess(proc, 0);
                        let _ = windows::Win32::Foundation::CloseHandle(proc);
                    }
                }
                if let Some(ctrl) = &rt.status_ctrl {
                    let _ = ctrl.tx.send(StatusCmd::Refresh);
                }
            }
        }
    }
    let _ = VK_F4;
}

fn send_shortcut_to(target_hwnd: isize, vk: u16, ctrl: bool, shift: bool, alt: bool) {
    unsafe {
        if target_hwnd != 0 {
            let _ = SetForegroundWindow(HWND(target_hwnd as *mut c_void));
        }
        let mut inputs: Vec<INPUT> = Vec::new();
        let push_key = |vec: &mut Vec<INPUT>, key: u16, up: bool| {
            vec.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(key),
                        dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                        ..Default::default()
                    },
                },
            });
        };
        if ctrl {
            push_key(&mut inputs, VK_CONTROL.0, false);
        }
        if shift {
            push_key(&mut inputs, VK_SHIFT.0, false);
        }
        if alt {
            push_key(&mut inputs, VK_MENU.0, false);
        }
        push_key(&mut inputs, vk, false);
        push_key(&mut inputs, vk, true);
        if alt {
            push_key(&mut inputs, VK_MENU.0, true);
        }
        if shift {
            push_key(&mut inputs, VK_SHIFT.0, true);
        }
        if ctrl {
            push_key(&mut inputs, VK_CONTROL.0, true);
        }
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn lparam_xy(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

unsafe extern "system" fn bar_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => LRESULT(0),
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),

        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let painted = with_runtime(|rt| {
                if let Some(bar_idx) = rt.state.bar_index_by_hwnd(hwnd) {
                    rt.renderer.render_bar(&mut rt.state, bar_idx);
                }
            })
            .is_some();
            let _ = EndPaint(hwnd, &ps);
            if !painted {
                let _ = PostMessageW(hwnd, WM_APP_REPAINT, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }

        WM_APP_REPAINT => {
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }

        WM_MOUSEMOVE => {
            let (px, py) = lparam_xy(lparam);
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);

            with_runtime(|rt| {
                let Some(bar_idx) = rt.state.bar_index_by_hwnd(hwnd) else { return };
                let scale = rt.state.bars[bar_idx].scale;
                let x = px_to_dip(px, scale);
                let y = px_to_dip(py, scale);

                let new_left = rt.state.bars[bar_idx]
                    .left_rects
                    .iter()
                    .position(|r| r.contains(x, y));
                let new_right = rt.state.bars[bar_idx]
                    .right_items
                    .iter()
                    .find(|i| i.rect.contains(x, y))
                    .map(|i| i.kind);

                let changed = new_left != rt.state.bars[bar_idx].hover_left_idx
                    || new_right != rt.state.bars[bar_idx].hover_right_kind;
                rt.state.bars[bar_idx].hover_left_idx = new_left;
                rt.state.bars[bar_idx].hover_right_kind = new_right;

                // Authentic macOS behavior: hovering across left menus while dropdown open switches menu
                if let PopupKind::Dropdown { menu_index, .. } = rt.state.popup {
                    if let Some(idx) = new_left {
                        if idx != menu_index || rt.state.popup_monitor_idx != bar_idx {
                            show_dropdown(rt, bar_idx, idx);
                            return;
                        }
                    }
                }
                if changed {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            });
            LRESULT(0)
        }

        WM_MOUSELEAVE => {
            with_runtime(|rt| {
                if let Some(bar_idx) = rt.state.bar_index_by_hwnd(hwnd) {
                    let bar = &mut rt.state.bars[bar_idx];
                    if bar.hover_left_idx.is_some() || bar.hover_right_kind.is_some() {
                        bar.hover_left_idx = None;
                        bar.hover_right_kind = None;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
            });
            LRESULT(0)
        }

        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let is_dblclk = msg == WM_LBUTTONDBLCLK;
            let (px, py) = lparam_xy(lparam);
            with_runtime(|rt| {
                let Some(bar_idx) = rt.state.bar_index_by_hwnd(hwnd) else { return };
                let scale = rt.state.bars[bar_idx].scale;
                let x = px_to_dip(px, scale);
                let y = px_to_dip(py, scale);

                if let Some(idx) = rt.state.bars[bar_idx]
                    .left_rects
                    .iter()
                    .position(|r| r.contains(x, y))
                {
                    if rt.state.popup_monitor_idx == bar_idx
                        && matches!(rt.state.popup, PopupKind::Dropdown { menu_index, .. } if menu_index == idx)
                    {
                        close_popup(rt);
                    } else {
                        show_dropdown(rt, bar_idx, idx);
                    }
                    return;
                }

                if let Some(item) = rt.state.bars[bar_idx]
                    .right_items
                    .iter()
                    .find(|i| i.rect.contains(x, y))
                    .copied()
                {
                    match item.kind {
                        RightItemKind::Clock => {
                            if !is_dblclk {
                                let in_shell = rt.state.shell_mode == ShellMode::Shell;
                                close_popup(rt);
                                shell::open_native_notification_calendar(in_shell);
                                arm_flyout_top_snap(rt, bar_idx);
                            }
                        }
                        RightItemKind::TrayChevron => {
                            if rt.state.popup_monitor_idx == bar_idx
                                && matches!(rt.state.popup, PopupKind::DesktopContext { .. })
                            {
                                close_popup(rt);
                            } else {
                                let items = build_tray_overflow_menu(&rt.state);
                                let bar = &rt.state.bars[bar_idx];
                                let x_px = bar.left_px + dip_to_px(item.rect.x - 80.0, bar.scale);
                                let y_px = bar.top_px + bar.bar_height_px + dip_to_px(3.0, bar.scale);
                                show_context_menu_at(rt, bar_idx, x_px, y_px, items);
                            }
                        }
                        RightItemKind::TrayPromoted(t_idx) => {
                            close_popup(rt);
                            if is_dblclk {
                                if let Some(entry) = rt.state.status.tray_icons.get(t_idx).cloned() {
                                    shell::activate_tray_app(entry.pid, &entry.exe_path);
                                }
                            }
                        }
                        RightItemKind::ControlCenter
                        | RightItemKind::Volume
                        | RightItemKind::Wifi
                        | RightItemKind::Battery => {
                            if rt.state.popup_monitor_idx == bar_idx
                                && matches!(rt.state.popup, PopupKind::ControlCenter { .. })
                            {
                                close_popup(rt);
                            } else {
                                show_control_center(rt, bar_idx);
                            }
                        }
                        RightItemKind::NowPlaying => {
                            if let Some(ctrl) = &rt.status_ctrl {
                                let _ = ctrl.tx.send(StatusCmd::MediaPlayPause);
                            }
                        }
                    }
                } else {
                    close_popup(rt);
                }
            });
            LRESULT(0)
        }

        WM_RBUTTONUP => {
            let (px, py) = lparam_xy(lparam);
            with_runtime(|rt| {
                let Some(bar_idx) = rt.state.bar_index_by_hwnd(hwnd) else { return };
                let scale = rt.state.bars[bar_idx].scale;
                let x = px_to_dip(px, scale);
                let y = px_to_dip(py, scale);
                if let Some(item) = rt.state.bars[bar_idx]
                    .right_items
                    .iter()
                    .find(|i| i.rect.contains(x, y))
                    .copied()
                {
                    if let RightItemKind::TrayPromoted(t_idx) = item.kind {
                        if let Some(entry) = rt.state.status.tray_icons.get(t_idx).cloned() {
                            let bar = &rt.state.bars[bar_idx];
                            let x_px = bar.left_px + dip_to_px(item.rect.x - 40.0, bar.scale);
                            let y_px = bar.top_px + bar.bar_height_px + dip_to_px(3.0, bar.scale);
                            let items = build_tray_item_context_menu(&entry);
                            show_context_menu_at(rt, bar_idx, x_px, y_px, items);
                        }
                    }
                }
            });
            LRESULT(0)
        }

        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as u16) as i16;
            let mut pt = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
            with_runtime(|rt| {
                let Some(bar_idx) = rt.state.bar_index_by_hwnd(hwnd) else { return };
                let scale = rt.state.bars[bar_idx].scale;
                let x = px_to_dip(pt.x, scale);
                let y = px_to_dip(pt.y, scale);
                let on_vol = rt.state.bars[bar_idx]
                    .right_items
                    .iter()
                    .any(|i| i.kind == RightItemKind::Volume && i.rect.contains(x, y));
                if on_vol {
                    let step = if delta > 0 { 0.04 } else { -0.04 };
                    let next = (rt.state.status.volume + step).clamp(0.0, 1.0);
                    rt.state.status.volume = next;
                    rt.state.status.muted = next <= 0.005;
                    audio::set_volume(next);
                    invalidate_all_bars(&rt.state);
                }
            });
            LRESULT(0)
        }

        WM_TIMER => {
            match wparam.0 {
                TIMER_CLOCK_ID => {
                    with_runtime(|rt| {
                        let prev = rt.state.clock_text.clone();
                        refresh_clock(&mut rt.state);
                        if rt.state.clock_text != prev {
                            invalidate_all_bars(&rt.state);
                        }
                    });
                }
                TIMER_FULLSCREEN_ID => {
                    with_runtime(|rt| {
                        if rt.state.shell_mode == ShellMode::HideTaskbar {
                            shell::enforce_taskbars_hidden();
                        }
                        let _ = appbar::check_fullscreen_and_cursor(&mut rt.state);
                    });
                }
                TIMER_EXPLORER_REBIND_ID => {
                    let _ = KillTimer(hwnd, TIMER_EXPLORER_REBIND_ID);
                    with_runtime(|rt| {
                        shell::complete_explorer_rebind(&mut rt.state);
                        rebuild_left_menus(&mut rt.state);
                        invalidate_all_bars(&rt.state);
                    });
                }
                TIMER_SNAP_FLYOUT_ID => {
                    with_runtime(|rt| {
                        if rt.state.snap_flyout_ticks == 0 {
                            let _ = KillTimer(hwnd, TIMER_SNAP_FLYOUT_ID);
                            return;
                        }
                        rt.state.snap_flyout_ticks -= 1;
                        if let Some(bar) = rt.state.popup_bar() {
                            shell::snap_windows_flyouts_to_top(bar);
                        }
                        if rt.state.snap_flyout_ticks == 0 {
                            let _ = KillTimer(hwnd, TIMER_SNAP_FLYOUT_ID);
                        }
                    });
                }
                _ => {}
            }
            LRESULT(0)
        }

        WM_HOTKEY => {
            match wparam.0 as i32 {
                HOTKEY_PANIC_RESTORE => {
                    with_runtime(|rt| {
                        close_popup(rt);
                        shell::panic_restore_explorer(&mut rt.state);
                        rebuild_left_menus(&mut rt.state);
                        invalidate_all_bars(&rt.state);
                    });
                }
                HOTKEY_RUN_DIALOG => shell::open_run_dialog(),
                HOTKEY_FILE_EXPLORER => shell::open_file_explorer(),
                HOTKEY_MOVE_NEXT_MON => {
                    with_runtime(|rt| {
                        appbar::move_window_to_next_monitor(&rt.state, rt.state.active_hwnd);
                    });
                }
                _ => {}
            }
            LRESULT(0)
        }

        WM_APP_APPBAR => {
            with_runtime(|rt| {
                appbar::handle_appbar_callback(&mut rt.state, hwnd, wparam, lparam);
            });
            LRESULT(0)
        }

        WM_APP_FOREGROUND => {
            let target_raw = wparam.0 as isize;
            with_runtime(|rt| {
                let target_hwnd = HWND(target_raw as *mut c_void);
                if rt.state.bars.iter().any(|b| b.bar_hwnd == target_hwnd)
                    || target_hwnd == rt.state.flyout_hwnd
                    || target_hwnd == rt.state.submenu_hwnd
                {
                    return;
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(target_hwnd, Some(&mut pid));
                if pid == std::process::id() && target_hwnd != rt.state.desktop_hwnd {
                    return;
                }

                // Track which monitor the foreground window lives on for authentic macOS dimming
                if target_hwnd != rt.state.desktop_hwnd {
                    let fg_mon = MonitorFromWindow(target_hwnd, MONITOR_DEFAULTTONEAREST);
                    if let Some(m_idx) = rt
                        .state
                        .bars
                        .iter()
                        .position(|b| b.hmonitor == fg_mon.0 as isize)
                    {
                        rt.state.active_monitor_idx = m_idx;
                    }
                }

                let eff_raw = if target_hwnd == rt.state.desktop_hwnd { 0 } else { target_raw };
                rt.state.active_hwnd = eff_raw;
                rt.state.active_app_name = get_friendly_app_name(eff_raw);
                rebuild_left_menus(&mut rt.state);
                invalidate_all_bars(&rt.state);

                if let Some(worker) = &rt.menu_worker {
                    let _ = worker.tx.send(MenuWorkerCmd::Extract(eff_raw));
                }
            });
            LRESULT(0)
        }

        WM_APP_MENU_UPDATED => {
            with_runtime(|rt| {
                if let Some(worker) = &rt.menu_worker {
                    if let Ok(mut guard) = worker.latest.lock() {
                        if let Some(snap) = guard.take() {
                            if snap.target_hwnd == rt.state.active_hwnd {
                                rt.state.active_app_name = snap.app_name;
                                rt.state.extracted_menus = snap.menus;
                                rebuild_left_menus(&mut rt.state);
                                invalidate_all_bars(&rt.state);
                            }
                        }
                    }
                }
            });
            LRESULT(0)
        }

        WM_APP_STATUS_UPDATED => {
            with_runtime(|rt| {
                if let Some(ctrl) = &rt.status_ctrl {
                    if let Ok(snap) = ctrl.shared.lock() {
                        let dragging = matches!(
                            rt.state.popup,
                            PopupKind::ControlCenter {
                                dragging_brightness: true,
                                ..
                            } | PopupKind::ControlCenter {
                                dragging_volume: true,
                                ..
                            }
                        );
                        let cur_b = rt.state.status.brightness;
                        let cur_v = rt.state.status.volume;
                        rt.state.status = snap.clone();
                        if dragging {
                            rt.state.status.brightness = cur_b;
                            rt.state.status.volume = cur_v;
                        } else if let Some(primary) = rt.state.bars.first_mut() {
                            primary.brightness = rt.state.status.brightness;
                        }
                    }
                }
                invalidate_all_bars(&rt.state);
                if matches!(rt.state.popup, PopupKind::ControlCenter { .. }) {
                    let _ = InvalidateRect(rt.state.flyout_hwnd, None, false);
                }
            });
            LRESULT(0)
        }

        WM_APP_DESKTOP_CONTEXT => {
            with_runtime(|rt| {
                let mut pt = POINT::default();
                let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
                show_desktop_context(rt, pt.x, pt.y);
            });
            LRESULT(0)
        }

        WM_SETTINGCHANGE => {
            with_runtime(|rt| {
                if hwnd != rt.state.bar_hwnd {
                    return;
                }
                let new_dark = detect_system_dark_mode();
                if new_dark != rt.state.is_dark {
                    rt.state.is_dark = new_dark;
                    let theme = Theme::for_mode(new_dark);
                    for bar in &rt.state.bars {
                        dwm::apply_acrylic_blur(bar.bar_hwnd, new_dark, theme.bar_tint_abgr, false);
                    }
                    dwm::apply_acrylic_blur(
                        rt.state.flyout_hwnd,
                        new_dark,
                        theme.flyout_tint_abgr,
                        true,
                    );
                    dwm::apply_acrylic_blur(
                        rt.state.submenu_hwnd,
                        new_dark,
                        theme.flyout_tint_abgr,
                        true,
                    );
                    invalidate_all_bars(&rt.state);
                }
            });
            LRESULT(0)
        }

        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            with_runtime(|rt| {
                if hwnd != rt.state.bar_hwnd && msg == WM_DISPLAYCHANGE {
                    return;
                }
                close_popup(rt);
                rt.renderer.invalidate_targets();
                let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
                appbar::sync_monitors(&mut rt.state, hinst);
                if rt.state.shell_mode == ShellMode::HideTaskbar {
                    shell::hide_windows_taskbars(&mut rt.state);
                }
                rebuild_left_menus(&mut rt.state);
                invalidate_all_bars(&rt.state);
            });
            LRESULT(0)
        }

        WM_CLOSE => {
            let is_primary = with_runtime(|rt| rt.state.bar_hwnd == hwnd).unwrap_or(false);
            if !is_primary {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }

            with_runtime(|rt| {
                close_popup(rt);
                shell::shutdown_cleanup(&mut rt.state);

                // Destroy secondary bars & dimmers cleanly
                for bar in rt.state.bars.iter().skip(1) {
                    if !bar.bar_hwnd.0.is_null() {
                        let _ = DestroyWindow(bar.bar_hwnd);
                    }
                    if !bar.dimmer_hwnd.0.is_null() {
                        let _ = DestroyWindow(bar.dimmer_hwnd);
                    }
                }
                if !rt.state.dimmer_hwnd.0.is_null() {
                    let _ = DestroyWindow(rt.state.dimmer_hwnd);
                }
                if !rt.state.win_event_hook.0.is_null() {
                    let _ = UnhookWinEvent(rt.state.win_event_hook);
                    rt.state.win_event_hook = Default::default();
                }
                let _ = UnregisterHotKey(hwnd, HOTKEY_PANIC_RESTORE);
                let _ = UnregisterHotKey(hwnd, HOTKEY_RUN_DIALOG);
                let _ = UnregisterHotKey(hwnd, HOTKEY_FILE_EXPLORER);
                let _ = UnregisterHotKey(hwnd, HOTKEY_MOVE_NEXT_MON);
                let _ = KillTimer(hwnd, TIMER_CLOCK_ID);
                let _ = KillTimer(hwnd, TIMER_FULLSCREEN_ID);
            });
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }

        WM_WINDOWPOSCHANGED => {
            with_runtime(|rt| {
                appbar::notify_appbar_pos_changed(&rt.state, hwnd);
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        WM_DESTROY => {
            let is_primary = with_runtime(|rt| rt.state.bar_hwnd == hwnd).unwrap_or(true);
            if is_primary {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }

        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn flyout_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),

        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let painted = with_runtime(|rt| {
                rt.renderer.render_flyout(&rt.state);
            })
            .is_some();
            let _ = EndPaint(hwnd, &ps);
            if !painted {
                let _ = PostMessageW(hwnd, WM_APP_REPAINT, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }

        WM_APP_REPAINT => {
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }

        WM_MOUSEMOVE => {
            let (px, py) = lparam_xy(lparam);
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);

            with_runtime(|rt| {
                let scale = rt.state.popup_scale();
                let x = px_to_dip(px, scale);
                let y = px_to_dip(py, scale);
                handle_flyout_mouse_move(rt, x, y);
            });
            LRESULT(0)
        }

        WM_LBUTTONDOWN => {
            let (px, py) = lparam_xy(lparam);
            with_runtime(|rt| {
                let scale = rt.state.popup_scale();
                let x = px_to_dip(px, scale);
                let y = px_to_dip(py, scale);
                handle_flyout_mouse_down(rt, x, y);
            });
            LRESULT(0)
        }

        WM_LBUTTONUP => {
            let (px, py) = lparam_xy(lparam);
            with_runtime(|rt| {
                let scale = rt.state.popup_scale();
                let x = px_to_dip(px, scale);
                let y = px_to_dip(py, scale);
                handle_flyout_mouse_up(rt, x, y);
            });
            LRESULT(0)
        }

        WM_LBUTTONDBLCLK => {
            let (_px, py) = lparam_xy(lparam);
            with_runtime(|rt| {
                let scale = rt.state.popup_scale();
                let y = px_to_dip(py, scale);
                let activate = if let PopupKind::DesktopContext {
                    items,
                    last_click_item,
                    ..
                } = &rt.state.popup
                {
                    Renderer::menu_item_at(items, y)
                        .filter(|&i| *last_click_item == Some(i) || last_click_item.is_none())
                        .and_then(|i| items.get(i))
                        .filter(|it| it.enabled)
                        .and_then(|it| match &it.action {
                            MenuAction::TrayOverflowApp(entry) => {
                                Some((entry.pid, entry.exe_path.clone()))
                            }
                            _ => None,
                        })
                } else {
                    None
                };
                if let Some((pid, exe_path)) = activate {
                    close_popup(rt);
                    shell::activate_tray_app(pid, &exe_path);
                }
            });
            LRESULT(0)
        }

        WM_RBUTTONUP => {
            let (px, py) = lparam_xy(lparam);
            with_runtime(|rt| {
                let scale = rt.state.popup_scale();
                let x = px_to_dip(px, scale);
                let y = px_to_dip(py, scale);
                if matches!(rt.state.popup, PopupKind::ControlCenter { .. }) {
                    if let Some(zone) = control_center_hold_zone(x, y) {
                        open_cc_native_panel(rt, zone);
                    }
                    return;
                }

                let tray_target = if let PopupKind::DesktopContext { items, .. } = &rt.state.popup {
                    Renderer::menu_item_at(items, y).and_then(|idx| {
                        items.get(idx).and_then(|it| match &it.action {
                            MenuAction::TrayOverflowApp(entry) => Some((idx, entry.clone())),
                            _ => None,
                        })
                    })
                } else {
                    None
                };
                if let Some((idx, fallback_entry)) = tray_target {
                    let fresh_entry = rt
                        .state
                        .status
                        .tray_icons
                        .iter()
                        .find(|t| t.reg_key == fallback_entry.reg_key)
                        .cloned()
                        .unwrap_or(fallback_entry);
                    let ctx_items = build_tray_item_context_menu(&fresh_entry);
                    let (sw_dip, sh_dip) = rt.renderer.measure_menu_items(&ctx_items);
                    if let PopupKind::DesktopContext {
                        hover_item,
                        submenu_open,
                        hover_subitem,
                        context_items,
                        ..
                    } = &mut rt.state.popup
                    {
                        *hover_item = Some(idx);
                        *submenu_open = Some(idx);
                        *hover_subitem = None;
                        *context_items = ctx_items;
                    }
                    let mut fly_rc = RECT::default();
                    let _ = GetWindowRect(rt.state.flyout_hwnd, &mut fly_rc);
                    position_submenu_at_screen(rt, fly_rc.left + px, fly_rc.top + py, sw_dip, sh_dip);
                    let _ = InvalidateRect(rt.state.flyout_hwnd, None, false);
                }
            });
            LRESULT(0)
        }

        WM_TIMER => {
            if wparam.0 == TIMER_CC_HOLD_ID {
                let _ = KillTimer(hwnd, TIMER_CC_HOLD_ID);
                with_runtime(|rt| {
                    let fired_zone = if let PopupKind::ControlCenter {
                        hold_target,
                        hold_fired,
                        ..
                    } = &mut rt.state.popup
                    {
                        if let Some(z) = hold_target.take() {
                            *hold_fired = true;
                            Some(z)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(zone) = fired_zone {
                        open_cc_native_panel(rt, zone);
                    }
                });
            }
            LRESULT(0)
        }

        WM_MOUSELEAVE => {
            with_runtime(|rt| {
                let mut changed = false;
                match &mut rt.state.popup {
                    PopupKind::Dropdown { hover_item, .. } => {
                        if hover_item.is_some() {
                            *hover_item = None;
                            changed = true;
                        }
                    }
                    PopupKind::DesktopContext {
                        hover_item,
                        submenu_open,
                        ..
                    } => {
                        let target = *submenu_open;
                        if *hover_item != target {
                            *hover_item = target;
                            changed = true;
                        }
                    }
                    PopupKind::ControlCenter { hover_target, .. } => {
                        if hover_target.is_some() {
                            *hover_target = None;
                            changed = true;
                        }
                    }
                    PopupKind::None => {}
                }
                if changed {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            });
            LRESULT(0)
        }

        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn submenu_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),

        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let painted = with_runtime(|rt| {
                rt.renderer.render_submenu(&rt.state);
            })
            .is_some();
            let _ = EndPaint(hwnd, &ps);
            if !painted {
                let _ = PostMessageW(hwnd, WM_APP_REPAINT, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }

        WM_APP_REPAINT => {
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }

        WM_MOUSEMOVE => {
            let (_px, py) = lparam_xy(lparam);
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
            with_runtime(|rt| {
                let y = px_to_dip(py, rt.state.popup_scale());
                match &mut rt.state.popup {
                    PopupKind::Dropdown {
                        menu_index,
                        submenu_open: Some(sub_idx),
                        hover_subitem,
                        ..
                    } => {
                        if let Some(items) = rt
                            .state
                            .left_menus
                            .get(*menu_index)
                            .and_then(|m| m.items.get(*sub_idx))
                            .map(|i| &i.submenu)
                        {
                            let next = Renderer::menu_item_at(items, y);
                            if *hover_subitem != next {
                                *hover_subitem = next;
                                let _ = InvalidateRect(hwnd, None, false);
                            }
                        }
                    }
                    PopupKind::DesktopContext {
                        items,
                        submenu_open: Some(sub_idx),
                        hover_subitem,
                        context_items,
                        ..
                    } => {
                        let sub_slice = if !context_items.is_empty() {
                            context_items.as_slice()
                        } else {
                            items.get(*sub_idx).map(|i| i.submenu.as_slice()).unwrap_or(&[])
                        };
                        let next = Renderer::menu_item_at(sub_slice, y);
                        if *hover_subitem != next {
                            *hover_subitem = next;
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                    }
                    _ => {}
                }
            });
            LRESULT(0)
        }

        WM_MOUSELEAVE => {
            with_runtime(|rt| {
                let mut changed = false;
                match &mut rt.state.popup {
                    PopupKind::Dropdown { hover_subitem, .. }
                    | PopupKind::DesktopContext { hover_subitem, .. } => {
                        if hover_subitem.is_some() {
                            *hover_subitem = None;
                            changed = true;
                        }
                    }
                    _ => {}
                }
                if changed {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            });
            LRESULT(0)
        }

        WM_LBUTTONUP => {
            let (_px, py) = lparam_xy(lparam);
            with_runtime(|rt| {
                let y = px_to_dip(py, rt.state.popup_scale());
                let action = match &rt.state.popup {
                    PopupKind::Dropdown {
                        menu_index,
                        submenu_open: Some(sub_idx),
                        ..
                    } => rt
                        .state
                        .left_menus
                        .get(*menu_index)
                        .and_then(|m| m.items.get(*sub_idx))
                        .and_then(|parent| {
                            Renderer::menu_item_at(&parent.submenu, y)
                                .and_then(|idx| parent.submenu.get(idx))
                                .filter(|it| it.enabled)
                                .map(|it| it.action.clone())
                        }),
                    PopupKind::DesktopContext {
                        items,
                        submenu_open: Some(sub_idx),
                        context_items,
                        ..
                    } => {
                        let sub_slice = if !context_items.is_empty() {
                            context_items.as_slice()
                        } else {
                            items.get(*sub_idx).map(|p| p.submenu.as_slice()).unwrap_or(&[])
                        };
                        Renderer::menu_item_at(sub_slice, y)
                            .and_then(|idx| sub_slice.get(idx))
                            .filter(|it| it.enabled)
                            .map(|it| it.action.clone())
                    }
                    _ => None,
                };
                if let Some(act) = action {
                    execute_menu_action(rt, act);
                }
            });
            LRESULT(0)
        }

        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn apply_popup_monitor_brightness(rt: &mut AppRuntime, val: f32) {
    let idx = rt.state.popup_monitor_idx;
    if let Some(bar) = rt.state.bars.get_mut(idx) {
        let applied = brightness::set_brightness(
            bar.hmonitor,
            bar.is_primary,
            val,
            bar.dimmer_hwnd,
            bar.left_px,
            bar.top_px,
            bar.width_px,
            bar.height_px,
        );
        bar.brightness = applied;
        if idx == 0 {
            rt.state.status.brightness = applied;
        }
    }
}

fn handle_flyout_mouse_move(rt: &mut AppRuntime, x: f32, y: f32) {
    let mut need_redraw = false;
    let mut open_submenu_y_and_size: Option<(f32, f32, f32)> = None;
    let mut drag_brightness_val: Option<f32> = None;

    match &mut rt.state.popup {
        PopupKind::Dropdown {
            menu_index,
            hover_item,
            submenu_open,
            hover_subitem,
        } => {
            if let Some(menu) = rt.state.left_menus.get(*menu_index) {
                let next = Renderer::menu_item_at(&menu.items, y);
                if *hover_item != next {
                    *hover_item = next;
                    need_redraw = true;
                }
                if let Some(idx) = next {
                    if let Some(parent) = menu.items.get(idx).filter(|i| !i.submenu.is_empty()) {
                        if *submenu_open != Some(idx) {
                            *submenu_open = Some(idx);
                            *hover_subitem = None;
                            let (sw, sh) = rt.renderer.measure_menu_items(&parent.submenu);
                            let y_off = Renderer::menu_item_y(&menu.items, idx);
                            open_submenu_y_and_size = Some((y_off, sw, sh));
                        }
                    } else if submenu_open.is_some() {
                        *submenu_open = None;
                        *hover_subitem = None;
                        unsafe {
                            let _ = ShowWindow(rt.state.submenu_hwnd, SW_HIDE);
                        }
                    }
                }
            }
        }
        PopupKind::DesktopContext {
            hover_item,
            submenu_open,
            hover_subitem,
            context_items,
            items,
            ..
        } => {
            let next = Renderer::menu_item_at(items, y);
            if !context_items.is_empty() {
                if let Some(idx) = next {
                    if let Some(parent) = items.get(idx).filter(|i| !i.submenu.is_empty()) {
                        context_items.clear();
                        *hover_item = Some(idx);
                        *submenu_open = Some(idx);
                        *hover_subitem = None;
                        need_redraw = true;
                        let (sw, sh) = rt.renderer.measure_menu_items(&parent.submenu);
                        let y_off = Renderer::menu_item_y(items, idx);
                        open_submenu_y_and_size = Some((y_off, sw, sh));
                    } else if *hover_item != *submenu_open {
                        *hover_item = *submenu_open;
                        need_redraw = true;
                    }
                }
            } else {
                if *hover_item != next {
                    *hover_item = next;
                    need_redraw = true;
                }
                if let Some(idx) = next {
                    if let Some(parent) = items.get(idx).filter(|i| !i.submenu.is_empty()) {
                        if *submenu_open != Some(idx) {
                            *submenu_open = Some(idx);
                            *hover_subitem = None;
                            let (sw, sh) = rt.renderer.measure_menu_items(&parent.submenu);
                            let y_off = Renderer::menu_item_y(items, idx);
                            open_submenu_y_and_size = Some((y_off, sw, sh));
                        }
                    } else if submenu_open.is_some() {
                        *submenu_open = None;
                        *hover_subitem = None;
                        unsafe {
                            let _ = ShowWindow(rt.state.submenu_hwnd, SW_HIDE);
                        }
                    }
                }
            }
        }
        PopupKind::ControlCenter {
            dragging_brightness,
            dragging_volume,
            hover_target,
            hold_target,
            ..
        } => {
            if *dragging_brightness {
                let val = ((x - CC_BRIGHTNESS_SLIDER.x) / CC_BRIGHTNESS_SLIDER.w).clamp(0.15, 1.0);
                drag_brightness_val = Some(val);
                need_redraw = true;
            } else if *dragging_volume {
                let val = ((x - CC_VOLUME_SLIDER.x) / CC_VOLUME_SLIDER.w).clamp(0.0, 1.0);
                rt.state.status.volume = val;
                rt.state.status.muted = val <= 0.005;
                audio::set_volume(val);
                need_redraw = true;
            } else {
                if hold_target.is_some() && control_center_hold_zone(x, y) != *hold_target {
                    *hold_target = None;
                    unsafe {
                        let _ = KillTimer(rt.state.flyout_hwnd, TIMER_CC_HOLD_ID);
                    }
                }
                let next = control_center_hit(x, y);
                if *hover_target != next {
                    *hover_target = next;
                    need_redraw = true;
                }
            }
        }
        PopupKind::None => {}
    }

    if let Some(val) = drag_brightness_val {
        apply_popup_monitor_brightness(rt, val);
    }

    if let Some((y_off, sw, sh)) = open_submenu_y_and_size {
        position_submenu_box(rt, y_off, sw, sh);
    }

    if need_redraw {
        unsafe {
            let _ = InvalidateRect(rt.state.flyout_hwnd, None, false);
        }
        if matches!(rt.state.popup, PopupKind::ControlCenter { dragging_volume: true, .. }) {
            invalidate_all_bars(&rt.state);
        }
    }
}

fn position_submenu_box(rt: &mut AppRuntime, y_off_dip: f32, sw_dip: f32, sh_dip: f32) {
    let scale = rt.state.popup_scale();
    let mut fly_rc = RECT::default();
    unsafe {
        let _ = GetWindowRect(rt.state.flyout_hwnd, &mut fly_rc);
    }
    let sw = dip_to_px(sw_dip, scale);
    let sh = dip_to_px(sh_dip, scale);
    let mut sx = fly_rc.right - dip_to_px(2.0, scale);
    if let Some(bar) = rt.state.popup_bar() {
        if sx + sw > bar.left_px + bar.width_px - 4 {
            sx = (fly_rc.left - sw + dip_to_px(2.0, scale)).max(bar.left_px + 4);
        }
    }
    let sy = fly_rc.top + dip_to_px(y_off_dip - 4.0, scale);
    unsafe {
        let _ = SetWindowPos(
            rt.state.submenu_hwnd,
            HWND_TOPMOST,
            sx,
            sy,
            sw,
            sh,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(rt.state.submenu_hwnd, None, false);
    }
}

fn position_submenu_at_screen(
    rt: &mut AppRuntime,
    screen_x_px: i32,
    screen_y_px: i32,
    sw_dip: f32,
    sh_dip: f32,
) {
    let scale = rt.state.popup_scale();
    let sw = dip_to_px(sw_dip, scale);
    let sh = dip_to_px(sh_dip, scale);
    let (sx, sy) = if let Some(bar) = rt.state.popup_bar() {
        let max_x = bar.left_px + bar.width_px - sw - 4;
        let max_y = bar.top_px + bar.height_px - sh - 4;
        let min_x = bar.left_px + 4;
        let min_y = bar.top_px + bar.bar_height_px + 2;
        let x = if screen_x_px + sw > bar.left_px + bar.width_px - 4 {
            (screen_x_px - sw).clamp(min_x, max_x.max(min_x))
        } else {
            screen_x_px.clamp(min_x, max_x.max(min_x))
        };
        let y = screen_y_px.clamp(min_y, max_y.max(min_y));
        (x, y)
    } else {
        (screen_x_px, screen_y_px)
    };
    unsafe {
        let _ = SetWindowPos(
            rt.state.submenu_hwnd,
            HWND_TOPMOST,
            sx,
            sy,
            sw,
            sh,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(rt.state.submenu_hwnd, None, false);
    }
}

fn handle_flyout_mouse_down(rt: &mut AppRuntime, x: f32, y: f32) {
    let mut set_b: Option<f32> = None;
    let mut set_v = false;
    let mut redraw_flyout = false;
    match &mut rt.state.popup {
        PopupKind::DesktopContext {
            hover_item,
            submenu_open,
            hover_subitem,
            last_click_item,
            context_items,
            items,
        } => {
            let clicked = Renderer::menu_item_at(items, y);
            *last_click_item = clicked;
            if !context_items.is_empty() {
                context_items.clear();
                *submenu_open = None;
                *hover_subitem = None;
                *hover_item = clicked;
                redraw_flyout = true;
                unsafe {
                    let _ = ShowWindow(rt.state.submenu_hwnd, SW_HIDE);
                }
            }
        }
        PopupKind::ControlCenter {
            dragging_brightness,
            dragging_volume,
            hold_target,
            hold_fired,
            ..
        } => {
            if CC_BRIGHTNESS_SLIDER.contains(x, y) {
                *dragging_brightness = true;
                *hold_target = None;
                unsafe {
                    let _ =
                        windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(rt.state.flyout_hwnd);
                }
                set_b = Some(((x - CC_BRIGHTNESS_SLIDER.x) / CC_BRIGHTNESS_SLIDER.w).clamp(0.15, 1.0));
            } else if CC_VOLUME_SLIDER.contains(x, y) {
                *dragging_volume = true;
                *hold_target = None;
                unsafe {
                    let _ =
                        windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(rt.state.flyout_hwnd);
                }
                let val = ((x - CC_VOLUME_SLIDER.x) / CC_VOLUME_SLIDER.w).clamp(0.0, 1.0);
                rt.state.status.volume = val;
                rt.state.status.muted = val <= 0.005;
                audio::set_volume(val);
                set_v = true;
            } else {
                *hold_target = control_center_hold_zone(x, y);
                *hold_fired = false;
                if hold_target.is_some() {
                    unsafe {
                        let _ = SetTimer(rt.state.flyout_hwnd, TIMER_CC_HOLD_ID, 450, None);
                    }
                }
            }
        }
        _ => {}
    }
    if redraw_flyout {
        unsafe {
            let _ = InvalidateRect(rt.state.flyout_hwnd, None, false);
        }
    }
    if let Some(val) = set_b {
        apply_popup_monitor_brightness(rt, val);
        unsafe {
            let _ = InvalidateRect(rt.state.flyout_hwnd, None, false);
        }
    }
    if set_v {
        unsafe {
            let _ = InvalidateRect(rt.state.flyout_hwnd, None, false);
        }
        invalidate_all_bars(&rt.state);
    }
}

fn handle_flyout_mouse_up(rt: &mut AppRuntime, x: f32, y: f32) {
    match &mut rt.state.popup {
        PopupKind::Dropdown { menu_index, .. } => {
            let idx_opt = rt.state.left_menus.get(*menu_index).and_then(|m| {
                Renderer::menu_item_at(&m.items, y)
                    .and_then(|idx| m.items.get(idx))
                    .filter(|it| it.enabled && it.submenu.is_empty())
                    .map(|it| it.action.clone())
            });
            if let Some(act) = idx_opt {
                execute_menu_action(rt, act);
            }
        }
        PopupKind::DesktopContext { items, .. } => {
            let act_opt = Renderer::menu_item_at(items, y)
                .and_then(|idx| items.get(idx))
                .filter(|it| {
                    it.enabled
                        && it.submenu.is_empty()
                        && !matches!(it.action, MenuAction::TrayOverflowApp(_))
                })
                .map(|it| it.action.clone());
            if let Some(act) = act_opt {
                execute_menu_action(rt, act);
            }
        }
        PopupKind::ControlCenter {
            dragging_brightness,
            dragging_volume,
            hold_target,
            hold_fired,
            ..
        } => {
            unsafe {
                let _ = KillTimer(rt.state.flyout_hwnd, TIMER_CC_HOLD_ID);
            }
            *hold_target = None;
            if *hold_fired {
                *hold_fired = false;
                return;
            }
            if *dragging_brightness || *dragging_volume {
                *dragging_brightness = false;
                *dragging_volume = false;
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                }
                return;
            }
            if CC_WIFI_RECT.contains(x, y) {
                if let Some(ctrl) = &rt.status_ctrl {
                    let _ = ctrl.tx.send(StatusCmd::ToggleWifi);
                }
            } else if CC_BT_RECT.contains(x, y) {
                if let Some(ctrl) = &rt.status_ctrl {
                    let _ = ctrl.tx.send(StatusCmd::ToggleBluetooth);
                }
            } else if CC_MUTE_BTN.contains(x, y) {
                rt.state.status.muted = audio::toggle_mute();
                unsafe {
                    let _ = InvalidateRect(rt.state.flyout_hwnd, None, false);
                }
                invalidate_all_bars(&rt.state);
            } else if CC_MEDIA_PREV.contains(x, y) {
                if let Some(ctrl) = &rt.status_ctrl {
                    let _ = ctrl.tx.send(StatusCmd::MediaPrev);
                }
            } else if CC_MEDIA_PLAY.contains(x, y) {
                if let Some(ctrl) = &rt.status_ctrl {
                    let _ = ctrl.tx.send(StatusCmd::MediaPlayPause);
                }
            } else if CC_MEDIA_NEXT.contains(x, y) {
                if let Some(ctrl) = &rt.status_ctrl {
                    let _ = ctrl.tx.send(StatusCmd::MediaNext);
                }
            }
        }
        PopupKind::None => {}
    }
    let _ = MenuItemEntry::separator;
}

fn control_center_hold_zone(x: f32, y: f32) -> Option<u32> {
    if CC_WIFI_RECT.contains(x, y) {
        Some(1)
    } else if CC_BT_RECT.contains(x, y) {
        Some(2)
    } else if CC_BRIGHTNESS_CARD.contains(x, y) && !CC_BRIGHTNESS_SLIDER.contains(x, y) {
        Some(3)
    } else if CC_VOLUME_CARD.contains(x, y) && !CC_VOLUME_SLIDER.contains(x, y) {
        Some(4)
    } else if CC_MEDIA_CARD.contains(x, y) {
        Some(5)
    } else {
        None
    }
}

fn open_cc_native_panel(rt: &mut AppRuntime, zone: u32) {
    let in_shell = rt.state.shell_mode == ShellMode::Shell;
    let mon_idx = rt.state.popup_monitor_idx;
    close_popup(rt);
    match zone {
        // ponytail: native Windows Wi-Fi flyout (SSID list + password prompt) over custom WLAN XML UI
        1 => {
            shell::open_shell_uri(if in_shell {
                "ms-settings:network-wifi"
            } else {
                "ms-availablenetworks:"
            });
            if !in_shell {
                arm_flyout_top_snap(rt, mon_idx);
            }
        }
        2 => shell::open_shell_uri("ms-settings:bluetooth"),
        3 => shell::open_shell_uri("ms-settings:display"),
        4 => shell::open_shell_uri("ms-settings:sound"),
        5 => shell::open_shell_uri("ms-settings:apps-volume"),
        _ => {}
    }
}

fn control_center_hit(x: f32, y: f32) -> Option<u32> {
    if CC_WIFI_RECT.contains(x, y) {
        Some(1)
    } else if CC_BT_RECT.contains(x, y) {
        Some(2)
    } else if CC_MEDIA_PREV.contains(x, y) {
        Some(5)
    } else if CC_MEDIA_PLAY.contains(x, y) {
        Some(6)
    } else if CC_MEDIA_NEXT.contains(x, y) {
        Some(7)
    } else {
        None
    }
}
