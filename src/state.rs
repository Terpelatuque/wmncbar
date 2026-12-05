use std::fs::OpenOptions;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::WM_USER;

pub const WM_APP_APPBAR: u32 = WM_USER + 10;
pub const WM_APP_MENU_UPDATED: u32 = WM_USER + 11;
pub const WM_APP_STATUS_UPDATED: u32 = WM_USER + 12;
pub const WM_APP_FOREGROUND: u32 = WM_USER + 13;
pub const WM_APP_DESKTOP_CONTEXT: u32 = WM_USER + 14;
pub const WM_APP_REPAINT: u32 = WM_USER + 16;

pub const HOTKEY_PANIC_RESTORE: i32 = 1001;
pub const HOTKEY_RUN_DIALOG: i32 = 1002;
pub const HOTKEY_FILE_EXPLORER: i32 = 1003;
pub const HOTKEY_MOVE_NEXT_MON: i32 = 1004;

pub const TIMER_CLOCK_ID: usize = 1;
pub const TIMER_FULLSCREEN_ID: usize = 2;
pub const TIMER_EXPLORER_REBIND_ID: usize = 3;
pub const TIMER_CC_HOLD_ID: usize = 4;
pub const TIMER_SNAP_FLYOUT_ID: usize = 5;

pub const BAR_CLASS_NAME: &str = "WnMcBarWindowClass";
pub const FLYOUT_CLASS_NAME: &str = "WnMcFlyoutWindowClass";
pub const DESKTOP_CLASS_NAME: &str = "WnMcDesktopWindowClass";
pub const DIMMER_CLASS_NAME: &str = "WnMcDimmerWindowClass";

static LOG_ENABLED: AtomicBool = AtomicBool::new(false);

