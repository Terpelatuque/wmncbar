use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND, LPARAM, WPARAM};
use windows::Win32::NetworkManagement::WiFi::{
    wlan_intf_opcode_current_connection, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
    WlanOpenHandle, WlanQueryInterface, WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_BINARY, REG_DWORD, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::audio;
use crate::brightness;
use crate::shell::{decode_png_bytes, open_shell_uri};
use crate::state::{SystemStatusSnapshot, TrayIconEntry, WM_APP_STATUS_UPDATED};

pub enum StatusCmd {
    Refresh,
    ToggleWifi,
    ToggleBluetooth,
    MediaPlayPause,
    MediaNext,
    MediaPrev,
    SetTrayPromoted { reg_key: String, promoted: bool },
}

pub struct StatusController {
    pub tx: Sender<StatusCmd>,
    pub shared: Arc<Mutex<SystemStatusSnapshot>>,
}

impl StatusController {
    pub fn start(bar_hwnd: HWND) -> Self {
        let shared = Arc::new(Mutex::new(SystemStatusSnapshot::default()));
        let shared_worker = Arc::clone(&shared);
        let (tx, rx): (Sender<StatusCmd>, Receiver<StatusCmd>) = mpsc::channel();
        let hwnd_raw = bar_hwnd.0 as isize;

        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let bar = HWND(hwnd_raw as *mut c_void);
            refresh_all(&shared_worker, bar);

            loop {
                match rx.recv_timeout(std::time::Duration::from_secs(3)) {
                    Ok(StatusCmd::Refresh) | Err(mpsc::RecvTimeoutError::Timeout) => {
                        refresh_all(&shared_worker, bar);
                    }
                    Ok(StatusCmd::ToggleWifi) => {
                        if !toggle_radio(RadioKind::WiFi) {
                            open_shell_uri("ms-settings:network-wifi");
                        }
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        refresh_all(&shared_worker, bar);
                    }
                    Ok(StatusCmd::ToggleBluetooth) => {
                        if !toggle_radio(RadioKind::Bluetooth) {
                            open_shell_uri("ms-settings:bluetooth");
                        }
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        refresh_all(&shared_worker, bar);
                    }
                    Ok(StatusCmd::MediaPlayPause) => {
                        send_media_cmd(0);
                        std::thread::sleep(std::time::Duration::from_millis(120));
                        refresh_all(&shared_worker, bar);
                    }
                    Ok(StatusCmd::MediaNext) => {
                        send_media_cmd(1);
                        std::thread::sleep(std::time::Duration::from_millis(180));
                        refresh_all(&shared_worker, bar);
                    }
                    Ok(StatusCmd::MediaPrev) => {
                        send_media_cmd(2);
                        std::thread::sleep(std::time::Duration::from_millis(180));
                        refresh_all(&shared_worker, bar);
                    }
                    Ok(StatusCmd::SetTrayPromoted { reg_key, promoted }) => {
                        write_tray_promoted(&reg_key, promoted);
                        refresh_all(&shared_worker, bar);
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            unsafe {
                CoUninitialize();
            }
        });

        Self { tx, shared }
    }
}

fn refresh_all(shared: &Arc<Mutex<SystemStatusSnapshot>>, bar_hwnd: HWND) {
    let (vol, muted) = audio::get_volume_and_mute();
    let prev_brightness = shared.lock().map(|s| s.brightness).unwrap_or(0.8);
    let bright = brightness::get_brightness(0, true, prev_brightness);
    let (has_bat, bat_pct, bat_chg) = read_battery();
    let (wifi_conn, wifi_ssid) = read_wifi_ssid();
    let (wifi_rad, bt_rad) = read_radios();
    let (media_active, media_title, media_artist, media_playing) = read_media_session();
    let tray_icons = read_tray_icons();

    if let Ok(mut st) = shared.lock() {
        st.volume = vol;
        st.muted = muted;
        st.brightness = bright;
        st.has_battery = has_bat;
        st.battery_percent = bat_pct;
        st.battery_charging = bat_chg;
        st.wifi_connected = wifi_conn;
        st.wifi_ssid = if wifi_conn && !wifi_ssid.is_empty() {
            wifi_ssid
        } else if wifi_rad {
            String::from("Not Connected")
        } else {
            String::from("Off")
        };
        st.wifi_enabled = wifi_rad || wifi_conn;
        st.bluetooth_enabled = bt_rad;
        st.media_active = media_active;
        st.media_title = media_title;
        st.media_artist = media_artist;
        st.media_playing = media_playing;
        st.tray_icons = tray_icons;
    }

    if !bar_hwnd.0.is_null() {
        unsafe {
            let _ = PostMessageW(bar_hwnd, WM_APP_STATUS_UPDATED, WPARAM(0), LPARAM(0));
        }
    }
}

fn read_battery() -> (bool, u8, bool) {
    unsafe {
        let mut sps = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut sps).is_err() {
            return (false, 100, false);
        }
        // 128 = No system battery (Desktop PC), 255 = Unknown
        if (sps.BatteryFlag & 128) != 0 || sps.BatteryLifePercent == 255 {
            return (false, 100, false);
        }
        let charging = sps.ACLineStatus == 1 || (sps.BatteryFlag & 8) != 0;
        (true, sps.BatteryLifePercent.min(100), charging)
    }
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn expand_known_folder_path(raw: &str) -> String {
    let pf64 = std::env::var("ProgramW6432").unwrap_or_else(|_| String::from("C:\\Program Files"));
    let pf86 =
        std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| String::from("C:\\Program Files (x86)"));
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| String::from("C:\\Windows"));
    let replacements = [
        ("{6D809377-6AF0-444B-8957-A3773F02200E}", pf64.as_str()),
        ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", pf86.as_str()),
        ("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}", &format!("{windir}\\System32")),
        ("{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}", &format!("{windir}\\SysWOW64")),
        ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", windir.as_str()),
    ];
    let upper = raw.to_ascii_uppercase();
    for (guid, base) in replacements {
        if upper.starts_with(guid) {
            return format!("{base}{}", &raw[guid.len()..]);
        }
    }
    raw.to_string()
}

