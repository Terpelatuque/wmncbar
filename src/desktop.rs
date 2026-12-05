use std::cell::RefCell;
use windows::core::{s, PCWSTR};
use windows::Win32::Foundation::{BOOL, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F,
    D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows::Win32::Graphics::Imaging::D2D::IWICImagingFactory2;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone,
    WICBitmapPaletteTypeMedianCut, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, LoadCursorW, PostMessageW,
    RegisterClassExW, SetWindowPos, SystemParametersInfoW, CS_DBLCLKS, HMENU, HWND_BOTTOM,
    IDC_ARROW, SPI_GETDESKWALLPAPER, SWP_NOACTIVATE, SWP_SHOWWINDOW, WINDOWPOS, WM_ERASEBKGND,
    WM_NCHITTEST, WM_PAINT, WM_RBUTTONUP, WM_WINDOWPOSCHANGING, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::state::{log_msg, DESKTOP_CLASS_NAME, WM_APP_DESKTOP_CONTEXT};
use crate::theme::rgba;

struct DesktopRenderState {
    bar_hwnd: HWND,
    d2d_factory: Option<ID2D1Factory>,
    rt: Option<ID2D1HwndRenderTarget>,
    wallpaper_bmp: Option<ID2D1Bitmap>,
    wallpaper_loaded: bool,
}

thread_local! {
    static DESKTOP_STATE: RefCell<DesktopRenderState> = RefCell::new(DesktopRenderState {
        bar_hwnd: HWND::default(),
        d2d_factory: None,
        rt: None,
        wallpaper_bmp: None,
        wallpaper_loaded: false,
    });
}

type SetShellWindowFn = unsafe extern "system" fn(HWND) -> BOOL;

pub fn register_desktop_class(hinstance: HINSTANCE) {
    unsafe {
        let cls_wide: Vec<u16> = DESKTOP_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(desktop_wndproc),
            hInstance: hinstance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(cls_wide.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);
    }
}

pub fn create_desktop_window(
    hinstance: HINSTANCE,
    bar_hwnd: HWND,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
) -> HWND {
    DESKTOP_STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.bar_hwnd = bar_hwnd;
        st.rt = None;
        st.wallpaper_bmp = None;
        st.wallpaper_loaded = false;
    });

    unsafe {
        let cls_wide: Vec<u16> = DESKTOP_CLASS_NAME.encode_utf16().chain(Some(0)).collect();
        let title_wide: Vec<u16> = "wnmcbar Desktop".encode_utf16().chain(Some(0)).collect();
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(cls_wide.as_ptr()),
            PCWSTR(title_wide.as_ptr()),
            WS_POPUP,
            left,
            top,
            width,
            height,
            None,
            HMENU::default(),
            hinstance,
            None,
        )
        .unwrap_or_default();

        if !hwnd.0.is_null() {
            // Register as Shell Window so launching explorer.exe <path> opens a folder window
            // instead of restarting the full Windows desktop/taskbar shell.
            if let Ok(user32) = GetModuleHandleA(s!("user32.dll")) {
                if let Some(proc) = GetProcAddress(user32, s!("SetShellWindow")) {
                    let set_shell: SetShellWindowFn = std::mem::transmute(proc);
                    let ok = set_shell(hwnd);
                    log_msg(&format!("SetShellWindow -> {}", ok.as_bool()));
                }
            }
            let _ = SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                left,
                top,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        hwnd
    }
}

pub fn destroy_desktop_window(hwnd: HWND) {
    if !hwnd.0.is_null() {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
    DESKTOP_STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.rt = None;
        st.wallpaper_bmp = None;
        st.wallpaper_loaded = false;
    });
}