pub fn enable_logging(enabled: bool) {
    LOG_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn log_msg(msg: &str) {
    if !LOG_ENABLED.load(Ordering::Relaxed) && !cfg!(debug_assertions) {
        return;
    }
    let path = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("wnmcbar.log")))
        .unwrap_or_else(|| std::path::PathBuf::from("wnmcbar.log"));
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{msg}");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartIconStyle {
    BentoGrid,
    Clover,
    Apple,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconBitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>, // 32bpp PBGRA
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayIconEntry {
    pub reg_key: String,
    pub pid: u32,
    pub app_name: String,
    pub exe_path: String,
    pub promoted: bool,
    pub icon: Option<IconBitmap>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellMode {
    HideTaskbar,
    Companion,
    Shell,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuAction {
    AppleAbout,
    AppleSettings,
    AppleTaskManager,
    AppleRunDialog,
    AppleFileExplorer,
    AppleSetMode(ShellMode),
    AppleToggleTopFlyouts,
    AppleToggleStartup,
    StartIconPickFile,
    StartIconSetStyle(StartIconStyle),
    AppleSleep,
    AppleConfirmRestart,
    AppleConfirmShutdown,
    AppleLockScreen,
    AppleLogOut,
    AppleQuit,

    AppMinimize,
    AppMaximizeRestore,
    AppBringToFront,
    AppClose,
    AppForceQuit,

    Win32Command {
        target_hwnd: isize,
        cmd_id: u32,
    },
    UiaInvoke {
        target_hwnd: isize,
        runtime_id: Vec<i32>,
    },
    FallbackShortcut {
        target_hwnd: isize,
        vk: u16,
        ctrl: bool,
        shift: bool,
        alt: bool,
    },
    WindowFocus(isize),
    WindowMoveNextMonitor,
    WindowShowDesktop,

    DesktopTerminal,
    DesktopDisplaySettings,
    DesktopPersonalize,
    TrayActivate {
        pid: u32,
        exe_path: String,
    },
    TrayOverflowApp(TrayIconEntry),
    TrayTogglePromote {
        reg_key: String,
        promoted: bool,
    },
    TrayQuitProcess(u32),
    NoOp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItemEntry {
    pub label: String,
    pub shortcut: Option<String>,
    pub enabled: bool,
    pub checked: bool,
    pub is_separator: bool,
    pub action: MenuAction,
    pub submenu: Vec<MenuItemEntry>,
    pub icon: Option<IconBitmap>,
}

impl MenuItemEntry {
    pub fn item(label: impl Into<String>, action: MenuAction) -> Self {
        Self {
            label: label.into(),
            shortcut: None,
            enabled: true,
            checked: false,
            is_separator: false,
            action,
            submenu: Vec::new(),
            icon: None,
        }
    }

    pub fn with_shortcut(mut self, sc: impl Into<String>) -> Self {
        self.shortcut = Some(sc.into());
        self
    }

    pub fn with_checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn with_submenu(mut self, submenu: Vec<MenuItemEntry>) -> Self {
        self.submenu = submenu;
        self
    }

    pub fn with_icon(mut self, icon: Option<IconBitmap>) -> Self {
        self.icon = icon;
        self
    }

    pub fn separator() -> Self {
        Self {
            label: String::new(),
            shortcut: None,
            enabled: false,
            checked: false,
            is_separator: true,
            action: MenuAction::NoOp,
            submenu: Vec::new(),
            icon: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DipRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl DipRect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Debug, Clone)]
pub struct TopMenu {
    pub label: String,
    pub is_apple: bool,
    pub is_bold: bool,
    pub items: Vec<MenuItemEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightItemKind {
    NowPlaying,
    TrayChevron,
    TrayPromoted(usize),
    Wifi,
    Battery,
    Volume,
    ControlCenter,
    Clock,
}

#[derive(Debug, Clone, Copy)]
pub struct RightBarItem {
    pub kind: RightItemKind,
    pub rect: DipRect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopupKind {
    None,
    Dropdown {
        menu_index: usize,
        hover_item: Option<usize>,
        submenu_open: Option<usize>,
        hover_subitem: Option<usize>,
    },
    DesktopContext {
        hover_item: Option<usize>,
        submenu_open: Option<usize>,
        hover_subitem: Option<usize>,
        last_click_item: Option<usize>,
        context_items: Vec<MenuItemEntry>,
        items: Vec<MenuItemEntry>,
    },
    ControlCenter {
        dragging_brightness: bool,
        dragging_volume: bool,
        hover_target: Option<u32>,
        hold_target: Option<u32>,
        hold_fired: bool,
    },
}

#[derive(Debug, Clone)]
pub struct SystemStatusSnapshot {
    pub volume: f32,
    pub muted: bool,
    pub brightness: f32,
    pub wifi_enabled: bool,
    pub wifi_connected: bool,
    pub wifi_ssid: String,
    pub bluetooth_enabled: bool,
    pub has_battery: bool,
    pub battery_percent: u8,
    pub battery_charging: bool,
    pub media_active: bool,
    pub media_title: String,
    pub media_artist: String,
    pub media_playing: bool,
    pub tray_icons: Vec<TrayIconEntry>,
}

impl Default for SystemStatusSnapshot {
    fn default() -> Self {
        Self {
            volume: 0.5,
            muted: false,
            brightness: 0.8,
            wifi_enabled: true,
            wifi_connected: false,
            wifi_ssid: String::from("Wi-Fi"),
            bluetooth_enabled: false,
            has_battery: false,
            battery_percent: 100,
            battery_charging: false,
            media_active: false,
            media_title: String::new(),
            media_artist: String::new(),
            media_playing: false,
            tray_icons: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppMenuSnapshot {
    pub target_hwnd: isize,
    pub app_name: String,
    pub menus: Vec<TopMenu>,
}

pub struct MonitorBar {
    pub hmonitor: isize,
    pub is_primary: bool,
    pub bar_hwnd: HWND,
    pub dimmer_hwnd: HWND,
    pub dpi: u32,
    pub scale: f32,
    pub left_px: i32,
    pub top_px: i32,
    pub width_px: i32,
    pub height_px: i32,
    pub bar_height_px: i32,
    pub brightness: f32,
    pub appbar_registered: bool,
    pub hidden_for_fullscreen: bool,
    pub revealed_by_cursor: bool,
    pub original_work_area: windows::Win32::Foundation::RECT,
    pub left_rects: Vec<DipRect>,
    pub right_items: Vec<RightBarItem>,
    pub hover_left_idx: Option<usize>,
    pub hover_right_kind: Option<RightItemKind>,
}

impl Default for MonitorBar {
    fn default() -> Self {
        Self {
            hmonitor: 0,
            is_primary: true,
            bar_hwnd: HWND::default(),
            dimmer_hwnd: HWND::default(),
            dpi: 96,
            scale: 1.0,
            left_px: 0,
            top_px: 0,
            width_px: 1920,
            height_px: 1080,
            bar_height_px: 28,
            brightness: 0.8,
            appbar_registered: false,
            hidden_for_fullscreen: false,
            revealed_by_cursor: false,
            original_work_area: Default::default(),
            left_rects: Vec::new(),
            right_items: Vec::new(),
            hover_left_idx: None,
            hover_right_kind: None,
        }
    }
}

pub struct AppState {
    pub bar_hwnd: HWND,
    pub flyout_hwnd: HWND,
    pub submenu_hwnd: HWND,
    pub desktop_hwnd: HWND,
    pub dimmer_hwnd: HWND,
    pub bars: Vec<MonitorBar>,
    pub active_monitor_idx: usize,
    pub popup_monitor_idx: usize,
    pub is_dark: bool,
    pub shell_mode: ShellMode,
    pub top_flyouts: bool,
    pub snap_flyout_ticks: u8,
    pub start_icon_style: StartIconStyle,
    pub custom_start_icon: Option<IconBitmap>,
    pub in_position_bar: bool,
    pub saved_taskbar_state: Option<u32>,

    pub active_hwnd: isize,
    pub active_app_name: String,
    pub extracted_menus: Vec<TopMenu>,
    pub left_menus: Vec<TopMenu>,
    pub popup: PopupKind,

    pub status: SystemStatusSnapshot,
    pub clock_text: String,

    pub mouse_hook: windows::Win32::UI::WindowsAndMessaging::HHOOK,
    pub win_event_hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
}

impl AppState {
    pub fn bar_index_by_hwnd(&self, hwnd: HWND) -> Option<usize> {
        self.bars.iter().position(|b| b.bar_hwnd == hwnd)
    }

    pub fn popup_bar(&self) -> Option<&MonitorBar> {
        self.bars
            .get(self.popup_monitor_idx)
            .or_else(|| self.bars.first())
    }

    pub fn popup_scale(&self) -> f32 {
        self.popup_bar().map(|b| b.scale).unwrap_or(1.0)
    }

    pub fn popup_dpi(&self) -> u32 {
        self.popup_bar().map(|b| b.dpi).unwrap_or(96)
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            bar_hwnd: HWND::default(),
            flyout_hwnd: HWND::default(),
            submenu_hwnd: HWND::default(),
            desktop_hwnd: HWND::default(),
            dimmer_hwnd: HWND::default(),
            bars: Vec::new(),
            active_monitor_idx: 0,
            popup_monitor_idx: 0,
            is_dark: true,
            shell_mode: ShellMode::HideTaskbar,
            top_flyouts: true,
            snap_flyout_ticks: 0,
            start_icon_style: StartIconStyle::BentoGrid,
            custom_start_icon: None,
            in_position_bar: false,
            saved_taskbar_state: None,

            active_hwnd: 0,
            active_app_name: String::from("Desktop"),
            extracted_menus: Vec::new(),
            left_menus: Vec::new(),
            popup: PopupKind::None,

            status: SystemStatusSnapshot::default(),
            clock_text: String::new(),

            mouse_hook: Default::default(),
            win_event_hook: Default::default(),
        }
    }
}
