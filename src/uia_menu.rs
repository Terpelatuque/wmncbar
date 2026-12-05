use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use windows::core::{BSTR, VARIANT};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationCondition, IUIAutomationElement,
    IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern, TreeScope_Children,
    TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_ControlTypePropertyId,
    UIA_ExpandCollapsePatternId, UIA_InvokePatternId, UIA_MenuBarControlTypeId,
    UIA_MenuItemControlTypeId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetMenu, GetMenuItemCount, GetMenuItemInfoW, GetMenuStringW,
    GetSubMenu, GetWindow, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, PostMessageW, GWL_EXSTYLE, GW_OWNER, MENUITEMINFOW, MFS_CHECKED,
    MFS_DISABLED, MFT_SEPARATOR, MIIM_ID, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU, MIIM_TYPE,
    WS_EX_TOOLWINDOW,
};

use crate::shell::is_startup_enabled;
use crate::state::{
    AppMenuSnapshot, AppState, MenuAction, MenuItemEntry, ShellMode, StartIconStyle, TopMenu,
    TrayIconEntry, WM_APP_MENU_UPDATED,
};
use crate::theme::{split_menu_label_shortcut, strip_mnemonic};

pub enum MenuWorkerCmd {
    Extract(isize),
    InvokeUia {
        target_hwnd: isize,
        runtime_id: Vec<i32>,
    },
}

pub struct MenuWorker {
    pub tx: Sender<MenuWorkerCmd>,
    pub latest: Arc<Mutex<Option<AppMenuSnapshot>>>,
}

impl MenuWorker {
    pub fn start(bar_hwnd: HWND) -> Self {
        let (tx, rx): (Sender<MenuWorkerCmd>, Receiver<MenuWorkerCmd>) = mpsc::channel();
        let latest = Arc::new(Mutex::new(None));
        let latest_bg = Arc::clone(&latest);
        let bar_raw = bar_hwnd.0 as isize;

        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let uia: Option<IUIAutomation> = unsafe {
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
            };
            let bar = HWND(bar_raw as *mut c_void);

            while let Ok(mut cmd) = rx.recv() {
                // Coalesce burst foreground switches so we only extract the latest target window
                while let Ok(next_cmd) = rx.try_recv() {
                    match (&cmd, &next_cmd) {
                        (MenuWorkerCmd::Extract(_), MenuWorkerCmd::Extract(_)) => cmd = next_cmd,
                        (MenuWorkerCmd::InvokeUia { .. }, _) => {
                            if let (Some(ref auto), MenuWorkerCmd::InvokeUia { target_hwnd, runtime_id }) =
                                (&uia, cmd)
                            {
                                invoke_uia_item(auto, target_hwnd, &runtime_id);
                            }
                            cmd = next_cmd;
                        }
                        _ => cmd = next_cmd,
                    }
                }

                match cmd {
                    MenuWorkerCmd::Extract(target_raw) => {
                        let snap = extract_for_window(uia.as_ref(), target_raw);
                        if let Ok(mut guard) = latest_bg.lock() {
                            *guard = Some(snap);
                        }
                        if !bar.0.is_null() {
                            unsafe {
                                let _ = PostMessageW(bar, WM_APP_MENU_UPDATED, WPARAM(0), LPARAM(0));
                            }
                        }
                    }
                    MenuWorkerCmd::InvokeUia { target_hwnd, runtime_id } => {
                        if let Some(ref auto) = uia {
                            invoke_uia_item(auto, target_hwnd, &runtime_id);
                        }
                    }
                }
            }

            unsafe {
                CoUninitialize();
            }
        });

        Self { tx, latest }
    }
}

