use windows::core::w;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ, REG_VALUE_TYPE,
};

pub const BAR_HEIGHT_DIP: f32 = 28.0;
pub const FONT_SIZE_DIP: f32 = 13.0;
pub const MENU_FONT_SIZE_DIP: f32 = 13.0;
pub const SMALL_FONT_SIZE_DIP: f32 = 11.5;

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub bar_tint_abgr: u32,
    pub flyout_tint_abgr: u32,
    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_disabled: D2D1_COLOR_F,
    pub hover_bg: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub accent_text: D2D1_COLOR_F,
    pub card_bg: D2D1_COLOR_F,
    pub card_active_bg: D2D1_COLOR_F,
    pub slider_track: D2D1_COLOR_F,
    pub slider_fill: D2D1_COLOR_F,
    pub separator: D2D1_COLOR_F,
    pub border: D2D1_COLOR_F,
}

pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

impl Theme {
    pub fn for_mode(is_dark: bool) -> Self {
        if is_dark {
            Self {
                // 0xAABBGGRR
                bar_tint_abgr: 0x7A202026,
                flyout_tint_abgr: 0xBA24242A,
                text_primary: rgba(248, 248, 250, 0.96),
                text_secondary: rgba(205, 205, 214, 0.78),
                text_disabled: rgba(155, 155, 165, 0.45),
                hover_bg: rgba(255, 255, 255, 0.14),
                accent: rgba(10, 132, 255, 0.95),
                accent_text: rgba(255, 255, 255, 1.0),
                card_bg: rgba(255, 255, 255, 0.08),
                card_active_bg: rgba(10, 132, 255, 0.30),
                slider_track: rgba(255, 255, 255, 0.16),
                slider_fill: rgba(255, 255, 255, 0.92),
                separator: rgba(255, 255, 255, 0.14),
                border: rgba(255, 255, 255, 0.16),
            }
        } else {
            Self {
                // 0xAABBGGRR
                bar_tint_abgr: 0x8AF4F5F8,
                flyout_tint_abgr: 0xCCF7F8FA,
                text_primary: rgba(20, 20, 24, 0.94),
                text_secondary: rgba(70, 72, 82, 0.78),
                text_disabled: rgba(120, 122, 132, 0.45),
                hover_bg: rgba(0, 0, 0, 0.08),
                accent: rgba(0, 122, 255, 0.95),
                accent_text: rgba(255, 255, 255, 1.0),
                card_bg: rgba(0, 0, 0, 0.055),
                card_active_bg: rgba(0, 122, 255, 0.18),
                slider_track: rgba(0, 0, 0, 0.12),
                slider_fill: rgba(255, 255, 255, 0.98),
                separator: rgba(0, 0, 0, 0.11),
                border: rgba(0, 0, 0, 0.12),
            }
        }
    }
}

pub fn detect_system_dark_mode() -> bool {
    unsafe {
        let mut hkey = Default::default();
        let res = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            0,
            KEY_READ,
            &mut hkey,
        );
        if res.is_err() {
            return true;
        }
        let mut val: u32 = 0;
        let mut val_len: u32 = std::mem::size_of::<u32>() as u32;
        let mut reg_type = REG_VALUE_TYPE(0);
        let q = RegQueryValueExW(
            hkey,
            w!("AppsUseLightTheme"),
            None,
            Some(&mut reg_type),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut val_len),
        );
        let _ = RegCloseKey(hkey);
        if q.is_ok() {
            val == 0
        } else {
            true
        }
    }
}

pub fn dip_to_px(dip: f32, scale: f32) -> i32 {
    (dip * scale).round() as i32
}

pub fn px_to_dip(px: i32, scale: f32) -> f32 {
    if scale <= 0.0 {
        px as f32
    } else {
        px as f32 / scale
    }
}

pub fn strip_mnemonic(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if chars.peek() == Some(&'&') {
                out.push('&');
                let _ = chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out.trim().to_string()
}

pub fn split_menu_label_shortcut(raw: &str) -> (String, Option<String>) {
    let parts: Vec<&str> = raw.splitn(2, '\t').collect();
    let label = strip_mnemonic(parts[0]);
    let shortcut = parts
        .get(1)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    (label, shortcut)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strip_mnemonic() {
        assert_eq!(strip_mnemonic("&File"), "File");
        assert_eq!(strip_mnemonic("Save &As..."), "Save As...");
        assert_eq!(strip_mnemonic("Cut && Paste"), "Cut & Paste");
    }

    #[test]
    fn test_split_menu_label_shortcut() {
        let (lbl, sc) = split_menu_label_shortcut("&Open...\tCtrl+O");
        assert_eq!(lbl, "Open...");
        assert_eq!(sc.as_deref(), Some("Ctrl+O"));

        let (lbl2, sc2) = split_menu_label_shortcut("&Exit");
        assert_eq!(lbl2, "Exit");
        assert_eq!(sc2, None);
    }

    #[test]
    fn test_dpi_conversion() {
        assert_eq!(dip_to_px(28.0, 1.5), 42);
        assert!((px_to_dip(42, 1.5) - 28.0).abs() < 0.001);
    }
}