fn reg_read_string(hkey: windows::Win32::System::Registry::HKEY, name: PCWSTR) -> Option<String> {
    unsafe {
        let mut size = 0u32;
        let mut rtype = REG_VALUE_TYPE(0);
        if RegQueryValueExW(hkey, name, None, Some(&mut rtype), None, Some(&mut size)).is_err()
            || rtype != REG_SZ
            || size < 2
        {
            return None;
        }
        let mut buf = vec![0u16; (size as usize + 1) / 2];
        if RegQueryValueExW(
            hkey,
            name,
            None,
            Some(&mut rtype),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut size),
        )
        .is_err()
        {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

fn reg_read_dword(hkey: windows::Win32::System::Registry::HKEY, name: PCWSTR) -> Option<u32> {
    unsafe {
        let mut val = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut rtype = REG_VALUE_TYPE(0);
        if RegQueryValueExW(
            hkey,
            name,
            None,
            Some(&mut rtype),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok()
            && rtype == REG_DWORD
        {
            Some(val)
        } else {
            None
        }
    }
}

fn reg_read_binary(hkey: windows::Win32::System::Registry::HKEY, name: PCWSTR) -> Option<Vec<u8>> {
    unsafe {
        let mut size = 0u32;
        let mut rtype = REG_VALUE_TYPE(0);
        if RegQueryValueExW(hkey, name, None, Some(&mut rtype), None, Some(&mut size)).is_err()
            || rtype != REG_BINARY
            || size == 0
            || size > 256 * 1024
        {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if RegQueryValueExW(
            hkey,
            name,
            None,
            Some(&mut rtype),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
        .is_ok()
        {
            buf.truncate(size as usize);
            Some(buf)
        } else {
            None
        }
    }
}

fn write_tray_promoted(reg_key: &str, promoted: bool) {
    let sub_path = format!("Control Panel\\NotifyIconSettings\\{reg_key}");
    let wide: Vec<u16> = sub_path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .is_ok()
        {
            let val: u32 = if promoted { 1 } else { 0 };
            let bytes = std::slice::from_raw_parts(
                &val as *const u32 as *const u8,
                std::mem::size_of::<u32>(),
            );
            let _ = RegSetValueExW(hkey, w!("IsPromoted"), 0, REG_DWORD, Some(bytes));
            let _ = RegCloseKey(hkey);
        }
    }
}

struct RunningProcInfo {
    pid: u32,
    full_path: String,
    full_lower: String,
    created: u64,
}

fn snapshot_running_procs() -> HashMap<String, Vec<RunningProcInfo>> {
    let mut by_name: HashMap<String, Vec<RunningProcInfo>> = HashMap::new();
    let own_pid = std::process::id();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return by_name;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                if pid > 4 && pid != own_pid {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let exe_name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
                    if !matches!(
                        exe_name.as_str(),
                        "svchost.exe"
                            | "conhost.exe"
                            | "csrss.exe"
                            | "explorer.exe"
                            | "runtimebroker.exe"
                            | "shellexperiencehost.exe"
                            | "searchhost.exe"
                            | "dllhost.exe"
                    ) {
                        if let Ok(proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                            let mut buf = [0u16; 512];
                            let mut sz = buf.len() as u32;
                            let mut full_path = String::new();
                            if QueryFullProcessImageNameW(
                                proc,
                                PROCESS_NAME_WIN32,
                                PWSTR(buf.as_mut_ptr()),
                                &mut sz,
                            )
                            .is_ok()
                                && sz > 0
                            {
                                full_path = String::from_utf16_lossy(&buf[..sz as usize]);
                            }
                            let (mut c_ft, mut e_ft, mut k_ft, mut u_ft) = (
                                FILETIME::default(),
                                FILETIME::default(),
                                FILETIME::default(),
                                FILETIME::default(),
                            );
                            let created = if GetProcessTimes(
                                proc,
                                &mut c_ft,
                                &mut e_ft,
                                &mut k_ft,
                                &mut u_ft,
                            )
                            .is_ok()
                            {
                                filetime_to_u64(c_ft)
                            } else {
                                0
                            };
                            let _ = CloseHandle(proc);
                            let full_lower = full_path.to_ascii_lowercase();
                            by_name.entry(exe_name).or_default().push(RunningProcInfo {
                                pid,
                                full_path,
                                full_lower,
                                created,
                            });
                        }
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    by_name
}

// ponytail: reads Windows 11 NotifyIconSettings (IconSnapshot PNG + IsPromoted) matched against live PIDs
// instead of injecting a DLL into explorer.exe's XAML SystemTray.dll.
fn read_tray_icons() -> Vec<TrayIconEntry> {
    let procs = snapshot_running_procs();
    if procs.is_empty() {
        return Vec::new();
    }

    struct RawCandidate {
        entry: TrayIconEntry,
        last_write: u64,
        proc_created: u64,
    }

    let mut per_pid: HashMap<u32, Vec<RawCandidate>> = HashMap::new();

    unsafe {
        let mut root = Default::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\NotifyIconSettings"),
            0,
            KEY_READ,
            &mut root,
        )
        .is_err()
        {
            return Vec::new();
        }

        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 128];
            let mut name_len = name_buf.len() as u32;
            let mut last_write_ft = FILETIME::default();
            if RegEnumKeyExW(
                root,
                idx,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                PWSTR::null(),
                None,
                Some(&mut last_write_ft),
            )
            .is_err()
            {
                break;
            }
            idx += 1;
            let key_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let key_wide: Vec<u16> = key_name.encode_utf16().chain(Some(0)).collect();
            let mut sub = Default::default();
            if RegOpenKeyExW(root, PCWSTR(key_wide.as_ptr()), 0, KEY_READ, &mut sub).is_err() {
                continue;
            }

            if let Some(raw_exe) = reg_read_string(sub, w!("ExecutablePath")) {
                let expanded = expand_known_folder_path(&raw_exe);
                let expanded_lower = expanded.to_ascii_lowercase();
                let fname = Path::new(&expanded)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();

                if let Some(candidates) = procs.get(&fname) {
                    let matched = candidates
                        .iter()
                        .find(|p| !p.full_lower.is_empty() && p.full_lower == expanded_lower)
                        .or_else(|| {
                            if expanded_lower.contains("windowsapps") {
                                candidates.first()
                            } else {
                                None
                            }
                        });

                    if let Some(proc_info) = matched {
                        let promoted = reg_read_dword(sub, w!("IsPromoted")).unwrap_or(0) == 1;
                        let tip = reg_read_string(sub, w!("InitialTooltip"))
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| {
                                Path::new(&expanded)
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("App")
                                    .to_string()
                            });
                        let icon = reg_read_binary(sub, w!("IconSnapshot"))
                            .and_then(|bytes| decode_png_bytes(&bytes));

                        per_pid.entry(proc_info.pid).or_default().push(RawCandidate {
                            entry: TrayIconEntry {
                                reg_key: key_name,
                                pid: proc_info.pid,
                                app_name: tip,
                                exe_path: if !proc_info.full_path.is_empty() {
                                    proc_info.full_path.clone()
                                } else {
                                    expanded
                                },
                                promoted,
                                icon,
                            },
                            last_write: filetime_to_u64(last_write_ft),
                            proc_created: proc_info.created,
                        });
                    }
                }
            }
            let _ = RegCloseKey(sub);
        }
        let _ = RegCloseKey(root);
    }

    let mut result = Vec::new();
    for (_pid, mut items) in per_pid {
        // Keep all icons updated during this run (handles multi-icon apps like ThrottleStop 57 + 53),
        // otherwise keep only the single most recently written subkey for this process.
        let active_this_run: Vec<RawCandidate> = items
            .iter()
            .filter(|c| c.proc_created > 0 && c.last_write + 100_000_000 >= c.proc_created)
            .map(|c| RawCandidate {
                entry: c.entry.clone(),
                last_write: c.last_write,
                proc_created: c.proc_created,
            })
            .collect();

        if !active_this_run.is_empty() {
            for c in active_this_run {
                result.push(c.entry);
            }
        } else {
            items.sort_by(|a, b| b.last_write.cmp(&a.last_write));
            if let Some(best) = items.into_iter().next() {
                result.push(best.entry);
            }
        }
    }

    result.sort_by(|a, b| {
        a.app_name
            .to_ascii_lowercase()
            .cmp(&b.app_name.to_ascii_lowercase())
            .then_with(|| a.reg_key.cmp(&b.reg_key))
    });
    result
}

fn read_wifi_ssid() -> (bool, String) {
    unsafe {
        let mut neg_ver = 0u32;
        let mut client = windows::Win32::Foundation::HANDLE::default();
        if WlanOpenHandle(2, None, &mut neg_ver, &mut client) != 0 {
            return (false, String::new());
        }
        let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        let mut connected = false;
        let mut ssid = String::new();

        if WlanEnumInterfaces(client, None, &mut list_ptr) == 0 && !list_ptr.is_null() {
            let count = (*list_ptr).dwNumberOfItems as usize;
            let infos = std::slice::from_raw_parts((*list_ptr).InterfaceInfo.as_ptr(), count);
            for info in infos {
                let mut data_size = 0u32;
                let mut data_ptr: *mut c_void = std::ptr::null_mut();
                if WlanQueryInterface(
                    client,
                    &info.InterfaceGuid,
                    wlan_intf_opcode_current_connection,
                    None,
                    &mut data_size,
                    &mut data_ptr,
                    None,
                ) == 0
                    && !data_ptr.is_null()
                {
                    let attrs = &*(data_ptr as *const WLAN_CONNECTION_ATTRIBUTES);
                    let dot11 = &attrs.wlanAssociationAttributes.dot11Ssid;
                    let len = (dot11.uSSIDLength as usize).min(dot11.ucSSID.len());
                    if len > 0 {
                        connected = true;
                        ssid = String::from_utf8_lossy(&dot11.ucSSID[..len]).to_string();
                    }
                    WlanFreeMemory(data_ptr);
                    if connected {
                        break;
                    }
                }
            }
            WlanFreeMemory(list_ptr as *const c_void);
        }
        let _ = WlanCloseHandle(client, None);
        (connected, ssid)
    }
}

fn read_radios() -> (bool, bool) {
    let Ok(op) = Radio::GetRadiosAsync() else {
        return (true, false);
    };
    let Ok(list) = op.get() else {
        return (true, false);
    };
    let mut wifi_on = false;
    let mut found_wifi = false;
    let mut bt_on = false;
    for r in list {
        if let Ok(kind) = r.Kind() {
            let is_on = r.State().map(|s| s == RadioState::On).unwrap_or(false);
            if kind == RadioKind::WiFi {
                found_wifi = true;
                wifi_on = wifi_on || is_on;
            } else if kind == RadioKind::Bluetooth {
                bt_on = bt_on || is_on;
            }
        }
    }
    (if found_wifi { wifi_on } else { true }, bt_on)
}

fn toggle_radio(target_kind: RadioKind) -> bool {
    let Ok(op) = Radio::GetRadiosAsync() else {
        return false;
    };
    let Ok(list) = op.get() else {
        return false;
    };
    let mut toggled = false;
    for r in list {
        if r.Kind().ok() == Some(target_kind) {
            let cur_on = r.State().map(|s| s == RadioState::On).unwrap_or(false);
            let next = if cur_on { RadioState::Off } else { RadioState::On };
            if let Ok(set_op) = r.SetStateAsync(next) {
                let _ = set_op.get();
                toggled = true;
            }
        }
    }
    toggled
}

fn read_media_session() -> (bool, String, String, bool) {
    let Ok(mgr_op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return (false, String::new(), String::new(), false);
    };
    let Ok(mgr) = mgr_op.get() else {
        return (false, String::new(), String::new(), false);
    };
    let Ok(session) = mgr.GetCurrentSession() else {
        return (false, String::new(), String::new(), false);
    };
    let playing = session
        .GetPlaybackInfo()
        .and_then(|p| p.PlaybackStatus())
        .map(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let (title, artist) = session
        .TryGetMediaPropertiesAsync()
        .and_then(|op| op.get())
        .map(|props| {
            let t = props.Title().map(|h| h.to_string_lossy()).unwrap_or_default();
            let a = props.Artist().map(|h| h.to_string_lossy()).unwrap_or_default();
            (t, a)
        })
        .unwrap_or_default();

    let active = !title.is_empty() || playing;
    (active, title, artist, playing)
}

fn send_media_cmd(cmd: u8) {
    let Ok(mgr_op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return;
    };
    let Ok(mgr) = mgr_op.get() else { return };
    let Ok(session) = mgr.GetCurrentSession() else { return };
    match cmd {
        0 => {
            if let Ok(op) = session.TryTogglePlayPauseAsync() {
                let _ = op.get();
            }
        }
        1 => {
            if let Ok(op) = session.TrySkipNextAsync() {
                let _ = op.get();
            }
        }
        2 => {
            if let Ok(op) = session.TrySkipPreviousAsync() {
                let _ = op.get();
            }
        }
        _ => {}
    }
}
