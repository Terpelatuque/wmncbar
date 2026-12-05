use std::collections::HashMap;
use std::f32::consts::PI;
use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1PathGeometry,
    ID2D1SolidColorBrush, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_CAP_STYLE_ROUND,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
    IDWriteTextLayout, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

use crate::state::{
    log_msg, AppState, DipRect, IconBitmap, MenuItemEntry, PopupKind, RightBarItem, RightItemKind,
    StartIconStyle,
};
use crate::theme::{
    rgba, Theme, BAR_HEIGHT_DIP, FONT_SIZE_DIP, MENU_FONT_SIZE_DIP, SMALL_FONT_SIZE_DIP,
};

pub const MENU_ITEM_HEIGHT: f32 = 24.0;
pub const MENU_SEP_HEIGHT: f32 = 9.0;
pub const MENU_PAD_V: f32 = 6.0;
pub const MENU_PAD_H: f32 = 6.0;

pub const CONTROL_CENTER_W: f32 = 310.0;
pub const CONTROL_CENTER_H: f32 = 310.0;

pub const CC_WIFI_RECT: DipRect = DipRect { x: 12.0, y: 12.0, w: 139.0, h: 72.0 };
pub const CC_BT_RECT: DipRect = DipRect { x: 159.0, y: 12.0, w: 139.0, h: 72.0 };
pub const CC_BRIGHTNESS_CARD: DipRect = DipRect { x: 12.0, y: 94.0, w: 286.0, h: 58.0 };
pub const CC_BRIGHTNESS_SLIDER: DipRect = DipRect { x: 22.0, y: 120.0, w: 266.0, h: 22.0 };
pub const CC_VOLUME_CARD: DipRect = DipRect { x: 12.0, y: 162.0, w: 286.0, h: 58.0 };
pub const CC_VOLUME_SLIDER: DipRect = DipRect { x: 48.0, y: 188.0, w: 240.0, h: 22.0 };
pub const CC_MUTE_BTN: DipRect = DipRect { x: 20.0, y: 186.0, w: 24.0, h: 26.0 };
pub const CC_MEDIA_CARD: DipRect = DipRect { x: 12.0, y: 230.0, w: 286.0, h: 68.0 };
pub const CC_MEDIA_PREV: DipRect = DipRect { x: 192.0, y: 249.0, w: 28.0, h: 28.0 };
pub const CC_MEDIA_PLAY: DipRect = DipRect { x: 225.0, y: 247.0, w: 32.0, h: 32.0 };
pub const CC_MEDIA_NEXT: DipRect = DipRect { x: 262.0, y: 249.0, w: 28.0, h: 28.0 };

pub const D2DERR_RECREATE_TARGET_CODE: i32 = -2003238900; // 0x8899000C

pub struct Renderer {
    pub d2d_factory: ID2D1Factory,
    pub dwrite_factory: IDWriteFactory,
    pub font_family: PCWSTR,
    pub fmt_regular: IDWriteTextFormat,
    pub fmt_bold: IDWriteTextFormat,
    pub fmt_menu: IDWriteTextFormat,
    pub fmt_small: IDWriteTextFormat,
    pub fmt_small_bold: IDWriteTextFormat,
    pub bar_rts: HashMap<isize, ID2D1HwndRenderTarget>,
    pub flyout_rt: Option<ID2D1HwndRenderTarget>,
    pub submenu_rt: Option<ID2D1HwndRenderTarget>,
}

impl Renderer {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let font_family = pick_ui_font_family(&dwrite_factory);
            log_msg(&format!(
                "UI font selected: {}",
                font_family.to_string().unwrap_or_default()
            ));

            let fmt_regular = create_text_format(
                &dwrite_factory,
                font_family,
                FONT_SIZE_DIP,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_bold = create_text_format(
                &dwrite_factory,
                font_family,
                FONT_SIZE_DIP,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_menu = create_text_format(
                &dwrite_factory,
                font_family,
                MENU_FONT_SIZE_DIP,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_small = create_text_format(
                &dwrite_factory,
                font_family,
                SMALL_FONT_SIZE_DIP,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let fmt_small_bold = create_text_format(
                &dwrite_factory,
                font_family,
                SMALL_FONT_SIZE_DIP,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;

            Ok(Self {
                d2d_factory,
                dwrite_factory,
                font_family,
                fmt_regular,
                fmt_bold,
                fmt_menu,
                fmt_small,
                fmt_small_bold,
                bar_rts: HashMap::new(),
                flyout_rt: None,
                submenu_rt: None,
            })
        }
    }

    pub fn measure_text(&self, text: &str, bold: bool, small: bool) -> f32 {
        let wide: Vec<u16> = text.encode_utf16().collect();
        if wide.is_empty() {
            return 0.0;
        }
        let fmt = if small {
            if bold {
                &self.fmt_small_bold
            } else {
                &self.fmt_small
            }
        } else if bold {
            &self.fmt_bold
        } else {
            &self.fmt_regular
        };
        unsafe {
            let layout: windows::core::Result<IDWriteTextLayout> =
                self.dwrite_factory.CreateTextLayout(&wide, fmt, 2000.0, 40.0);
            if let Ok(layout) = layout {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut metrics).is_ok() {
                    return metrics.widthIncludingTrailingWhitespace;
                }
            }
        }
        (text.chars().count() as f32) * 7.5
    }

    pub fn invalidate_targets(&mut self) {
        self.bar_rts.clear();
        self.flyout_rt = None;
        self.submenu_rt = None;
    }

    fn ensure_target(
        d2d_factory: &ID2D1Factory,
        slot: &mut Option<ID2D1HwndRenderTarget>,
        hwnd: HWND,
        dpi: u32,
    ) -> Option<ID2D1HwndRenderTarget> {
        if hwnd.0.is_null() {
            return None;
        }
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rc);
        }
        let w = (rc.right - rc.left).max(1) as u32;
        let h = (rc.bottom - rc.top).max(1) as u32;

        if let Some(rt) = slot.as_ref() {
            unsafe {
                let _ = rt.Resize(&D2D_SIZE_U { width: w, height: h });
                rt.SetDpi(dpi as f32, dpi as f32);
            }
            return Some(rt.clone());
        }

        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi as f32,
            dpiY: dpi as f32,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U { width: w, height: h },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };

        let created = unsafe { d2d_factory.CreateHwndRenderTarget(&props, &hwnd_props) }.or_else(
            |_| unsafe {
                let sw_props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    ..props
                };
                d2d_factory.CreateHwndRenderTarget(&sw_props, &hwnd_props)
            },
        );

        match created {
            Ok(rt) => {
                unsafe {
                    rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                }
                *slot = Some(rt.clone());
                Some(rt)
            }
            Err(e) => {
                log_msg(&format!("CreateHwndRenderTarget failed: {e:?}"));
                None
            }
        }
    }

    pub fn layout_bar_for_monitor(&self, state: &mut AppState, bar_idx: usize) {
        let Some(bar_meta) = state.bars.get(bar_idx) else {
            return;
        };
        let bar_w_dip = bar_meta.width_px as f32 / bar_meta.scale.max(0.5);

        let mut x = 8.0_f32;
        let mut left_rects = Vec::with_capacity(state.left_menus.len());
        for m in &state.left_menus {
            let w = if m.is_apple {
                32.0
            } else {
                self.measure_text(&m.label, m.is_bold, false) + 18.0
            };
            left_rects.push(DipRect {
                x,
                y: 3.0,
                w,
                h: BAR_HEIGHT_DIP - 6.0,
            });
            x += w + 2.0;
        }

        let mut rx = bar_w_dip - 8.0;
        let mut right_items = Vec::new();

        // Clock + Notification Bell (far right)
        let clock_w = 18.0 + self.measure_text(&state.clock_text, false, false).max(64.0) + 14.0;
        rx -= clock_w;
        right_items.push(RightBarItem {
            kind: RightItemKind::Clock,
            rect: DipRect {
                x: rx,
                y: 3.0,
                w: clock_w,
                h: BAR_HEIGHT_DIP - 6.0,
            },
        });
        rx -= 2.0;

        // Control Center
        let cc_w = 28.0;
        rx -= cc_w;
        right_items.push(RightBarItem {
            kind: RightItemKind::ControlCenter,
            rect: DipRect {
                x: rx,
                y: 3.0,
                w: cc_w,
                h: BAR_HEIGHT_DIP - 6.0,
            },
        });
        rx -= 2.0;

        // Volume
        let vol_w = 28.0;
        rx -= vol_w;
        right_items.push(RightBarItem {
            kind: RightItemKind::Volume,
            rect: DipRect {
                x: rx,
                y: 3.0,
                w: vol_w,
                h: BAR_HEIGHT_DIP - 6.0,
            },
        });
        rx -= 2.0;

        // Battery (if present)
        if state.status.has_battery {
            let pct_txt = format!("{}%", state.status.battery_percent);
            let bat_w = 24.0 + self.measure_text(&pct_txt, false, true) + 12.0;
            rx -= bat_w;
            right_items.push(RightBarItem {
                kind: RightItemKind::Battery,
                rect: DipRect {
                    x: rx,
                    y: 3.0,
                    w: bat_w,
                    h: BAR_HEIGHT_DIP - 6.0,
                },
            });
            rx -= 2.0;
        }

        // Wi-Fi
        let wifi_w = 28.0;
        rx -= wifi_w;
        right_items.push(RightBarItem {
            kind: RightItemKind::Wifi,
            rect: DipRect {
                x: rx,
                y: 3.0,
                w: wifi_w,
                h: BAR_HEIGHT_DIP - 6.0,
            },
        });
        rx -= 2.0;

        // System Tray: promoted background app icons + chevron (matching Win11 tray layout)
        if !state.status.tray_icons.is_empty() {
            let promoted_indices: Vec<usize> = state
                .status
                .tray_icons
                .iter()
                .enumerate()
                .filter(|(_, t)| t.promoted)
                .map(|(i, _)| i)
                .take(6)
                .collect();
            for tray_idx in promoted_indices.into_iter().rev() {
                if rx <= x + 46.0 {
                    break;
                }
                let tw = 24.0;
                rx -= tw;
                right_items.push(RightBarItem {
                    kind: RightItemKind::TrayPromoted(tray_idx),
                    rect: DipRect {
                        x: rx,
                        y: 3.0,
                        w: tw,
                        h: BAR_HEIGHT_DIP - 6.0,
                    },
                });
                rx -= 1.0;
            }
            if rx > x + 36.0 {
                let chev_w = 22.0;
                rx -= chev_w;
                right_items.push(RightBarItem {
                    kind: RightItemKind::TrayChevron,
                    rect: DipRect {
                        x: rx,
                        y: 3.0,
                        w: chev_w,
                        h: BAR_HEIGHT_DIP - 6.0,
                    },
                });
                rx -= 4.0;
            }
        } else {
            rx -= 2.0;
        }

        // Now Playing pill (only if active and there's room)
        if state.status.media_active && !state.status.media_title.is_empty() && rx > x + 60.0 {
            let truncated = truncate_chars(&state.status.media_title, 22);
            let pill_w = (24.0 + self.measure_text(&truncated, false, true) + 10.0)
                .min((rx - x - 16.0).max(0.0));
            if pill_w > 48.0 {
                rx -= pill_w;
                right_items.push(RightBarItem {
                    kind: RightItemKind::NowPlaying,
                    rect: DipRect {
                        x: rx,
                        y: 3.0,
                        w: pill_w,
                        h: BAR_HEIGHT_DIP - 6.0,
                    },
                });
            }
        }

        right_items.reverse();
        if let Some(bar) = state.bars.get_mut(bar_idx) {
            bar.left_rects = left_rects;
            bar.right_items = right_items;
        }
    }

    pub fn render_bar(&mut self, state: &mut AppState, bar_idx: usize) {
        self.layout_bar_for_monitor(state, bar_idx);
        let Some(bar_snapshot) = state.bars.get(bar_idx) else {
            return;
        };
        let bar_hwnd = bar_snapshot.bar_hwnd;
        let dpi = bar_snapshot.dpi;
        let bar_w_dip = bar_snapshot.width_px as f32 / bar_snapshot.scale.max(0.5);
        let hwnd_key = bar_hwnd.0 as isize;

        let mut slot = self.bar_rts.remove(&hwnd_key);
        let Some(rt) = Self::ensure_target(&self.d2d_factory, &mut slot, bar_hwnd, dpi) else {
            return;
        };
        if let Some(target) = slot {
            self.bar_rts.insert(hwnd_key, target);
        }

        let Some(bar) = state.bars.get(bar_idx) else {
            return;
        };
        let theme = Theme::for_mode(state.is_dark);
        let popup_on_this_bar =
            !matches!(state.popup, PopupKind::None) && state.popup_monitor_idx == bar_idx;
        let is_active_mon =
            state.bars.len() <= 1 || bar_idx == state.active_monitor_idx || popup_on_this_bar;
        let alpha_mult = if is_active_mon { 1.0_f32 } else { 0.62_f32 };

        let scale_alpha = |c: D2D1_COLOR_F| D2D1_COLOR_F {
            a: c.a * alpha_mult,
            ..c
        };

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            let Ok(text_brush) = rt.CreateSolidColorBrush(&scale_alpha(theme.text_primary), None)
            else {
                let _ = rt.EndDraw(None, None);
                return;
            };
            let Ok(sec_brush) = rt.CreateSolidColorBrush(&scale_alpha(theme.text_secondary), None)
            else {
                let _ = rt.EndDraw(None, None);
                return;
            };
            let Ok(hover_brush) = rt.CreateSolidColorBrush(&theme.hover_bg, None) else {
                let _ = rt.EndDraw(None, None);
                return;
            };
            let Ok(sep_brush) = rt.CreateSolidColorBrush(&theme.separator, None) else {
                let _ = rt.EndDraw(None, None);
                return;
            };
            let Ok(accent_brush) = rt.CreateSolidColorBrush(&scale_alpha(theme.accent), None)
            else {
                let _ = rt.EndDraw(None, None);
                return;
            };

            let active_menu_idx = if popup_on_this_bar {
                match &state.popup {
                    PopupKind::Dropdown { menu_index, .. } => Some(*menu_index),
                    _ => None,
                }
            } else {
                None
            };

            // Left-side items
            for (idx, m) in state.left_menus.iter().enumerate() {
                let Some(&rect) = bar.left_rects.get(idx) else {
                    continue;
                };
                if active_menu_idx == Some(idx) || bar.hover_left_idx == Some(idx) {
                    fill_rounded_rect(&rt, rect, 5.0, &hover_brush);
                }
                if m.is_apple {
                    let cx = rect.x + rect.w * 0.5;
                    let cy = BAR_HEIGHT_DIP * 0.5;
                    match state.start_icon_style {
                        StartIconStyle::Custom => {
                            if let Some(ref bmp_data) = state.custom_start_icon {
                                draw_rgba_icon(&rt, bmp_data, cx - 8.0, cy - 8.0, 16.0, alpha_mult);
                            } else {
                                draw_bento_logo(&rt, cx, cy, &text_brush);
                            }
                        }
                        StartIconStyle::BentoGrid => draw_bento_logo(&rt, cx, cy, &text_brush),
                        StartIconStyle::Clover => {
                            let tr = D2D_RECT_F {
                                left: rect.x + 8.0,
                                top: 0.0,
                                right: rect.x + rect.w - 4.0,
                                bottom: BAR_HEIGHT_DIP,
                            };
                            draw_text(&rt, "⌘", &self.fmt_bold, tr, &text_brush);
                        }
                        StartIconStyle::Apple => {
                            draw_apple_logo(&self.d2d_factory, &rt, cx, cy + 0.5, &text_brush);
                        }
                    }
                } else {
                    let fmt = if m.is_bold {
                        &self.fmt_bold
                    } else {
                        &self.fmt_regular
                    };
                    let text_rect = D2D_RECT_F {
                        left: rect.x + 9.0,
                        top: 0.0,
                        right: rect.x + rect.w - 6.0,
                        bottom: BAR_HEIGHT_DIP,
                    };
                    draw_text(&rt, &m.label, fmt, text_rect, &text_brush);
                }
            }

            // Right-side items
            for item in &bar.right_items {
                let is_open = popup_on_this_bar
                    && matches!(
                        (&state.popup, item.kind),
                        (PopupKind::ControlCenter { .. }, RightItemKind::ControlCenter)
                    );
                if is_open || bar.hover_right_kind == Some(item.kind) {
                    fill_rounded_rect(&rt, item.rect, 5.0, &hover_brush);
                } else if item.kind == RightItemKind::NowPlaying {
                    if let Ok(pill) = rt.CreateSolidColorBrush(&theme.card_bg, None) {
                        fill_rounded_rect(&rt, item.rect, 6.0, &pill);
                    }
                }

                let cx = item.rect.x + item.rect.w * 0.5;
                let cy = BAR_HEIGHT_DIP * 0.5;
                match item.kind {
                    RightItemKind::TrayChevron => {
                        draw_chevron_down_icon(&rt, cx, cy, &text_brush);
                    }
                    RightItemKind::TrayPromoted(t_idx) => {
                        if let Some(tray) = state.status.tray_icons.get(t_idx) {
                            if let Some(ref bmp_data) = tray.icon {
                                draw_rgba_icon(&rt, bmp_data, cx - 8.0, cy - 8.0, 16.0, alpha_mult);
                            } else {
                                if let Ok(badge) = rt.CreateSolidColorBrush(&theme.card_bg, None) {
                                    fill_rounded_rect(
                                        &rt,
                                        DipRect { x: cx - 8.0, y: cy - 8.0, w: 16.0, h: 16.0 },
                                        3.5,
                                        &badge,
                                    );
                                }
                                let ch = tray
                                    .app_name
                                    .chars()
                                    .next()
                                    .unwrap_or('A')
                                    .to_uppercase()
                                    .to_string();
                                draw_text(
                                    &rt,
                                    &ch,
                                    &self.fmt_small_bold,
                                    D2D_RECT_F {
                                        left: cx - 4.0,
                                        top: cy - 8.0,
                                        right: cx + 8.0,
                                        bottom: cy + 8.0,
                                    },
                                    &text_brush,
                                );
                            }
                        }
                    }
                    RightItemKind::NowPlaying => {
                        draw_music_icon(
                            &rt,
                            item.rect.x + 12.0,
                            cy,
                            if state.status.media_playing {
                                &accent_brush
                            } else {
                                &text_brush
                            },
                        );
                        let txt = truncate_chars(&state.status.media_title, 22);
                        let tr = D2D_RECT_F {
                            left: item.rect.x + 22.0,
                            top: 0.0,
                            right: item.rect.x + item.rect.w - 6.0,
                            bottom: BAR_HEIGHT_DIP,
                        };
                        draw_text(&rt, &txt, &self.fmt_small, tr, &text_brush);
                    }
                    RightItemKind::Wifi => {
                        let b = if state.status.wifi_enabled && state.status.wifi_connected {
                            &text_brush
                        } else {
                            &sec_brush
                        };
                        draw_wifi_icon(
                            &self.d2d_factory,
                            &rt,
                            cx,
                            cy + 4.0,
                            state.status.wifi_enabled && state.status.wifi_connected,
                            b,
                        );
                    }
                    RightItemKind::Battery => {
                        let pct = format!("{}%", state.status.battery_percent);
                        let tr = D2D_RECT_F {
                            left: item.rect.x + 5.0,
                            top: 0.0,
                            right: item.rect.x + item.rect.w - 24.0,
                            bottom: BAR_HEIGHT_DIP,
                        };
                        draw_text(&rt, &pct, &self.fmt_small, tr, &text_brush);
                        draw_battery_icon(
                            &self.d2d_factory,
                            &rt,
                            item.rect.x + item.rect.w - 22.0,
                            cy - 5.0,
                            state.status.battery_percent,
                            state.status.battery_charging,
                            &text_brush,
                        );
                    }
                    RightItemKind::Volume => {
                        draw_volume_icon(
                            &self.d2d_factory,
                            &rt,
                            cx - 1.0,
                            cy,
                            state.status.volume,
                            state.status.muted,
                            &text_brush,
                        );
                    }
                    RightItemKind::ControlCenter => {
                        draw_control_center_icon(&rt, cx, cy, &text_brush);
                    }
                    RightItemKind::Clock => {
                        draw_bell_icon(&self.d2d_factory, &rt, item.rect.x + 12.0, cy, &text_brush);
                        let tr = D2D_RECT_F {
                            left: item.rect.x + 24.0,
                            top: 0.0,
                            right: item.rect.x + item.rect.w - 6.0,
                            bottom: BAR_HEIGHT_DIP,
                        };
                        draw_text(&rt, &state.clock_text, &self.fmt_regular, tr, &text_brush);
                    }
                }
            }

            // Bottom subtle hairline
            rt.DrawLine(
                D2D_POINT_2F { x: 0.0, y: BAR_HEIGHT_DIP - 0.5 },
                D2D_POINT_2F { x: bar_w_dip, y: BAR_HEIGHT_DIP - 0.5 },
                &sep_brush,
                0.75,
                None,
            );

            if let Err(e) = rt.EndDraw(None, None) {
                if e.code().0 == D2DERR_RECREATE_TARGET_CODE {
                    self.bar_rts.remove(&hwnd_key);
                }
            }
        }
    }

    pub fn measure_menu_items(&self, items: &[MenuItemEntry]) -> (f32, f32) {
        let mut max_w = 190.0_f32;
        let mut total_h = MENU_PAD_V * 2.0;
        for item in items {
            if item.is_separator {
                total_h += MENU_SEP_HEIGHT;
            } else {
                total_h += MENU_ITEM_HEIGHT;
                let lw = self.measure_text(&item.label, false, false);
                let sw = item
                    .shortcut
                    .as_deref()
                    .map(|s| self.measure_text(s, false, true) + 18.0)
                    .unwrap_or(0.0);
                let arrow_w = if item.submenu.is_empty() { 0.0 } else { 18.0 };
                max_w = max_w.max(26.0 + lw + sw + arrow_w + 18.0);
            }
        }
        (max_w.min(360.0), total_h)
    }

    pub fn menu_item_at(items: &[MenuItemEntry], dip_y: f32) -> Option<usize> {
        let mut y = MENU_PAD_V;
        for (idx, item) in items.iter().enumerate() {
            let h = if item.is_separator {
                MENU_SEP_HEIGHT
            } else {
                MENU_ITEM_HEIGHT
            };
            if dip_y >= y && dip_y < y + h {
                return if item.is_separator { None } else { Some(idx) };
            }
            y += h;
        }
        None
    }

    pub fn menu_item_y(items: &[MenuItemEntry], target_idx: usize) -> f32 {
        let mut y = MENU_PAD_V;
        for (idx, item) in items.iter().enumerate() {
            if idx == target_idx {
                return y;
            }
            y += if item.is_separator {
                MENU_SEP_HEIGHT
            } else {
                MENU_ITEM_HEIGHT
            };
        }
        y
    }

    pub fn render_flyout(&mut self, state: &AppState) {
        let Some(rt) = Self::ensure_target(
            &self.d2d_factory,
            &mut self.flyout_rt,
            state.flyout_hwnd,
            state.popup_dpi(),
        ) else {
            return;
        };
        let theme = Theme::for_mode(state.is_dark);

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

            match &state.popup {
                PopupKind::Dropdown { menu_index, hover_item, .. } => {
                    if let Some(menu) = state.left_menus.get(*menu_index) {
                        let (w, h) = self.measure_menu_items(&menu.items);
                        self.draw_menu_list(&rt, &theme, &menu.items, *hover_item, w, h);
                    }
                }
                PopupKind::DesktopContext { hover_item, items, .. } => {
                    let (w, h) = self.measure_menu_items(items);
                    self.draw_menu_list(&rt, &theme, items, *hover_item, w, h);
                }
                PopupKind::ControlCenter { hover_target, .. } => {
                    self.draw_control_center(&rt, &theme, state, *hover_target);
                }
                PopupKind::None => {}
            }

            if let Err(e) = rt.EndDraw(None, None) {
                if e.code().0 == D2DERR_RECREATE_TARGET_CODE {
                    self.flyout_rt = None;
                }
            }
        }
    }

    pub fn render_submenu(&mut self, state: &AppState) {
        let (sub_items, hover_subitem) = match &state.popup {
            PopupKind::Dropdown {
                menu_index,
                submenu_open: Some(sub_idx),
                hover_subitem,
                ..
            } => {
                let Some(parent) = state
                    .left_menus
                    .get(*menu_index)
                    .and_then(|m| m.items.get(*sub_idx))
                else {
                    return;
                };
                (&parent.submenu, *hover_subitem)
            }
            PopupKind::DesktopContext {
                items,
                submenu_open: Some(sub_idx),
                hover_subitem,
                context_items,
                ..
            } => {
                if !context_items.is_empty() {
                    (context_items, *hover_subitem)
                } else {
                    let Some(parent) = items.get(*sub_idx) else {
                        return;
                    };
                    (&parent.submenu, *hover_subitem)
                }
            }
            _ => return,
        };
        if sub_items.is_empty() {
            return;
        }
        let Some(rt) = Self::ensure_target(
            &self.d2d_factory,
            &mut self.submenu_rt,
            state.submenu_hwnd,
            state.popup_dpi(),
        ) else {
            return;
        };
        let theme = Theme::for_mode(state.is_dark);
        let (w, h) = self.measure_menu_items(sub_items);
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            self.draw_menu_list(&rt, &theme, sub_items, hover_subitem, w, h);
            if let Err(e) = rt.EndDraw(None, None) {
                if e.code().0 == D2DERR_RECREATE_TARGET_CODE {
                    self.submenu_rt = None;
                }
            }
        }
    }

    unsafe fn draw_menu_list(
        &self,
        rt: &ID2D1HwndRenderTarget,
        theme: &Theme,
        items: &[MenuItemEntry],
        hover_item: Option<usize>,
        w: f32,
        h: f32,
    ) {
        let Ok(text_brush) = rt.CreateSolidColorBrush(&theme.text_primary, None) else { return };
        let Ok(sec_brush) = rt.CreateSolidColorBrush(&theme.text_secondary, None) else { return };
        let Ok(dis_brush) = rt.CreateSolidColorBrush(&theme.text_disabled, None) else { return };
        let Ok(accent_brush) = rt.CreateSolidColorBrush(&theme.accent, None) else { return };
        let Ok(accent_text_brush) = rt.CreateSolidColorBrush(&theme.accent_text, None) else { return };
        let Ok(sep_brush) = rt.CreateSolidColorBrush(&theme.separator, None) else { return };
        let Ok(border_brush) = rt.CreateSolidColorBrush(&theme.border, None) else { return };

        let border_rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: 0.5, top: 0.5, right: w - 0.5, bottom: h - 0.5 },
            radiusX: 8.0,
            radiusY: 8.0,
        };
        rt.DrawRoundedRectangle(&border_rr, &border_brush, 1.0, None);

        let mut y = MENU_PAD_V;
        for (idx, item) in items.iter().enumerate() {
            if item.is_separator {
                let sy = y + MENU_SEP_HEIGHT * 0.5;
                rt.DrawLine(
                    D2D_POINT_2F { x: 14.0, y: sy },
                    D2D_POINT_2F { x: w - 14.0, y: sy },
                    &sep_brush,
                    1.0,
                    None,
                );
                y += MENU_SEP_HEIGHT;
                continue;
            }

            let hovered = hover_item == Some(idx) && item.enabled;
            if hovered {
                fill_rounded_rect(
                    rt,
                    DipRect { x: MENU_PAD_H, y, w: w - MENU_PAD_H * 2.0, h: MENU_ITEM_HEIGHT },
                    5.0,
                    &accent_brush,
                );
            }

            let fg = if !item.enabled {
                &dis_brush
            } else if hovered {
                &accent_text_brush
            } else {
                &text_brush
            };
            let sc_fg = if !item.enabled {
                &dis_brush
            } else if hovered {
                &accent_text_brush
            } else {
                &sec_brush
            };

            if let Some(ref bmp_data) = item.icon {
                draw_rgba_icon(rt, bmp_data, 10.0, y + 4.0, 16.0, 1.0);
            } else if item.checked {
                let check_rect = D2D_RECT_F {
                    left: 10.0,
                    top: y,
                    right: 24.0,
                    bottom: y + MENU_ITEM_HEIGHT,
                };
                draw_text(rt, "✓", &self.fmt_small_bold, check_rect, fg);
            }

            let left_pad = if item.icon.is_some() { 30.0 } else { 24.0 };
            let right_reserve = if !item.submenu.is_empty() { 26.0 } else { 14.0 };
            let label_rect = D2D_RECT_F {
                left: left_pad,
                top: y,
                right: w - right_reserve,
                bottom: y + MENU_ITEM_HEIGHT,
            };
            draw_text(rt, &item.label, &self.fmt_menu, label_rect, fg);

            if let Some(sc) = &item.shortcut {
                let Ok(sc_fmt) = create_text_format(
                    &self.dwrite_factory,
                    self.font_family,
                    SMALL_FONT_SIZE_DIP,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                ) else {
                    y += MENU_ITEM_HEIGHT;
                    continue;
                };
                let sc_rect = D2D_RECT_F {
                    left: 24.0,
                    top: y,
                    right: w - 14.0,
                    bottom: y + MENU_ITEM_HEIGHT,
                };
                draw_text(rt, sc, &sc_fmt, sc_rect, sc_fg);
            } else if !item.submenu.is_empty() {
                let cy = y + MENU_ITEM_HEIGHT * 0.5;
                let ax = w - 16.0;
                rt.DrawLine(
                    D2D_POINT_2F { x: ax - 3.0, y: cy - 3.5 },
                    D2D_POINT_2F { x: ax + 1.0, y: cy },
                    sc_fg,
                    1.4,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: ax + 1.0, y: cy },
                    D2D_POINT_2F { x: ax - 3.0, y: cy + 3.5 },
                    sc_fg,
                    1.4,
                    None,
                );
            }

            y += MENU_ITEM_HEIGHT;
        }
    }

    unsafe fn draw_control_center(
        &self,
        rt: &ID2D1HwndRenderTarget,
        theme: &Theme,
        state: &AppState,
        hover_target: Option<u32>,
    ) {
        let Ok(text_brush) = rt.CreateSolidColorBrush(&theme.text_primary, None) else { return };
        let Ok(sec_brush) = rt.CreateSolidColorBrush(&theme.text_secondary, None) else { return };
        let Ok(card_brush) = rt.CreateSolidColorBrush(&theme.card_bg, None) else { return };
        let Ok(card_active) = rt.CreateSolidColorBrush(&theme.card_active_bg, None) else { return };
        let Ok(accent_brush) = rt.CreateSolidColorBrush(&theme.accent, None) else { return };
        let Ok(white_brush) = rt.CreateSolidColorBrush(&rgba(255, 255, 255, 1.0), None) else { return };
        let Ok(track_brush) = rt.CreateSolidColorBrush(&theme.slider_track, None) else { return };
        let Ok(fill_brush) = rt.CreateSolidColorBrush(&theme.slider_fill, None) else { return };
        let Ok(border_brush) = rt.CreateSolidColorBrush(&theme.border, None) else { return };
        let Ok(hover_brush) = rt.CreateSolidColorBrush(&theme.hover_bg, None) else { return };

        let border_rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: CONTROL_CENTER_W - 0.5,
                bottom: CONTROL_CENTER_H - 0.5,
            },
            radiusX: 12.0,
            radiusY: 12.0,
        };
        rt.DrawRoundedRectangle(&border_rr, &border_brush, 1.0, None);

        // Wi-Fi Card
        let wifi_on = state.status.wifi_enabled;
        fill_rounded_rect(
            rt,
            CC_WIFI_RECT,
            10.0,
            if hover_target == Some(1) {
                &hover_brush
            } else if wifi_on {
                &card_active
            } else {
                &card_brush
            },
        );
        let circle_bg = if wifi_on { &accent_brush } else { &track_brush };
        rt.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: 32.0, y: 48.0 },
                radiusX: 14.0,
                radiusY: 14.0,
            },
            circle_bg,
        );
        draw_wifi_icon(
            &self.d2d_factory,
            rt,
            32.0,
            52.0,
            wifi_on,
            if wifi_on { &white_brush } else { &text_brush },
        );
        draw_text(
            rt,
            "Wi-Fi",
            &self.fmt_bold,
            D2D_RECT_F { left: 54.0, top: 27.0, right: 145.0, bottom: 48.0 },
            &text_brush,
        );
        let wifi_sub = if !wifi_on {
            "Off".to_string()
        } else if state.status.wifi_connected {
            truncate_chars(&state.status.wifi_ssid, 12)
        } else {
            "On".to_string()
        };
        draw_text(
            rt,
            &wifi_sub,
            &self.fmt_small,
            D2D_RECT_F { left: 54.0, top: 46.0, right: 145.0, bottom: 68.0 },
            &sec_brush,
        );

        // Bluetooth Card
        let bt_on = state.status.bluetooth_enabled;
        fill_rounded_rect(
            rt,
            CC_BT_RECT,
            10.0,
            if hover_target == Some(2) {
                &hover_brush
            } else if bt_on {
                &card_active
            } else {
                &card_brush
            },
        );
        rt.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: 179.0, y: 48.0 },
                radiusX: 14.0,
                radiusY: 14.0,
            },
            if bt_on { &accent_brush } else { &track_brush },
        );
        draw_bluetooth_icon(rt, 179.0, 48.0, if bt_on { &white_brush } else { &text_brush });
        draw_text(
            rt,
            "Bluetooth",
            &self.fmt_bold,
            D2D_RECT_F { left: 201.0, top: 27.0, right: 292.0, bottom: 48.0 },
            &text_brush,
        );
        draw_text(
            rt,
            if bt_on { "On" } else { "Off" },
            &self.fmt_small,
            D2D_RECT_F { left: 201.0, top: 46.0, right: 292.0, bottom: 68.0 },
            &sec_brush,
        );

        // Brightness Card (per-monitor)
        let mon_brightness = state
            .popup_bar()
            .map(|b| b.brightness)
            .unwrap_or(state.status.brightness);
        let disp_label = if state.bars.len() > 1 {
            format!("Display {}", state.popup_monitor_idx + 1)
        } else {
            String::from("Display")
        };
        fill_rounded_rect(rt, CC_BRIGHTNESS_CARD, 10.0, &card_brush);
        draw_text(
            rt,
            &disp_label,
            &self.fmt_small_bold,
            D2D_RECT_F { left: 22.0, top: 99.0, right: 180.0, bottom: 117.0 },
            &text_brush,
        );
        let b_pct = format!("{}%", (mon_brightness * 100.0).round() as i32);
        draw_text(
            rt,
            &b_pct,
            &self.fmt_small,
            D2D_RECT_F { left: 230.0, top: 99.0, right: 288.0, bottom: 117.0 },
            &sec_brush,
        );
        draw_pill_slider(
            rt,
            CC_BRIGHTNESS_SLIDER,
            mon_brightness,
            &track_brush,
            &fill_brush,
            &border_brush,
        );

        // Volume Card
        fill_rounded_rect(rt, CC_VOLUME_CARD, 10.0, &card_brush);
        draw_text(
            rt,
            "Sound",
            &self.fmt_small_bold,
            D2D_RECT_F { left: 22.0, top: 167.0, right: 180.0, bottom: 185.0 },
            &text_brush,
        );
        let v_pct = if state.status.muted {
            "Muted".to_string()
        } else {
            format!("{}%", (state.status.volume * 100.0).round() as i32)
        };
        draw_text(
            rt,
            &v_pct,
            &self.fmt_small,
            D2D_RECT_F { left: 230.0, top: 167.0, right: 288.0, bottom: 185.0 },
            &sec_brush,
        );
        draw_volume_icon(
            &self.d2d_factory,
            rt,
            32.0,
            199.0,
            state.status.volume,
            state.status.muted,
            &text_brush,
        );
        draw_pill_slider(
            rt,
            CC_VOLUME_SLIDER,
            if state.status.muted { 0.0 } else { state.status.volume },
            &track_brush,
            &fill_brush,
            &border_brush,
        );

        // Now Playing Card
        fill_rounded_rect(rt, CC_MEDIA_CARD, 10.0, &card_brush);
        let title = if state.status.media_active && !state.status.media_title.is_empty() {
            truncate_chars(&state.status.media_title, 21)
        } else {
            "Not Playing".to_string()
        };
        let artist = if state.status.media_active && !state.status.media_artist.is_empty() {
            truncate_chars(&state.status.media_artist, 24)
        } else {
            "No active media".to_string()
        };
        draw_music_icon(
            rt,
            30.0,
            264.0,
            if state.status.media_active { &accent_brush } else { &sec_brush },
        );
        draw_text(
            rt,
            &title,
            &self.fmt_small_bold,
            D2D_RECT_F { left: 44.0, top: 242.0, right: 186.0, bottom: 263.0 },
            &text_brush,
        );
        draw_text(
            rt,
            &artist,
            &self.fmt_small,
            D2D_RECT_F { left: 44.0, top: 263.0, right: 186.0, bottom: 284.0 },
            &sec_brush,
        );

        // Prev / Play-Pause / Next buttons
        if hover_target == Some(5) {
            fill_rounded_rect(rt, CC_MEDIA_PREV, 14.0, &hover_brush);
        }
        draw_prev_icon(rt, 206.0, 263.0, &text_brush);

        if hover_target == Some(6) {
            fill_rounded_rect(rt, CC_MEDIA_PLAY, 16.0, &hover_brush);
        } else {
            fill_rounded_rect(rt, CC_MEDIA_PLAY, 16.0, &track_brush);
        }
        draw_play_pause_icon(rt, 241.0, 263.0, state.status.media_playing, &text_brush);

        if hover_target == Some(7) {
            fill_rounded_rect(rt, CC_MEDIA_NEXT, 14.0, &hover_brush);
        }
        draw_next_icon(rt, 276.0, 263.0, &text_brush);
    }
}