fn load_wallpaper_bitmap(rt: &ID2D1HwndRenderTarget) -> Option<ID2D1Bitmap> {
    unsafe {
        let mut path_buf = [0u16; 512];
        let ok = SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path_buf.len() as u32,
            Some(path_buf.as_mut_ptr() as *mut _),
            Default::default(),
        );
        if ok.is_err() {
            return None;
        }
        let len = path_buf.iter().position(|&c| c == 0).unwrap_or(0);
        if len == 0 {
            return None;
        }
        let path_str = String::from_utf16_lossy(&path_buf[..len]);
        if !std::path::Path::new(&path_str).exists() {
            return None;
        }

        let factory: IWICImagingFactory2 =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(path_buf.as_ptr()),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )
            .ok()?;
        rt.CreateBitmapFromWicBitmap(&converter, None).ok()
    }
}

unsafe extern "system" fn desktop_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_WINDOWPOSCHANGING => {
            let wp = lparam.0 as *mut WINDOWPOS;
            if !wp.is_null() {
                (*wp).hwndInsertAfter = HWND_BOTTOM;
            }
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(1), // HTCLIENT
        WM_RBUTTONUP => {
            DESKTOP_STATE.with(|s| {
                let st = s.borrow();
                if !st.bar_hwnd.0.is_null() {
                    let _ = PostMessageW(st.bar_hwnd, WM_APP_DESKTOP_CONTEXT, wparam, lparam);
                }
            });
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            paint_desktop(hwnd);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn paint_desktop(hwnd: HWND) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let w = (rc.right - rc.left).max(1) as u32;
    let h = (rc.bottom - rc.top).max(1) as u32;

    DESKTOP_STATE.with(|s| {
        let mut st = s.borrow_mut();
        if st.d2d_factory.is_none() {
            st.d2d_factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok();
        }
        let Some(factory) = st.d2d_factory.clone() else { return };

        if st.rt.is_none() {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                ..Default::default()
            };
            let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U { width: w, height: h },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            st.rt = factory.CreateHwndRenderTarget(&props, &hprops).ok();
        }

        let Some(rt) = st.rt.clone() else { return };
        let _ = rt.Resize(&D2D_SIZE_U { width: w, height: h });

        if !st.wallpaper_loaded {
            st.wallpaper_loaded = true;
            st.wallpaper_bmp = load_wallpaper_bitmap(&rt);
        }

        rt.BeginDraw();
        if let Some(bmp) = &st.wallpaper_bmp {
            let bsize = bmp.GetSize();
            let cw = w as f32;
            let ch = h as f32;
            let scale = (cw / bsize.width.max(1.0)).max(ch / bsize.height.max(1.0));
            let dw = bsize.width * scale;
            let dh = bsize.height * scale;
            let dx = (cw - dw) * 0.5;
            let dy = (ch - dh) * 0.5;
            let dest = D2D_RECT_F { left: dx, top: dy, right: dx + dw, bottom: dy + dh };
            rt.DrawBitmap(
                bmp,
                Some(&dest),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        } else {
            // Sleek macOS Sequoia deep dusk gradient fallback
            rt.Clear(Some(&D2D1_COLOR_F { r: 0.06, g: 0.09, b: 0.16, a: 1.0 }));
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: rgba(16, 26, 52, 1.0) },
                D2D1_GRADIENT_STOP { position: 0.55, color: rgba(29, 55, 89, 1.0) },
                D2D1_GRADIENT_STOP { position: 1.0, color: rgba(14, 21, 38, 1.0) },
            ];
            if let Ok(sc) = rt.CreateGradientStopCollection(
                &stops,
                windows::Win32::Graphics::Direct2D::D2D1_GAMMA_2_2,
                windows::Win32::Graphics::Direct2D::D2D1_EXTEND_MODE_CLAMP,
            ) {
                let gprops = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    endPoint: D2D_POINT_2F { x: w as f32, y: h as f32 },
                };
                if let Ok(brush) = rt.CreateLinearGradientBrush(&gprops, None, &sc) {
                    rt.FillRectangle(
                        &D2D_RECT_F { left: 0.0, top: 0.0, right: w as f32, bottom: h as f32 },
                        &brush,
                    );
                }
            }
        }
        if rt.EndDraw(None, None).is_err() {
            st.rt = None;
            st.wallpaper_bmp = None;
            st.wallpaper_loaded = false;
        }
    });
}