pub fn get_friendly_app_name(hwnd_raw: isize) -> String {
    if hwnd_raw == 0 {
        return String::from("Desktop");
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return String::from("Desktop");
        }
        let mut cls = [0u16; 64];
        let clen = GetClassNameW(hwnd, &mut cls) as usize;
        let cls_name = String::from_utf16_lossy(&cls[..clen]);
        if matches!(cls_name.as_str(), "Progman" | "WorkerW" | "WnMcDesktopWindowClass") {
            return String::from("Desktop");
        }

        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            if let Ok(proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut buf = [0u16; 512];
                let mut size = buf.len() as u32;
                let ok = QueryFullProcessImageNameW(
                    proc,
                    PROCESS_NAME_WIN32,
                    windows::core::PWSTR(buf.as_mut_ptr()),
                    &mut size,
                );
                let _ = windows::Win32::Foundation::CloseHandle(proc);
                if ok.is_ok() && size > 0 {
                    let full = String::from_utf16_lossy(&buf[..size as usize]);
                    if let Some(fname) = std::path::Path::new(&full)
                        .file_stem()
                        .and_then(|s| s.to_str())
                    {
                        return map_friendly_exe_name(fname);
                    }
                }
            }
        }

        let mut title = [0u16; 128];
        let tlen = GetWindowTextW(hwnd, &mut title) as usize;
        if tlen > 0 {
            return String::from_utf16_lossy(&title[..tlen]);
        }
    }
    String::from("Application")
}

fn map_friendly_exe_name(stem: &str) -> String {
    match stem.to_ascii_lowercase().as_str() {
        "explorer" => String::from("Explorer"),
        "code" => String::from("Code"),
        "chrome" => String::from("Chrome"),
        "msedge" => String::from("Edge"),
        "firefox" => String::from("Firefox"),
        "windowsterminal" | "wt" => String::from("Terminal"),
        "powershell" | "pwsh" => String::from("PowerShell"),
        "notepad" => String::from("Notepad"),
        "taskmgr" => String::from("Task Manager"),
        "spotify" => String::from("Spotify"),
        "discord" => String::from("Discord"),
        _ => {
            let mut c = stem.chars();
            match c.next() {
                None => String::from("Application"),
                Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
            }
        }
    }
}

fn extract_for_window(uia: Option<&IUIAutomation>, target_raw: isize) -> AppMenuSnapshot {
    let app_name = get_friendly_app_name(target_raw);
    if target_raw == 0 || app_name == "Desktop" {
        return AppMenuSnapshot {
            target_hwnd: target_raw,
            app_name: String::from("Desktop"),
            menus: build_fallback_menus(0, true),
        };
    }

    let hwnd = HWND(target_raw as *mut c_void);
    let win32_menus = unsafe { extract_win32_hmenu(hwnd, target_raw) };
    if !win32_menus.is_empty() {
        return AppMenuSnapshot {
            target_hwnd: target_raw,
            app_name,
            menus: win32_menus,
        };
    }

    if let Some(auto) = uia {
        let uia_menus = extract_uia_menus(auto, hwnd, target_raw);
        if !uia_menus.is_empty() {
            return AppMenuSnapshot {
                target_hwnd: target_raw,
                app_name,
                menus: uia_menus,
            };
        }
    }

    AppMenuSnapshot {
        target_hwnd: target_raw,
        app_name,
        menus: build_fallback_menus(target_raw, false),
    }
}

unsafe fn extract_win32_hmenu(hwnd: HWND, target_raw: isize) -> Vec<TopMenu> {
    let hmenu = GetMenu(hwnd);
    if hmenu.0.is_null() {
        return Vec::new();
    }
    let count = GetMenuItemCount(hmenu);
    if count <= 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..count.min(10) {
        let mut buf = [0u16; 128];
        let len = GetMenuStringW(hmenu, i as u32, Some(&mut buf), windows::Win32::UI::WindowsAndMessaging::MF_BYPOSITION);
        if len <= 0 {
            continue;
        }
        let label = strip_mnemonic(&String::from_utf16_lossy(&buf[..len as usize]));
        if label.is_empty() {
            continue;
        }
        let sub = GetSubMenu(hmenu, i);
        let items = if !sub.0.is_null() {
            read_hmenu_items(sub, target_raw, 0)
        } else {
            Vec::new()
        };
        out.push(TopMenu {
            label,
            is_apple: false,
            is_bold: false,
            items,
        });
    }
    out
}