unsafe fn draw_rgba_icon(
    rt: &ID2D1HwndRenderTarget,
    icon: &IconBitmap,
    x: f32,
    y: f32,
    size_dip: f32,
    opacity: f32,
) {
    if icon.width == 0 || icon.height == 0 || icon.pixels.len() < (icon.width * icon.height * 4) as usize {
        return;
    }
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let Ok(bmp): windows::core::Result<ID2D1Bitmap> = rt.CreateBitmap(
        D2D_SIZE_U { width: icon.width, height: icon.height },
        Some(icon.pixels.as_ptr() as *const c_void),
        icon.width * 4,
        &props,
    ) else {
        return;
    };
    let dest = D2D_RECT_F {
        left: x,
        top: y,
        right: x + size_dip,
        bottom: y + size_dip,
    };
    rt.DrawBitmap(&bmp, Some(&dest), opacity, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
}

unsafe fn draw_bento_logo(
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let s = 5.2_f32;
    let g = 1.6_f32;
    let coords = [
        (cx - s - g * 0.5, cy - s - g * 0.5),
        (cx + g * 0.5, cy - s - g * 0.5),
        (cx - s - g * 0.5, cy + g * 0.5),
        (cx + g * 0.5, cy + g * 0.5),
    ];
    for (x, y) in coords {
        fill_rounded_rect(rt, DipRect { x, y, w: s, h: s }, 1.4, brush);
    }
}

unsafe fn draw_chevron_down_icon(
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    rt.DrawLine(
        D2D_POINT_2F { x: cx - 3.8, y: cy - 1.8 },
        D2D_POINT_2F { x: cx, y: cy + 2.2 },
        brush,
        1.5,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F { x: cx, y: cy + 2.2 },
        D2D_POINT_2F { x: cx + 3.8, y: cy - 1.8 },
        brush,
        1.5,
        None,
    );
}

unsafe fn draw_bell_icon(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    if let Ok(geo) = factory.CreatePathGeometry() {
        if let Ok(sink) = geo.Open() {
            sink.BeginFigure(D2D_POINT_2F { x: cx - 4.5, y: cy + 2.6 }, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(D2D_POINT_2F { x: cx - 3.5, y: cy + 1.0 });
            sink.AddLine(D2D_POINT_2F { x: cx - 3.5, y: cy - 1.5 });
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: D2D_POINT_2F { x: cx - 3.5, y: cy - 4.5 },
                point2: D2D_POINT_2F { x: cx + 3.5, y: cy - 4.5 },
                point3: D2D_POINT_2F { x: cx + 3.5, y: cy - 1.5 },
            });
            sink.AddLine(D2D_POINT_2F { x: cx + 3.5, y: cy + 1.0 });
            sink.AddLine(D2D_POINT_2F { x: cx + 4.5, y: cy + 2.6 });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            rt.FillGeometry(&geo, brush, None);
        }
    }
    rt.FillEllipse(
        &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy + 4.2 },
            radiusX: 1.3,
            radiusY: 1.1,
        },
        brush,
    );
}

// ponytail: pick installed open-source Google Sans-style font without bloating exe with bundled .ttf
const FONT_CANDIDATES: &[PCWSTR] = &[
    w!("Google Sans"),
    w!("Plus Jakarta Sans"),
    w!("Inter"),
    w!("Nunito Sans Normal"),
    w!("Segoe UI Variable Text"),
];

unsafe fn pick_ui_font_family(factory: &IDWriteFactory) -> PCWSTR {
    let mut coll: Option<IDWriteFontCollection> = None;
    if factory.GetSystemFontCollection(&mut coll, false).is_ok() {
        if let Some(c) = coll {
            for &cand in FONT_CANDIDATES {
                let mut idx = 0u32;
                let mut exists = BOOL(0);
                if c.FindFamilyName(cand, &mut idx, &mut exists).is_ok() && exists.as_bool() {
                    return cand;
                }
            }
        }
    }
    w!("Segoe UI")
}

unsafe fn create_text_format(
    factory: &IDWriteFactory,
    font_family: PCWSTR,
    size_dip: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
) -> windows::core::Result<IDWriteTextFormat> {
    let fmt = factory.CreateTextFormat(
        font_family,
        None,
        weight,
        DWRITE_FONT_STYLE_NORMAL,
        windows::Win32::Graphics::DirectWrite::DWRITE_FONT_STRETCH_NORMAL,
        size_dip,
        w!("en-US"),
    )?;
    let _ = fmt.SetTextAlignment(align);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    Ok(fmt)
}