unsafe fn read_hmenu_items(
    hmenu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    target_raw: isize,
    depth: u8,
) -> Vec<MenuItemEntry> {
    if depth > 1 {
        return Vec::new();
    }
    let count = GetMenuItemCount(hmenu);
    if count <= 0 {
        return Vec::new();
    }
    let mut items = Vec::new();
    for i in 0..count.min(26) {
        let mut text_buf = [0u16; 160];
        let mut mii = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_ID | MIIM_STATE | MIIM_TYPE | MIIM_SUBMENU | MIIM_STRING,
            dwTypeData: windows::core::PWSTR(text_buf.as_mut_ptr()),
            cch: text_buf.len() as u32,
            ..Default::default()
        };
        if GetMenuItemInfoW(hmenu, i as u32, true, &mut mii).is_err() {
            continue;
        }
        if (mii.fType & MFT_SEPARATOR).0 != 0 {
            items.push(MenuItemEntry::separator());
            continue;
        }
        let len = text_buf.iter().position(|&c| c == 0).unwrap_or(0);
        if len == 0 {
            continue;
        }
        let raw = String::from_utf16_lossy(&text_buf[..len]);
        let (label, shortcut) = split_menu_label_shortcut(&raw);
        if label.is_empty() {
            continue;
        }
        let enabled = (mii.fState & MFS_DISABLED).0 == 0;
        let checked = (mii.fState & MFS_CHECKED).0 != 0;
        let submenu = if !mii.hSubMenu.0.is_null() {
            read_hmenu_items(mii.hSubMenu, target_raw, depth + 1)
        } else {
            Vec::new()
        };
        let mut entry = MenuItemEntry::item(
            label,
            if submenu.is_empty() {
                MenuAction::Win32Command {
                    target_hwnd: target_raw,
                    cmd_id: mii.wID,
                }
            } else {
                MenuAction::NoOp
            },
        )
        .with_enabled(enabled)
        .with_checked(checked)
        .with_submenu(submenu);
        if let Some(sc) = shortcut {
            entry = entry.with_shortcut(sc);
        }
        items.push(entry);
    }
    items
}

fn extract_uia_menus(auto: &IUIAutomation, hwnd: HWND, target_raw: isize) -> Vec<TopMenu> {
    unsafe {
        let Ok(root) = auto.ElementFromHandle(hwnd) else {
            return Vec::new();
        };
        let Ok(mb_cond): windows::core::Result<IUIAutomationCondition> =
            auto.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_MenuBarControlTypeId.0))
        else {
            return Vec::new();
        };
        let Ok(bars) = root.FindAll(TreeScope_Descendants, &mb_cond) else {
            return Vec::new();
        };
        let bar_count = bars.Length().unwrap_or(0);
        let mut chosen_bar: Option<IUIAutomationElement> = None;
        for i in 0..bar_count {
            if let Ok(b) = bars.GetElement(i) {
                let auto_id = b
                    .CurrentAutomationId()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                if auto_id != "SystemMenuBar" {
                    chosen_bar = Some(b);
                    break;
                }
            }
        }
        let Some(mb) = chosen_bar else {
            return Vec::new();
        };

        let Ok(item_cond) = auto.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(UIA_MenuItemControlTypeId.0),
        ) else {
            return Vec::new();
        };
        let Ok(top_items) = mb.FindAll(TreeScope_Children, &item_cond) else {
            return Vec::new();
        };
        let count = top_items.Length().unwrap_or(0).min(10);
        let mut out = Vec::new();
        for i in 0..count {
            let Ok(el) = top_items.GetElement(i) else { continue };
            let name = el.CurrentName().map(|s| strip_mnemonic(&s.to_string())).unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let rt_id = get_runtime_id(&el);
            let mut sub_entries = Vec::new();
            if let Ok(children) = el.FindAll(TreeScope_Children, &item_cond) {
                let c_len = children.Length().unwrap_or(0).min(24);
                for j in 0..c_len {
                    if let Ok(ch) = children.GetElement(j) {
                        let cname = ch.CurrentName().map(|s| strip_mnemonic(&s.to_string())).unwrap_or_default();
                        if cname.is_empty() {
                            continue;
                        }
                        let ch_rt = get_runtime_id(&ch);
                        let enabled = ch.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(true);
                        sub_entries.push(
                            MenuItemEntry::item(
                                cname,
                                MenuAction::UiaInvoke {
                                    target_hwnd: target_raw,
                                    runtime_id: ch_rt,
                                },
                            )
                            .with_enabled(enabled),
                        );
                    }
                }
            }
            if sub_entries.is_empty() && !rt_id.is_empty() {
                sub_entries.push(MenuItemEntry::item(
                    format!("Open {name} in App"),
                    MenuAction::UiaInvoke {
                        target_hwnd: target_raw,
                        runtime_id: rt_id,
                    },
                ));
            }
            out.push(TopMenu {
                label: name,
                is_apple: false,
                is_bold: false,
                items: sub_entries,
            });
        }
        out
    }
}