unsafe fn draw_text(
    rt: &ID2D1HwndRenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    if wide.is_empty() {
        return;
    }
    rt.DrawText(
        &wide,
        fmt,
        &rect,
        brush,
        windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}

unsafe fn fill_rounded_rect(
    rt: &ID2D1HwndRenderTarget,
    r: DipRect,
    radius: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: r.x,
            top: r.y,
            right: r.x + r.w,
            bottom: r.y + r.h,
        },
        radiusX: radius,
        radiusY: radius,
    };
    rt.FillRoundedRectangle(&rr, brush);
}

unsafe fn draw_pill_slider(
    rt: &ID2D1HwndRenderTarget,
    rect: DipRect,
    value: f32,
    track: &ID2D1SolidColorBrush,
    fill: &ID2D1SolidColorBrush,
    border: &ID2D1SolidColorBrush,
) {
    let r = rect.h * 0.5;
    fill_rounded_rect(rt, rect, r, track);
    let clamped = value.clamp(0.0, 1.0);
    let fill_w = (rect.w * clamped).max(rect.h);
    fill_rounded_rect(
        rt,
        DipRect { x: rect.x, y: rect.y, w: fill_w, h: rect.h },
        r,
        fill,
    );
    let rr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: rect.x,
            top: rect.y,
            right: rect.x + rect.w,
            bottom: rect.y + rect.h,
        },
        radiusX: r,
        radiusY: r,
    };
    rt.DrawRoundedRectangle(&rr, border, 0.75, None);
}