unsafe fn get_runtime_id(el: &IUIAutomationElement) -> Vec<i32> {
    let Ok(sa) = el.GetRuntimeId() else {
        return Vec::new();
    };
    if sa.is_null() {
        return Vec::new();
    }
    let lbound = windows::Win32::System::Ole::SafeArrayGetLBound(sa, 1).unwrap_or(0);
    let ubound = windows::Win32::System::Ole::SafeArrayGetUBound(sa, 1).unwrap_or(-1);
    let mut out = Vec::new();
    for idx in lbound..=ubound {
        let mut val = 0i32;
        if windows::Win32::System::Ole::SafeArrayGetElement(
            sa,
            &idx,
            &mut val as *mut i32 as *mut c_void,
        )
        .is_ok()
        {
            out.push(val);
        }
    }
    let _ = windows::Win32::System::Ole::SafeArrayDestroy(sa);
    out
}

fn invoke_uia_item(auto: &IUIAutomation, target_raw: isize, runtime_id: &[i32]) {
    if runtime_id.is_empty() {
        return;
    }
    unsafe {
        let hwnd = HWND(target_raw as *mut c_void);
        let Ok(root) = auto.ElementFromHandle(hwnd) else { return };
        let Ok(item_cond) = auto.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(UIA_MenuItemControlTypeId.0),
        ) else {
            return;
        };
        let Ok(all) = root.FindAll(TreeScope_Descendants, &item_cond) else {
            return;
        };
        let len = all.Length().unwrap_or(0);
        for i in 0..len {
            if let Ok(el) = all.GetElement(i) {
                if get_runtime_id(&el) == runtime_id {
                    if let Ok(inv) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                        let _ = inv.Invoke();
                    } else if let Ok(exp) =
                        el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
                    {
                        let _ = exp.Expand();
                    }
                    break;
                }
            }
        }
        // Keep unused imports clean if needed
        let _ = (UIA_AutomationIdPropertyId, std::mem::size_of::<BSTR>());
    }
}

fn build_fallback_menus(target_raw: isize, is_desktop: bool) -> Vec<TopMenu> {
    let mut file_items = vec![
        MenuItemEntry::item("New Explorer Window", MenuAction::AppleFileExplorer)
            .with_shortcut("Ctrl+Alt+E"),
        MenuItemEntry::item("Run Command...", MenuAction::AppleRunDialog)
            .with_shortcut("Ctrl+Alt+R"),
    ];
    if !is_desktop {
        file_items.push(MenuItemEntry::separator());
        file_items.push(
            MenuItemEntry::item("Close Window", MenuAction::AppClose).with_shortcut("Alt+F4"),
        );
    }

    let edit_items = if is_desktop {
        vec![MenuItemEntry::item("Open Terminal", MenuAction::DesktopTerminal)]
    } else {
        vec![
            MenuItemEntry::item(
                "Undo",
                MenuAction::FallbackShortcut {
                    target_hwnd: target_raw,
                    vk: b'Z' as u16,
                    ctrl: true,
                    shift: false,
                    alt: false,
                },
            )
            .with_shortcut("Ctrl+Z"),
            MenuItemEntry::separator(),
            MenuItemEntry::item(
                "Cut",
                MenuAction::FallbackShortcut {
                    target_hwnd: target_raw,
                    vk: b'X' as u16,
                    ctrl: true,
                    shift: false,
                    alt: false,
                },
            )
            .with_shortcut("Ctrl+X"),
            MenuItemEntry::item(
                "Copy",
                MenuAction::FallbackShortcut {
                    target_hwnd: target_raw,
                    vk: b'C' as u16,
                    ctrl: true,
                    shift: false,
                    alt: false,
                },
            )
            .with_shortcut("Ctrl+C"),
            MenuItemEntry::item(
                "Paste",
                MenuAction::FallbackShortcut {
                    target_hwnd: target_raw,
                    vk: b'V' as u16,
                    ctrl: true,
                    shift: false,
                    alt: false,
                },
            )
            .with_shortcut("Ctrl+V"),
            MenuItemEntry::separator(),
            MenuItemEntry::item(
                "Select All",
                MenuAction::FallbackShortcut {
                    target_hwnd: target_raw,
                    vk: b'A' as u16,
                    ctrl: true,
                    shift: false,
                    alt: false,
                },
            )
            .with_shortcut("Ctrl+A"),
        ]
    };

    vec![
        TopMenu {
            label: String::from("File"),
            is_apple: false,
            is_bold: false,
            items: file_items,
        },
        TopMenu {
            label: String::from("Edit"),
            is_apple: false,
            is_bold: false,
            items: edit_items,
        },
    ]
}

pub fn rebuild_left_menus(state: &mut AppState) {
    let mut menus = Vec::new();
    menus.push(build_apple_menu(state));
    menus.push(build_active_app_menu(state));

    let mut has_window_menu = false;
    for m in &state.extracted_menus {
        if m.label.eq_ignore_ascii_case("Window") {
            let mut merged = m.items.clone();
            merged.push(MenuItemEntry::separator());
            merged.extend(build_window_switcher_items(state));
            menus.push(TopMenu {
                label: m.label.clone(),
                is_apple: false,
                is_bold: false,
                items: merged,
            });
            has_window_menu = true;
        } else {
            menus.push(m.clone());
        }
    }

    if !has_window_menu {
        menus.push(TopMenu {
            label: String::from("Window"),
            is_apple: false,
            is_bold: false,
            items: build_window_switcher_items(state),
        });
    }

    state.left_menus = menus;
}