unsafe fn draw_apple_logo(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    // Crisp vector Apple silhouette scaled around (cx, cy)
    let Ok(geo): windows::core::Result<ID2D1PathGeometry> = factory.CreatePathGeometry() else {
        return;
    };
    let Ok(sink) = geo.Open() else { return };

    let s = 0.56_f32;
    let p = |dx: f32, dy: f32| D2D_POINT_2F {
        x: cx + dx * s,
        y: cy + dy * s,
    };

    // Main body
    sink.BeginFigure(p(0.0, -4.5), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
        point1: p(3.0, -5.8),
        point2: p(6.8, -4.8),
        point3: p(8.2, -2.2),
    });
    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
        point1: p(5.5, -0.5),
        point2: p(5.6, 3.6),
        point3: p(8.6, 4.9),
    });
    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
        point1: p(7.6, 8.2),
        point2: p(5.0, 10.6),
        point3: p(3.0, 10.6),
    });
    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
        point1: p(1.6, 10.6),
        point2: p(1.1, 9.7),
        point3: p(0.0, 9.7),
    });
    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
        point1: p(-1.1, 9.7),
        point2: p(-1.7, 10.6),
        point3: p(-3.1, 10.6),
    });
    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
        point1: p(-5.5, 10.6),
        point2: p(-9.2, 6.2),
        point3: p(-9.2, 0.8),
    });
    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
        point1: p(-9.2, -3.5),
        point2: p(-6.2, -5.8),
        point3: p(-3.5, -5.6),
    });
    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
        point1: p(-1.8, -5.5),
        point2: p(-0.8, -4.6),
        point3: p(0.0, -4.5),
    });
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);

    // Stem/Leaf
    sink.BeginFigure(p(-0.2, -5.4), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
        point1: p(-0.2, -8.5),
        point2: p(2.0, -10.8),
        point3: p(4.5, -11.0),
    });
    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
        point1: p(4.6, -8.0),
        point2: p(2.4, -5.5),
        point3: p(-0.2, -5.4),
    });
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);

    let _ = sink.Close();
    rt.FillGeometry(&geo, brush, None);
}

unsafe fn draw_control_center_icon(
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let w = 13.0;
    let h = 5.4;
    let top_y = cy - 6.2;
    let bot_y = cy + 0.8;

    let top_rr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: cx - w * 0.5,
            top: top_y,
            right: cx + w * 0.5,
            bottom: top_y + h,
        },
        radiusX: h * 0.5,
        radiusY: h * 0.5,
    };
    rt.DrawRoundedRectangle(&top_rr, brush, 1.2, None);
    rt.FillEllipse(
        &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx - w * 0.5 + 2.7, y: top_y + h * 0.5 },
            radiusX: 1.9,
            radiusY: 1.9,
        },
        brush,
    );

    let bot_rr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: cx - w * 0.5,
            top: bot_y,
            right: cx + w * 0.5,
            bottom: bot_y + h,
        },
        radiusX: h * 0.5,
        radiusY: h * 0.5,
    };
    rt.DrawRoundedRectangle(&bot_rr, brush, 1.2, None);
    rt.FillEllipse(
        &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx + w * 0.5 - 2.7, y: bot_y + h * 0.5 },
            radiusX: 1.9,
            radiusY: 1.9,
        },
        brush,
    );
}

unsafe fn draw_wifi_icon(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    base_y: f32,
    active: bool,
    brush: &ID2D1SolidColorBrush,
) {
    rt.FillEllipse(
        &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: base_y + 1.0 },
            radiusX: 1.4,
            radiusY: 1.4,
        },
        brush,
    );

    let stroke = factory.CreateStrokeStyle(
        &D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            ..Default::default()
        },
        None,
    );

    for r in [4.2_f32, 7.2, 10.2] {
        let angle = 44.0 * PI / 180.0;
        let dx = r * angle.sin();
        let dy = r * angle.cos();
        if let Ok(geo) = factory.CreatePathGeometry() {
            if let Ok(sink) = geo.Open() {
                sink.BeginFigure(
                    D2D_POINT_2F { x: cx - dx, y: base_y + 1.0 - dy },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: D2D_POINT_2F { x: cx + dx, y: base_y + 1.0 - dy },
                    size: windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
                rt.DrawGeometry(&geo, brush, 1.45, stroke.as_ref().ok());
            }
        }
    }

    if !active {
        rt.DrawLine(
            D2D_POINT_2F { x: cx - 6.0, y: base_y - 9.0 },
            D2D_POINT_2F { x: cx + 6.0, y: base_y + 2.0 },
            brush,
            1.4,
            stroke.as_ref().ok(),
        );
    }
}

unsafe fn draw_volume_icon(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    cy: f32,
    volume: f32,
    muted: bool,
    brush: &ID2D1SolidColorBrush,
) {
    if let Ok(geo) = factory.CreatePathGeometry() {
        if let Ok(sink) = geo.Open() {
            sink.BeginFigure(D2D_POINT_2F { x: cx - 6.0, y: cy - 2.3 }, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(D2D_POINT_2F { x: cx - 3.2, y: cy - 2.3 });
            sink.AddLine(D2D_POINT_2F { x: cx + 0.5, y: cy - 5.4 });
            sink.AddLine(D2D_POINT_2F { x: cx + 0.5, y: cy + 5.4 });
            sink.AddLine(D2D_POINT_2F { x: cx - 3.2, y: cy + 2.3 });
            sink.AddLine(D2D_POINT_2F { x: cx - 6.0, y: cy + 2.3 });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            rt.FillGeometry(&geo, brush, None);
        }
    }

    if muted || volume <= 0.01 {
        rt.DrawLine(
            D2D_POINT_2F { x: cx + 2.5, y: cy - 2.5 },
            D2D_POINT_2F { x: cx + 6.5, y: cy + 2.5 },
            brush,
            1.4,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F { x: cx + 6.5, y: cy - 2.5 },
            D2D_POINT_2F { x: cx + 2.5, y: cy + 2.5 },
            brush,
            1.4,
            None,
        );
    } else {
        let waves = if volume > 0.55 { 2 } else { 1 };
        for i in 0..waves {
            let r = 3.6 + (i as f32) * 2.8;
            let a = 42.0 * PI / 180.0;
            let dx = r * a.cos();
            let dy = r * a.sin();
            if let Ok(geo) = factory.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    sink.BeginFigure(
                        D2D_POINT_2F { x: cx + 0.5 + dx, y: cy - dy },
                        D2D1_FIGURE_BEGIN_HOLLOW,
                    );
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: D2D_POINT_2F { x: cx + 0.5 + dx, y: cy + dy },
                        size: windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F {
                            width: r,
                            height: r,
                        },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    rt.DrawGeometry(&geo, brush, 1.35, None);
                }
            }
        }
    }
}