fn build_apple_menu(state: &AppState) -> TopMenu {
    let items = vec![
        MenuItemEntry::item("About This PC", MenuAction::AppleAbout),
        MenuItemEntry::item("System Settings...", MenuAction::AppleSettings),
        MenuItemEntry::item("Task Manager...", MenuAction::AppleTaskManager),
        MenuItemEntry::separator(),
        MenuItemEntry::item("Run Command...", MenuAction::AppleRunDialog).with_shortcut("Ctrl+Alt+R"),
        MenuItemEntry::item("Open File Explorer", MenuAction::AppleFileExplorer)
            .with_shortcut("Ctrl+Alt+E"),
        MenuItemEntry::separator(),
        MenuItemEntry::item("Start Icon", MenuAction::NoOp).with_submenu(vec![
            MenuItemEntry::item(
                "Choose Custom Icon... (*.ico, *.png)",
                MenuAction::StartIconPickFile,
            )
            .with_checked(state.start_icon_style == StartIconStyle::Custom),
            MenuItemEntry::separator(),
            MenuItemEntry::item(
                "Bento Grid (Default)",
                MenuAction::StartIconSetStyle(StartIconStyle::BentoGrid),
            )
            .with_checked(state.start_icon_style == StartIconStyle::BentoGrid),
            MenuItemEntry::item(
                "Command Clover (⌘)",
                MenuAction::StartIconSetStyle(StartIconStyle::Clover),
            )
            .with_checked(state.start_icon_style == StartIconStyle::Clover),
            MenuItemEntry::item(
                "Classic Apple",
                MenuAction::StartIconSetStyle(StartIconStyle::Apple),
            )
            .with_checked(state.start_icon_style == StartIconStyle::Apple),
        ]),
        MenuItemEntry::item("Taskbar & Shell Mode", MenuAction::NoOp).with_submenu(vec![
            MenuItemEntry::item(
                "Hide Taskbar (Keep Snap Layouts)",
                MenuAction::AppleSetMode(ShellMode::HideTaskbar),
            )
            .with_checked(state.shell_mode == ShellMode::HideTaskbar),
            MenuItemEntry::item(
                "Companion Mode (Show Taskbar)",
                MenuAction::AppleSetMode(ShellMode::Companion),
            )
            .with_shortcut("Ctrl+Alt+Shift+E")
            .with_checked(state.shell_mode == ShellMode::Companion),
            MenuItemEntry::item(
                "Full Shell Mode (Stop Explorer)",
                MenuAction::AppleSetMode(ShellMode::Shell),
            )
            .with_checked(state.shell_mode == ShellMode::Shell),
            MenuItemEntry::separator(),
            MenuItemEntry::item(
                "Windows Controls & Taskbar at Top",
                MenuAction::AppleToggleTopFlyouts,
            )
            .with_checked(state.top_flyouts),
        ]),
        MenuItemEntry::item("Launch at Login", MenuAction::AppleToggleStartup)
            .with_checked(is_startup_enabled()),
        MenuItemEntry::separator(),
        MenuItemEntry::item("Sleep", MenuAction::AppleSleep),
        MenuItemEntry::item("Restart...", MenuAction::NoOp).with_submenu(vec![
            MenuItemEntry::item("Confirm Restart Now", MenuAction::AppleConfirmRestart),
        ]),
        MenuItemEntry::item("Shut Down...", MenuAction::NoOp).with_submenu(vec![
            MenuItemEntry::item("Confirm Shut Down Now", MenuAction::AppleConfirmShutdown),
        ]),
        MenuItemEntry::separator(),
        MenuItemEntry::item("Lock Screen", MenuAction::AppleLockScreen),
        MenuItemEntry::item("Log Out...", MenuAction::AppleLogOut),
        MenuItemEntry::separator(),
        MenuItemEntry::item("Quit wnmcbar", MenuAction::AppleQuit),
    ];

    TopMenu {
        label: String::from("Start"),
        is_apple: true,
        is_bold: true,
        items,
    }
}

pub fn build_tray_overflow_menu(state: &AppState) -> Vec<MenuItemEntry> {
    let mut items = Vec::new();
    let hidden: Vec<&TrayIconEntry> = state
        .status
        .tray_icons
        .iter()
        .filter(|t| !t.promoted)
        .collect();
    let list_to_show: Vec<&TrayIconEntry> = if hidden.is_empty() {
        state.status.tray_icons.iter().collect()
    } else {
        hidden
    };

    if list_to_show.is_empty() {
        items.push(
            MenuItemEntry::item("No Background Tray Apps", MenuAction::NoOp).with_enabled(false),
        );
    } else {
        for t in list_to_show {
            items.push(
                MenuItemEntry::item(
                    crate::render::truncate_chars(&t.app_name, 26),
                    MenuAction::TrayOverflowApp(t.clone()),
                )
                .with_icon(t.icon.clone()),
            );
        }
    }

    if !state.status.tray_icons.is_empty() {
        items.push(MenuItemEntry::separator());
        let pin_sub: Vec<MenuItemEntry> = state
            .status
            .tray_icons
            .iter()
            .map(|t| {
                MenuItemEntry::item(
                    crate::render::truncate_chars(&t.app_name, 26),
                    MenuAction::TrayTogglePromote {
                        reg_key: t.reg_key.clone(),
                        promoted: !t.promoted,
                    },
                )
                .with_checked(t.promoted)
            })
            .collect();
        items.push(MenuItemEntry::item("Pin Icons on Bar", MenuAction::NoOp).with_submenu(pin_sub));
    }
    items
}

pub fn build_tray_item_context_menu(entry: &TrayIconEntry) -> Vec<MenuItemEntry> {
    let pin_label = if entry.promoted {
        "Move to Overflow (⌄)"
    } else {
        "Pin to Bar"
    };
    vec![
        MenuItemEntry::item(
            format!("Open {}", crate::render::truncate_chars(&entry.app_name, 22)),
            MenuAction::TrayActivate {
                pid: entry.pid,
                exe_path: entry.exe_path.clone(),
            },
        )
        .with_icon(entry.icon.clone()),
        MenuItemEntry::item(
            pin_label,
            MenuAction::TrayTogglePromote {
                reg_key: entry.reg_key.clone(),
                promoted: !entry.promoted,
            },
        ),
        MenuItemEntry::separator(),
        MenuItemEntry::item(
            format!("Quit {}", crate::render::truncate_chars(&entry.app_name, 22)),
            MenuAction::TrayQuitProcess(entry.pid),
        ),
    ]
}

fn build_active_app_menu(state: &AppState) -> TopMenu {
    let is_desktop = state.active_hwnd == 0 || state.active_app_name == "Desktop";
    let items = if is_desktop {
        vec![
            MenuItemEntry::item("Open File Explorer", MenuAction::AppleFileExplorer),
            MenuItemEntry::item("Open Terminal", MenuAction::DesktopTerminal),
            MenuItemEntry::item("Display Settings...", MenuAction::DesktopDisplaySettings),
        ]
    } else {
        vec![
            MenuItemEntry::item("Minimize", MenuAction::AppMinimize),
            MenuItemEntry::item("Zoom / Maximize", MenuAction::AppMaximizeRestore),
            MenuItemEntry::item("Bring to Front", MenuAction::AppBringToFront),
            MenuItemEntry::separator(),
            MenuItemEntry::item(
                format!("Close {}", state.active_app_name),
                MenuAction::AppClose,
            )
            .with_shortcut("Alt+F4"),
            MenuItemEntry::item(
                format!("Force Quit {}", state.active_app_name),
                MenuAction::AppForceQuit,
            ),
        ]
    };

    TopMenu {
        label: state.active_app_name.clone(),
        is_apple: false,
        is_bold: true,
        items,
    }
}

pub fn build_window_switcher_items(state: &AppState) -> Vec<MenuItemEntry> {
    let mut items = vec![
        MenuItemEntry::item("Minimize Active Window", MenuAction::AppMinimize)
            .with_enabled(state.active_hwnd != 0),
        MenuItemEntry::item("Zoom Active Window", MenuAction::AppMaximizeRestore)
            .with_enabled(state.active_hwnd != 0),
        MenuItemEntry::item("Move to Next Monitor", MenuAction::WindowMoveNextMonitor)
            .with_shortcut("Ctrl+Alt+M")
            .with_enabled(state.bars.len() > 1 && state.active_hwnd != 0),
        MenuItemEntry::item("Show Desktop (Minimize All)", MenuAction::WindowShowDesktop),
        MenuItemEntry::separator(),
    ];

    let windows = enumerate_open_windows(std::process::id());
    if windows.is_empty() {
        items.push(MenuItemEntry::item("No Open Windows", MenuAction::NoOp).with_enabled(false));
    } else {
        for (hwnd_raw, title, minimized) in windows.into_iter().take(16) {
            let prefix = if minimized { "◌ " } else { "" };
            let label = format!("{prefix}{}", crate::render::truncate_chars(&title, 34));
            let is_active = hwnd_raw == state.active_hwnd;
            let mut entry = MenuItemEntry::item(label, MenuAction::WindowFocus(hwnd_raw))
                .with_checked(is_active);
            if minimized {
                entry = entry.with_shortcut("Min");
            }
            items.push(entry);
        }
    }
    items
}