unsafe fn draw_battery_icon(
    factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    x: f32,
    y: f32,
    percent: u8,
    charging: bool,
    brush: &ID2D1SolidColorBrush,
) {
    let body = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: x, top: y, right: x + 17.0, bottom: y + 10.0 },
        radiusX: 2.2,
        radiusY: 2.2,
    };
    rt.DrawRoundedRectangle(&body, brush, 1.1, None);
    rt.FillRectangle(
        &D2D_RECT_F { left: x + 17.5, top: y + 3.0, right: x + 19.2, bottom: y + 7.0 },
        brush,
    );
    let fill_w = (13.0 * (percent.min(100) as f32 / 100.0)).max(1.5);
    let fill_color_brush = if charging {
        rt.CreateSolidColorBrush(&rgba(52, 199, 89, 0.95), None).ok()
    } else if percent <= 15 {
        rt.CreateSolidColorBrush(&rgba(255, 69, 58, 0.95), None).ok()
    } else {
        None
    };
    let fill_b = fill_color_brush.as_ref().unwrap_or(brush);
    rt.FillRectangle(
        &D2D_RECT_F { left: x + 2.0, top: y + 2.0, right: x + 2.0 + fill_w, bottom: y + 8.0 },
        fill_b,
    );

    if charging {
        let cx = x + 8.5;
        let cy = y + 5.0;
        if let Ok(geo) = factory.CreatePathGeometry() {
            if let Ok(sink) = geo.Open() {
                sink.BeginFigure(D2D_POINT_2F { x: cx + 0.9, y: cy - 4.8 }, D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(D2D_POINT_2F { x: cx - 2.8, y: cy + 0.3 });
                sink.AddLine(D2D_POINT_2F { x: cx - 0.3, y: cy + 0.3 });
                sink.AddLine(D2D_POINT_2F { x: cx - 0.9, y: cy + 4.8 });
                sink.AddLine(D2D_POINT_2F { x: cx + 2.8, y: cy - 0.3 });
                sink.AddLine(D2D_POINT_2F { x: cx + 0.3, y: cy - 0.3 });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                let _ = sink.Close();
                if let Ok(outline) = rt.CreateSolidColorBrush(&rgba(0, 0, 0, 0.70), None) {
                    rt.DrawGeometry(&geo, &outline, 1.4, None);
                }
                if let Ok(white) = rt.CreateSolidColorBrush(&rgba(255, 255, 255, 1.0), None) {
                    rt.FillGeometry(&geo, &white, None);
                }
            }
        }
    }
}

unsafe fn draw_music_icon(
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    rt.FillEllipse(
        &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx - 2.0, y: cy + 3.5 },
            radiusX: 2.1,
            radiusY: 1.6,
        },
        brush,
    );
    rt.DrawLine(
        D2D_POINT_2F { x: cx, y: cy + 3.5 },
        D2D_POINT_2F { x: cx, y: cy - 4.5 },
        brush,
        1.4,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F { x: cx, y: cy - 4.5 },
        D2D_POINT_2F { x: cx + 4.5, y: cy - 2.8 },
        brush,
        1.6,
        None,
    );
}

unsafe fn draw_bluetooth_icon(
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    rt.DrawLine(
        D2D_POINT_2F { x: cx, y: cy - 6.0 },
        D2D_POINT_2F { x: cx, y: cy + 6.0 },
        brush,
        1.3,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F { x: cx, y: cy - 6.0 },
        D2D_POINT_2F { x: cx + 4.0, y: cy - 2.5 },
        brush,
        1.3,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F { x: cx + 4.0, y: cy - 2.5 },
        D2D_POINT_2F { x: cx - 3.5, y: cy + 2.8 },
        brush,
        1.3,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F { x: cx, y: cy + 6.0 },
        D2D_POINT_2F { x: cx + 4.0, y: cy + 2.5 },
        brush,
        1.3,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F { x: cx + 4.0, y: cy + 2.5 },
        D2D_POINT_2F { x: cx - 3.5, y: cy - 2.8 },
        brush,
        1.3,
        None,
    );
}

unsafe fn draw_prev_icon(rt: &ID2D1HwndRenderTarget, cx: f32, cy: f32, brush: &ID2D1SolidColorBrush) {
    rt.DrawLine(
        D2D_POINT_2F { x: cx - 4.0, y: cy - 4.5 },
        D2D_POINT_2F { x: cx - 4.0, y: cy + 4.5 },
        brush,
        1.6,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F { x: cx + 4.0, y: cy - 4.5 },
        D2D_POINT_2F { x: cx - 2.5, y: cy },
        brush,
        1.6,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F { x: cx - 2.5, y: cy },
        D2D_POINT_2F { x: cx + 4.0, y: cy + 4.5 },
        brush,
        1.6,
        None,
    );
}

unsafe fn draw_next_icon(rt: &ID2D1HwndRenderTarget, cx: f32, cy: f32, brush: &ID2D1SolidColorBrush) {
    rt.DrawLine(
        D2D_POINT_2F { x: cx + 4.0, y: cy - 4.5 },
        D2D_POINT_2F { x: cx + 4.0, y: cy + 4.5 },
        brush,
        1.6,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F { x: cx - 4.0, y: cy - 4.5 },
        D2D_POINT_2F { x: cx + 2.5, y: cy },
        brush,
        1.6,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F { x: cx + 2.5, y: cy },
        D2D_POINT_2F { x: cx - 4.0, y: cy + 4.5 },
        brush,
        1.6,
        None,
    );
}

unsafe fn draw_play_pause_icon(
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    cy: f32,
    playing: bool,
    brush: &ID2D1SolidColorBrush,
) {
    if playing {
        rt.FillRectangle(
            &D2D_RECT_F { left: cx - 4.2, top: cy - 5.0, right: cx - 1.4, bottom: cy + 5.0 },
            brush,
        );
        rt.FillRectangle(
            &D2D_RECT_F { left: cx + 1.4, top: cy - 5.0, right: cx + 4.2, bottom: cy + 5.0 },
            brush,
        );
    } else {
        rt.DrawLine(
            D2D_POINT_2F { x: cx - 3.0, y: cy - 5.0 },
            D2D_POINT_2F { x: cx + 5.0, y: cy },
            brush,
            2.0,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F { x: cx + 5.0, y: cy },
            D2D_POINT_2F { x: cx - 3.0, y: cy + 5.0 },
            brush,
            2.0,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F { x: cx - 3.0, y: cy - 5.0 },
            D2D_POINT_2F { x: cx - 3.0, y: cy + 5.0 },
            brush,
            2.0,
            None,
        );
    }
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

pub fn weekday_short_id(sun0: u16) -> &'static str {
    match sun0 {
        0 => "Min",
        1 => "Sen",
        2 => "Sel",
        3 => "Rab",
        4 => "Kam",
        5 => "Jum",
        6 => "Sab",
        _ => "",
    }
}

pub fn month_short_id(month: u16) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "Mei",
        6 => "Jun",
        7 => "Jul",
        8 => "Agu",
        9 => "Sep",
        10 => "Okt",
        11 => "Nov",
        12 => "Des",
        _ => "",
    }
}