pub fn build_desktop_context_menu(state: &AppState) -> Vec<MenuItemEntry> {
    let mut items = vec![
        MenuItemEntry::item("Open File Explorer", MenuAction::AppleFileExplorer),
        MenuItemEntry::item("Run Command...", MenuAction::AppleRunDialog).with_shortcut("Ctrl+Alt+R"),
        MenuItemEntry::item("Open Terminal", MenuAction::DesktopTerminal),
        MenuItemEntry::separator(),
        MenuItemEntry::item("Task Manager", MenuAction::AppleTaskManager),
        MenuItemEntry::item("Display Settings", MenuAction::DesktopDisplaySettings),
        MenuItemEntry::item("Personalize", MenuAction::DesktopPersonalize),
    ];
    if state.shell_mode == ShellMode::Shell {
        items.push(MenuItemEntry::separator());
        items.push(
            MenuItemEntry::item(
                "Restore Windows Explorer",
                MenuAction::AppleSetMode(ShellMode::Companion),
            )
            .with_shortcut("Ctrl+Alt+Shift+E"),
        );
    }
    items
}

pub fn enumerate_open_windows(exclude_pid: u32) -> Vec<(isize, String, bool)> {
    struct EnumCtx {
        exclude_pid: u32,
        list: Vec<(isize, String, bool)>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut EnumCtx);
        if !IsWindowVisible(hwnd).as_bool() {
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

        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == ctx.exclude_pid {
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

        let mut cls = [0u16; 64];
        let clen = GetClassNameW(hwnd, &mut cls) as usize;
        let cls_name = String::from_utf16_lossy(&cls[..clen]);
        if matches!(
            cls_name.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow"
        ) {
            return BOOL(1);
        }

        let mut buf = [0u16; 160];
        let tlen = GetWindowTextW(hwnd, &mut buf) as usize;
        if tlen == 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..tlen]);
        let minimized = IsIconic(hwnd).as_bool();
        ctx.list.push((hwnd.0 as isize, title, minimized));
        BOOL(1)
    }

    let mut ctx = EnumCtx {
        exclude_pid,
        list: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut EnumCtx as isize));
    }
    ctx.list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tray_item_context_menu_pin_toggle() {
        let hidden_entry = TrayIconEntry {
            reg_key: "key1".to_string(),
            pid: 42,
            app_name: "DemoApp".to_string(),
            exe_path: "C:\\DemoApp.exe".to_string(),
            promoted: false,
            icon: None,
        };
        let hidden_menu = build_tray_item_context_menu(&hidden_entry);
        assert_eq!(hidden_menu[1].label, "Pin to Bar");
        assert_eq!(
            hidden_menu[1].action,
            MenuAction::TrayTogglePromote {
                reg_key: "key1".to_string(),
                promoted: true,
            }
        );

        let pinned_entry = TrayIconEntry {
            promoted: true,
            ..hidden_entry
        };
        let pinned_menu = build_tray_item_context_menu(&pinned_entry);
        assert_eq!(pinned_menu[1].label, "Move to Overflow (⌄)");
        assert_eq!(
            pinned_menu[1].action,
            MenuAction::TrayTogglePromote {
                reg_key: "key1".to_string(),
                promoted: false,
            }
        );
    }
}
