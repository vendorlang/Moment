use crate::config::{app_data_dir, default_clips_dir, load_config};
use chrono::{DateTime, Local};
use image::{ImageFormat, RgbaImage};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder,
};
#[cfg(not(target_os = "windows"))]
use tauri_plugin_opener::OpenerExt;

static SCREENSHOT_SEQ: AtomicU64 = AtomicU64::new(0);
static OVERLAY_SHOWN_SEQ: AtomicU64 = AtomicU64::new(0);
static FROZEN_CAPTURE: Mutex<Option<FrozenCapture>> = Mutex::new(None);

const BMP_HEADER_LEN: usize = 54;

struct FrozenCapture {
    seq: u64,
    mode: String,
    highlight_style: String,
    width: u32,
    height: u32,
    cursor_rx: f64,
    cursor_ry: f64,
    /// Complete 54-byte top-down 32-bit BMP header followed immediately by raw BGRA pixels.
    bmp: Vec<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LoupePatchPayload {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub hex: String,
    pub px: u32,
    pub py: u32,
    /// 15x15 RGBA patch (900 bytes) for instant Frame-1 picker loupe without waiting for full-screen BMP decode.
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScreenshotReadyPayload {
    pub seq: u64,
    pub mode: String,
    pub highlight_style: String,
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub cursor_rx: f64,
    pub cursor_ry: f64,
    pub initial_loupe: Option<LoupePatchPayload>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ColorPickedPayload {
    pub hex: String,
    pub formatted: String,
    pub format: String,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub x: u32,
    pub y: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScreenshotItem {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub created_at: String,
    pub modified_epoch: u64,
    pub width: u32,
    pub height: u32,
    pub thumbnail_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScreenshotPreview {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub thumbnail_path: Option<String>,
}

fn screenshot_thumbnails_dir() -> PathBuf {
    let dir = app_data_dir().join("thumbnails");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn screenshot_thumbnail_file(path: &Path) -> Option<PathBuf> {
    let fname = path.file_name()?.to_string_lossy();
    Some(screenshot_thumbnails_dir().join(format!("shot_{fname}.jpg")))
}

fn cached_screenshot_thumbnail_only(
    path: &Path,
    src_mtime: Option<std::time::SystemTime>,
) -> Option<String> {
    let thumb = screenshot_thumbnail_file(path)?;
    if let Ok(tmeta) = fs::metadata(&thumb) {
        if tmeta.len() > 0 {
            let fresh = match (src_mtime, tmeta.modified().ok()) {
                (Some(sm), Some(tm)) => tm >= sm,
                _ => true,
            };
            if fresh {
                return Some(thumb.to_string_lossy().to_string());
            }
        }
    }
    None
}

fn ensure_screenshot_thumbnail_and_dims(path: &Path) -> (u32, u32, Option<String>) {
    let src_mtime = fs::metadata(path).and_then(|m| m.modified()).ok();
    if let Some(cached) = cached_screenshot_thumbnail_only(path, src_mtime) {
        let (w, h) = image::image_dimensions(path).unwrap_or((0, 0));
        return (w, h, Some(cached));
    }

    let Some(thumb) = screenshot_thumbnail_file(path) else {
        let (w, h) = image::image_dimensions(path).unwrap_or((0, 0));
        return (w, h, None);
    };

    let Ok(img) = image::open(path) else {
        let (w, h) = image::image_dimensions(path).unwrap_or((0, 0));
        return (w, h, None);
    };
    let (w, h) = (img.width(), img.height());
    let resized = if w > 480 {
        let new_h = ((h as u64 * 480) / w.max(1) as u64).max(1) as u32;
        img.resize_exact(480, new_h, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgb = resized.to_rgb8();
    let Some(file) = fs::File::create(&thumb).ok() else {
        return (w, h, None);
    };
    let mut writer = std::io::BufWriter::new(file);
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 82);
    if enc.encode_image(&rgb).is_ok() {
        (w, h, Some(thumb.to_string_lossy().to_string()))
    } else {
        let _ = fs::remove_file(&thumb);
        (w, h, None)
    }
}

pub fn screenshots_dir() -> PathBuf {
    let cfg = load_config();
    let dir = if let Some(custom) = cfg.screenshots_dir.as_ref().filter(|s| !s.trim().is_empty()) {
        PathBuf::from(custom)
    } else {
        let base = cfg
            .clips_dir
            .as_ref()
            .map(PathBuf::from)
            .unwrap_or_else(default_clips_dir);
        base.join("Screenshots")
    };
    let _ = fs::create_dir_all(&dir);
    dir
}

#[cfg(target_os = "windows")]
mod freeze_backdrop {
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::{Mutex, Once};
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, CreateCompatibleDC, DeleteDC, DeleteObject, EndPaint, GetDC,
        RedrawWindow, ReleaseDC, SelectObject, HBITMAP, HDC, HGDIOBJ, PAINTSTRUCT,
        RDW_INVALIDATE, RDW_UPDATENOW, SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, LoadCursorW, PostMessageW,
        RegisterClassW, SetWindowPos, ShowWindow, TranslateMessage, CS_OWNDC, HWND_TOPMOST,
        IDC_CROSS, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, WM_APP,
        WM_ERASEBKGND, WM_PAINT, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_POPUP,
    };

    const WM_BACKDROP_SHOW: u32 = WM_APP + 101;
    const WM_BACKDROP_HIDE: u32 = WM_APP + 102;

    struct BackdropData {
        hbitmap: isize,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    }

    static INIT: Once = Once::new();
    static BACKDROP_HWND: AtomicIsize = AtomicIsize::new(0);
    static BACKDROP_VISIBLE: AtomicBool = AtomicBool::new(false);
    static OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);
    static OVERLAY_VISIBLE: AtomicBool = AtomicBool::new(false);
    static PENDING_SHOW: Mutex<Option<BackdropData>> = Mutex::new(None);
    static CURRENT_BMP: Mutex<Option<(isize, i32, i32)>> = Mutex::new(None);
    static MEM_DC: AtomicIsize = AtomicIsize::new(0);

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            match msg {
                WM_ERASEBKGND => LRESULT(1),
                WM_PAINT => {
                    let mut ps = PAINTSTRUCT::default();
                    let hdc = BeginPaint(hwnd, &mut ps);
                    if let Ok(guard) = CURRENT_BMP.lock() {
                        if let Some((hb_raw, w, h)) = *guard {
                            let mem_raw = MEM_DC.load(Ordering::Acquire);
                            if hb_raw != 0 && mem_raw != 0 {
                                let hdc_mem = HDC(mem_raw as *mut std::ffi::c_void);
                                let hbmp = HBITMAP(hb_raw as *mut std::ffi::c_void);
                                let old = SelectObject(hdc_mem, hbmp.into());
                                let _ = BitBlt(hdc, 0, 0, w, h, Some(hdc_mem), 0, 0, SRCCOPY);
                                let _ = SelectObject(hdc_mem, old);
                            }
                        }
                    }
                    let _ = EndPaint(hwnd, &ps);
                    LRESULT(0)
                }
                WM_BACKDROP_SHOW => {
                    if let Ok(mut pending) = PENDING_SHOW.lock() {
                        if let Some(data) = pending.take() {
                            if let Ok(mut cur) = CURRENT_BMP.lock() {
                                if let Some((old_hb, _, _)) =
                                    cur.replace((data.hbitmap, data.w, data.h))
                                {
                                    if old_hb != 0 {
                                        let _ =
                                            DeleteObject(HGDIOBJ(old_hb as *mut std::ffi::c_void));
                                    }
                                }
                            }
                            // Never jump above an already-visible screenshot-overlay window.
                            let insert_after = if OVERLAY_VISIBLE.load(Ordering::Acquire) {
                                let ov = OVERLAY_HWND.load(Ordering::Acquire);
                                if ov != 0 {
                                    HWND(ov as *mut std::ffi::c_void)
                                } else {
                                    HWND_TOPMOST
                                }
                            } else {
                                HWND_TOPMOST
                            };
                            let _ = SetWindowPos(
                                hwnd,
                                Some(insert_after),
                                data.x,
                                data.y,
                                data.w,
                                data.h,
                                SWP_NOACTIVATE | SWP_SHOWWINDOW,
                            );
                            let _ =
                                RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
                            BACKDROP_VISIBLE.store(true, Ordering::Release);
                        }
                    }
                    LRESULT(0)
                }
                WM_BACKDROP_HIDE => {
                    BACKDROP_VISIBLE.store(false, Ordering::Release);
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    if let Ok(mut cur) = CURRENT_BMP.lock() {
                        if let Some((old_hb, _, _)) = cur.take() {
                            if old_hb != 0 {
                                let _ = DeleteObject(HGDIOBJ(old_hb as *mut std::ffi::c_void));
                            }
                        }
                    }
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }

    pub fn ensure_started() {
        INIT.call_once(|| {
            let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
            std::thread::spawn(move || unsafe {
                let class_name = w!("MomentFreezeBackdrop");
                let wc = WNDCLASSW {
                    style: CS_OWNDC,
                    lpfnWndProc: Some(wnd_proc),
                    hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                    lpszClassName: class_name,
                    ..Default::default()
                };
                RegisterClassW(&wc);

                let hdc_screen = GetDC(None);
                let mem = CreateCompatibleDC(Some(hdc_screen));
                ReleaseDC(None, hdc_screen);
                if !mem.is_invalid() {
                    MEM_DC.store(mem.0 as isize, Ordering::Release);
                }

                let Ok(hwnd) = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class_name,
                    w!("Moment Freeze"),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                ) else {
                    let _ = tx.send(());
                    return;
                };

                let disable_anim: i32 = 1;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_TRANSITIONS_FORCEDISABLED,
                    &disable_anim as *const i32 as *const std::ffi::c_void,
                    std::mem::size_of::<i32>() as u32,
                );

                BACKDROP_HWND.store(hwnd.0 as isize, Ordering::Release);
                let _ = tx.send(());

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                let m = MEM_DC.swap(0, Ordering::AcqRel);
                if m != 0 {
                    let _ = DeleteDC(HDC(m as *mut std::ffi::c_void));
                }
            });
            let _ = rx.recv_timeout(std::time::Duration::from_millis(500));
        });
    }

    pub fn set_overlay_state(overlay_hwnd: HWND, visible: bool) {
        OVERLAY_HWND.store(overlay_hwnd.0 as isize, Ordering::Release);
        OVERLAY_VISIBLE.store(visible, Ordering::Release);
        if visible {
            place_behind(overlay_hwnd);
        }
    }

    pub fn show(hbitmap: HBITMAP, x: i32, y: i32, w: u32, h: u32) {
        ensure_started();
        let raw_hwnd = BACKDROP_HWND.load(Ordering::Acquire);
        if raw_hwnd == 0 {
            unsafe {
                let _ = DeleteObject(hbitmap.into());
            }
            return;
        }
        if let Ok(mut pending) = PENDING_SHOW.lock() {
            if let Some(old) = pending.replace(BackdropData {
                hbitmap: hbitmap.0 as isize,
                x,
                y,
                w: w as i32,
                h: h as i32,
            }) {
                if old.hbitmap != 0 {
                    unsafe {
                        let _ = DeleteObject(HGDIOBJ(old.hbitmap as *mut std::ffi::c_void));
                    }
                }
            }
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(raw_hwnd as *mut std::ffi::c_void)),
                WM_BACKDROP_SHOW,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub fn hide() {
        OVERLAY_VISIBLE.store(false, Ordering::Release);
        let raw_hwnd = BACKDROP_HWND.load(Ordering::Acquire);
        if raw_hwnd == 0 {
            return;
        }
        if let Ok(mut pending) = PENDING_SHOW.lock() {
            if let Some(old) = pending.take() {
                if old.hbitmap != 0 {
                    unsafe {
                        let _ = DeleteObject(HGDIOBJ(old.hbitmap as *mut std::ffi::c_void));
                    }
                }
            }
        }
        if !BACKDROP_VISIBLE.load(Ordering::Acquire) {
            return;
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(raw_hwnd as *mut std::ffi::c_void)),
                WM_BACKDROP_HIDE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub fn ensure_hidden_before_capture() {
        if !BACKDROP_VISIBLE.load(Ordering::Acquire) {
            return;
        }
        hide();
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(80);
        while BACKDROP_VISIBLE.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    pub fn place_behind(overlay_hwnd: HWND) {
        let raw_hwnd = BACKDROP_HWND.load(Ordering::Acquire);
        if raw_hwnd == 0 || !BACKDROP_VISIBLE.load(Ordering::Acquire) {
            return;
        }
        unsafe {
            let _ = SetWindowPos(
                HWND(raw_hwnd as *mut std::ffi::c_void),
                Some(overlay_hwnd),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

fn extract_loupe_patch_rgba(
    bgra: &[u8],
    full_w: u32,
    full_h: u32,
    rx: f64,
    ry: f64,
) -> LoupePatchPayload {
    const GRID: i32 = 15;
    const HALF: i32 = 7;
    let w = full_w.max(1) as i32;
    let h = full_h.max(1) as i32;
    let px = ((rx.clamp(0.0, 1.0)) * (w - 1) as f64).round() as i32;
    let py = ((ry.clamp(0.0, 1.0)) * (h - 1) as f64).round() as i32;

    let mut rgba = vec![0u8; (GRID * GRID * 4) as usize];
    for dy in -HALF..=HALF {
        let sy = py + dy;
        for dx in -HALF..=HALF {
            let sx = px + dx;
            let out_idx = (((dy + HALF) * GRID + (dx + HALF)) * 4) as usize;
            if sx >= 0 && sx < w && sy >= 0 && sy < h {
                let src_idx = ((sy as usize) * (w as usize) + (sx as usize)) * 4;
                if src_idx + 2 < bgra.len() {
                    rgba[out_idx] = bgra[src_idx + 2];
                    rgba[out_idx + 1] = bgra[src_idx + 1];
                    rgba[out_idx + 2] = bgra[src_idx];
                    rgba[out_idx + 3] = 255;
                    continue;
                }
            }
            rgba[out_idx] = 9;
            rgba[out_idx + 1] = 9;
            rgba[out_idx + 2] = 11;
            rgba[out_idx + 3] = 255;
        }
    }

    let c_off = ((HALF * GRID + HALF) * 4) as usize;
    let r = rgba[c_off];
    let g = rgba[c_off + 1];
    let b = rgba[c_off + 2];
    let hex = format!("#{r:02X}{g:02X}{b:02X}");
    LoupePatchPayload {
        r,
        g,
        b,
        hex,
        px: px.max(0) as u32,
        py: py.max(0) as u32,
        rgba,
    }
}

#[tauri::command]
pub fn sample_frozen_loupe(rx: f64, ry: f64) -> Option<LoupePatchPayload> {
    FROZEN_CAPTURE.lock().ok().and_then(|g| {
        g.as_ref().and_then(|c| {
            let bgra = c.bmp.get(BMP_HEADER_LEN..)?;
            Some(extract_loupe_patch_rgba(bgra, c.width, c.height, rx, ry))
        })
    })
}

#[cfg(target_os = "windows")]
fn capture_region_gdi_bmp_and_hbitmap(
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) -> Result<(Vec<u8>, windows::Win32::Graphics::Gdi::HBITMAP), String> {
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, SRCCOPY,
    };

    unsafe {
        let hdc_screen = GetDC(None);
        if hdc_screen.is_invalid() {
            return Err("Failed to acquire screen DC.".into());
        }
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        if hdc_mem.is_invalid() {
            ReleaseDC(None, hdc_screen);
            return Err("Failed to create memory DC.".into());
        }

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w as i32;
        bmi.bmiHeader.biHeight = -(h as i32); // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;

        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbitmap = match CreateDIBSection(Some(hdc_mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        {
            Ok(hb) => hb,
            Err(e) => {
                let _ = DeleteDC(hdc_mem);
                ReleaseDC(None, hdc_screen);
                return Err(format!("CreateDIBSection failed: {e}"));
            }
        };

        let old_obj = SelectObject(hdc_mem, hbitmap.into());
        let blt_ok = BitBlt(
            hdc_mem,
            0,
            0,
            w as i32,
            h as i32,
            Some(hdc_screen),
            x,
            y,
            SRCCOPY | CAPTUREBLT,
        );

        let byte_len = (w as usize) * (h as usize) * 4;
        let total_len = BMP_HEADER_LEN + byte_len;
        let mut bmp = Vec::with_capacity(total_len);
        if blt_ok.is_ok() && !bits.is_null() {
            let file_size = total_len as u32;
            let mut hdr = [0u8; BMP_HEADER_LEN];
            hdr[0..2].copy_from_slice(b"BM");
            hdr[2..6].copy_from_slice(&file_size.to_le_bytes());
            hdr[10..14].copy_from_slice(&(BMP_HEADER_LEN as u32).to_le_bytes());
            hdr[14..18].copy_from_slice(&40u32.to_le_bytes());
            hdr[18..22].copy_from_slice(&(w as i32).to_le_bytes());
            hdr[22..26].copy_from_slice(&(-(h as i32)).to_le_bytes());
            hdr[26..28].copy_from_slice(&1u16.to_le_bytes());
            hdr[28..30].copy_from_slice(&32u16.to_le_bytes());
            hdr[34..38].copy_from_slice(&(byte_len as u32).to_le_bytes());
            bmp.extend_from_slice(&hdr);
            // Copy GDI DIB bits directly into spare capacity without a redundant 16-32MB zero-fill.
            std::ptr::copy_nonoverlapping(
                bits as *const u8,
                bmp.as_mut_ptr().add(BMP_HEADER_LEN),
                byte_len,
            );
            bmp.set_len(total_len);
        }

        SelectObject(hdc_mem, old_obj);
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(None, hdc_screen);

        if let Err(e) = blt_ok {
            let _ = DeleteObject(hbitmap.into());
            return Err(format!("BitBlt failed: {e}"));
        }
        if bmp.len() != total_len {
            let _ = DeleteObject(hbitmap.into());
            return Err("Capture buffer was empty.".into());
        }
        // Transfer hbitmap ownership directly to the native Win32 freeze backdrop for <1ms display!
        Ok((bmp, hbitmap))
    }
}

/// Serve the latest in-memory frozen BMP directly to WebView2 via the `frozen://` custom protocol.
pub fn get_frozen_bmp_bytes(seq: u64) -> Option<Vec<u8>> {
    FROZEN_CAPTURE.lock().ok().and_then(|g| {
        g.as_ref()
            .filter(|c| seq == 0 || c.seq == seq)
            .map(|c| c.bmp.clone())
    })
}

#[cfg(target_os = "windows")]
fn set_overlay_memory_level(win: &tauri::WebviewWindow, low: bool) {
    let _ = win.with_webview(move |wv| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows_core::Interface;

        let controller = wv.controller();
        if !low {
            let _ = controller.SetIsVisible(true);
        }
        if let Ok(core) = controller.CoreWebView2() {
            if !low {
                if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                    let _ = core3.Resume();
                }
            }
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let level = if low {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                } else {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                };
                let _ = core19.SetMemoryUsageTargetLevel(level);
            }
        }
    });
}

#[cfg(target_os = "windows")]
fn position_overlay_hidden(
    win: &tauri::WebviewWindow,
    phys_x: i32,
    phys_y: i32,
    phys_w: u32,
    phys_h: u32,
) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE,
    };

    if let Ok(raw) = win.hwnd() {
        let ok = unsafe {
            SetWindowPos(
                HWND(raw.0),
                Some(HWND_TOPMOST),
                phys_x,
                phys_y,
                phys_w as i32,
                phys_h as i32,
                SWP_NOACTIVATE,
            )
        };
        if ok.is_ok() {
            return;
        }
    }
    let _ = win.set_position(PhysicalPosition::new(phys_x, phys_y));
    let _ = win.set_size(PhysicalSize::new(phys_w, phys_h));
}

#[cfg(target_os = "windows")]
fn disable_window_animations(win: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
    if let Ok(raw) = win.hwnd() {
        let val: i32 = 1;
        unsafe {
            let _ = DwmSetWindowAttribute(
                HWND(raw.0),
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &val as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}

pub fn prewarm_screenshot_overlay(app: &AppHandle) {
    #[cfg(target_os = "windows")]
    freeze_backdrop::ensure_started();

    let app_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        if app_main.get_webview_window("screenshot-overlay").is_none() {
            if let Ok(w) = WebviewWindowBuilder::new(
                &app_main,
                "screenshot-overlay",
                WebviewUrl::App("index.html?screenshot=1".into()),
            )
            .title("Moment Screenshot")
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .inner_size(1.0, 1.0)
            .visible(false)
            .build()
            {
                #[cfg(target_os = "windows")]
                disable_window_animations(&w);
            }
        }
    });
    let app_idle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(2200));
        if SCREENSHOT_SEQ.load(Ordering::Acquire) == 0 {
            let app_m = app_idle.clone();
            let _ = app_idle.run_on_main_thread(move || {
                if let Some(w) = app_m.get_webview_window("screenshot-overlay") {
                    if !w.is_visible().unwrap_or(false) {
                        // Keep renderer warm (skip TrySuspend) so the freeze-frame wakes in <1ms,
                        // while lowering WebView2 memory target & keeping the swapchain 1x1.
                        #[cfg(target_os = "windows")]
                        set_overlay_memory_level(&w, true);
                    }
                }
            });
        }
    });
}

pub fn begin_screenshot_overlay(app: &AppHandle) -> Result<(), String> {
    let cfg = load_config();
    if cfg.screenshot_save_to_storage && cfg.storage_sense_screenshots_enabled {
        if let Err(err) = crate::config::check_screenshots_storage_limit() {
            let detail = err
                .strip_prefix(crate::config::STORAGE_LIMIT_ERR_PREFIX)
                .unwrap_or(&err);
            crate::overlay::show_screen_notification(
                app,
                "Storage limit reached",
                Some(detail),
                "error",
            );
            let _ = app.emit("screenshot-storage-blocked", detail.to_string());
            return Err(err);
        }
    }
    begin_screenshot_overlay_with_mode(app, "capture", cfg.screenshot_highlight_style)
}

pub fn begin_color_picker_overlay(app: &AppHandle) -> Result<(), String> {
    begin_screenshot_overlay_with_mode(app, "picker", String::new())
}

#[cfg(target_os = "windows")]
fn virtual_screen_bounds(app: &AppHandle) -> Result<(i32, i32, u32, u32), String> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if vw > 0 && vh > 0 {
            return Ok((vx, vy, vw as u32, vh as u32));
        }
    }
    let chosen = app
        .primary_monitor()
        .ok()
        .flatten()
        .ok_or_else(|| "No monitor found for screenshot.".to_string())?;
    let pos = chosen.position();
    let size = chosen.size();
    Ok((pos.x, pos.y, size.width, size.height))
}

#[cfg(target_os = "windows")]
fn cursor_ratio_in_bounds(phys_x: i32, phys_y: i32, phys_w: u32, phys_h: u32) -> (f64, f64) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        let rx = ((pt.x - phys_x) as f64 / phys_w.max(1) as f64).clamp(0.0, 1.0);
        let ry = ((pt.y - phys_y) as f64 / phys_h.max(1) as f64).clamp(0.0, 1.0);
        (rx, ry)
    } else {
        (0.5, 0.5)
    }
}

fn show_screenshot_overlay_ready_inner(app: &AppHandle, seq: u64) {
    if seq == 0 || seq != SCREENSHOT_SEQ.load(Ordering::Acquire) {
        return;
    }
    let prev = OVERLAY_SHOWN_SEQ.load(Ordering::Acquire);
    if prev >= seq {
        return;
    }
    if OVERLAY_SHOWN_SEQ
        .compare_exchange(prev, seq, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let app_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        if seq != SCREENSHOT_SEQ.load(Ordering::Acquire) {
            return;
        }
        if let Some(win) = app_main.get_webview_window("screenshot-overlay") {
            let _ = win.show();
            let _ = win.set_focus();
            #[cfg(target_os = "windows")]
            if let Ok(raw) = win.hwnd() {
                freeze_backdrop::set_overlay_state(
                    windows::Win32::Foundation::HWND(raw.0),
                    true,
                );
            }
        }
    });
}

#[tauri::command]
pub fn show_screenshot_overlay_ready(app: AppHandle, seq: u64) {
    show_screenshot_overlay_ready_inner(&app, seq);
}

fn begin_screenshot_overlay_with_mode(
    app: &AppHandle,
    mode: &str,
    highlight_style: String,
) -> Result<(), String> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, mode, highlight_style);
        return Err("Screenshots are currently only implemented on Windows.".into());
    }

    #[cfg(target_os = "windows")]
    {
        // If a previous backdrop was still visible, hide it before BitBlt so we capture live desktop.
        freeze_backdrop::ensure_hidden_before_capture();

        let (phys_x, phys_y, phys_w, phys_h) = virtual_screen_bounds(app)?;
        let (cursor_rx, cursor_ry) = cursor_ratio_in_bounds(phys_x, phys_y, phys_w, phys_h);

        // Kick off transparent WebView2 overlay wake-up & resize IN PARALLEL with GDI screen capture.
        let app_prep = app.clone();
        let _ = app.run_on_main_thread(move || {
            let win = if let Some(existing) = app_prep.get_webview_window("screenshot-overlay") {
                existing
            } else {
                match WebviewWindowBuilder::new(
                    &app_prep,
                    "screenshot-overlay",
                    WebviewUrl::App("index.html?screenshot=1".into()),
                )
                .title("Moment Screenshot")
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .visible(false)
                .build()
                {
                    Ok(w) => w,
                    Err(_) => return,
                }
            };
            disable_window_animations(&win);
            let _ = win.set_shadow(false);
            set_overlay_memory_level(&win, false);
            position_overlay_hidden(&win, phys_x, phys_y, phys_w, phys_h);
        });

        // Capture full virtual desktop into an HBITMAP + in-memory BMP (zero disk I/O).
        let (bmp, hbitmap) = capture_region_gdi_bmp_and_hbitmap(phys_x, phys_y, phys_w, phys_h)?;

        // INSTANTLY freeze the desktop via native Win32 GDI BitBlt (<1ms, zero WebView2 decode wait!).
        freeze_backdrop::show(hbitmap, phys_x, phys_y, phys_w, phys_h);

        let seq = SCREENSHOT_SEQ.fetch_add(1, Ordering::AcqRel) + 1;

        let mode_str = mode.to_string();
        let highlight_style = if highlight_style.is_empty() {
            "accent_rounded".to_string()
        } else {
            highlight_style
        };
        let initial_loupe = if mode_str == "picker" {
            bmp.get(BMP_HEADER_LEN..)
                .map(|bgra| extract_loupe_patch_rgba(bgra, phys_w, phys_h, cursor_rx, cursor_ry))
        } else {
            None
        };
        let payload = ScreenshotReadyPayload {
            seq,
            mode: mode_str.clone(),
            highlight_style: highlight_style.clone(),
            path: format!("{seq}.bmp"),
            width: phys_w,
            height: phys_h,
            cursor_rx,
            cursor_ry,
            initial_loupe,
        };

        if let Ok(mut guard) = FROZEN_CAPTURE.lock() {
            *guard = Some(FrozenCapture {
                seq,
                mode: mode_str,
                highlight_style,
                width: phys_w,
                height: phys_h,
                cursor_rx,
                cursor_ry,
                bmp,
            });
        }

        // Emit lightweight payload to the already-warm transparent overlay (NO 33MB image needed to show!).
        let app_emit = app.clone();
        let _ = app.run_on_main_thread(move || {
            let _ = app_emit.emit_to("screenshot-overlay", "screenshot-ready", payload);
        });

        // Fast safety fallback (80ms) in case JS hasn't already called show_screenshot_overlay_ready.
        let app_fallback = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(80));
            show_screenshot_overlay_ready_inner(&app_fallback, seq);
        });

        Ok(())
    }
}

#[tauri::command]
pub async fn trigger_screenshot(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || begin_screenshot_overlay(&app))
        .await
        .map_err(|e| format!("Screenshot task failed: {e}"))?
}

#[tauri::command]
pub async fn trigger_color_picker(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || begin_color_picker_overlay(&app))
        .await
        .map_err(|e| format!("Color picker task failed: {e}"))?
}

#[tauri::command]
pub fn get_frozen_screenshot() -> Option<ScreenshotReadyPayload> {
    FROZEN_CAPTURE.lock().ok().and_then(|g| {
        g.as_ref().map(|c| ScreenshotReadyPayload {
            seq: c.seq,
            mode: c.mode.clone(),
            highlight_style: c.highlight_style.clone(),
            path: format!("{}.bmp", c.seq),
            width: c.width,
            height: c.height,
            cursor_rx: c.cursor_rx,
            cursor_ry: c.cursor_ry,
            initial_loupe: if c.mode == "picker" {
                c.bmp
                    .get(BMP_HEADER_LEN..)
                    .map(|bgra| extract_loupe_patch_rgba(bgra, c.width, c.height, c.cursor_rx, c.cursor_ry))
            } else {
                None
            },
        })
    })
}

fn copy_text_to_clipboard_sync(text: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::{GlobalFree, HANDLE};
        use windows::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        };
        use windows::Win32::System::Memory::{
            GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
        };
        const CF_UNICODETEXT: u32 = 13;

        let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = utf16.len() * 2;
        unsafe {
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len)
                .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
            let ptr = GlobalLock(hmem);
            if ptr.is_null() {
                let _ = GlobalFree(Some(hmem));
                return Err("GlobalLock failed".into());
            }
            std::ptr::copy_nonoverlapping(utf16.as_ptr() as *const u8, ptr as *mut u8, byte_len);
            let _ = GlobalUnlock(hmem);

            let mut opened = false;
            for _ in 0..8 {
                if OpenClipboard(None).is_ok() {
                    opened = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            if !opened {
                let _ = GlobalFree(Some(hmem));
                return Err("Failed to open Windows clipboard".into());
            }
            let _ = EmptyClipboard();
            let res = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(hmem.0)));
            let _ = CloseClipboard();
            if res.is_err() {
                let _ = GlobalFree(Some(hmem));
                return Err("SetClipboardData(CF_UNICODETEXT) failed".into());
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn copy_bgra_region_to_clipboard_sync(
    bgra: &[u8],
    full_w: u32,
    x0: u32,
    y0: u32,
    cw: u32,
    ch: u32,
) -> Result<(), String> {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };
    const CF_DIB: u32 = 8;

    let hdr_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let crop_row_bytes = (cw as usize) * 4;
    let pixel_bytes = crop_row_bytes * (ch as usize);
    let total_size = hdr_size + pixel_bytes;

    let hdr = BITMAPINFOHEADER {
        biSize: hdr_size as u32,
        biWidth: cw as i32,
        biHeight: ch as i32, // positive => bottom-up DIB (universally supported)
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: pixel_bytes as u32,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };

    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, total_size)
            .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            return Err("GlobalLock failed".into());
        }

        std::ptr::copy_nonoverlapping(&hdr as *const BITMAPINFOHEADER as *const u8, ptr, hdr_size);

        let full_row_bytes = (full_w as usize) * 4;
        let dst_pixels = std::slice::from_raw_parts_mut(ptr.add(hdr_size), pixel_bytes);
        for dst_row in 0..(ch as usize) {
            let src_row = (y0 as usize) + (ch as usize - 1 - dst_row);
            let src_off = src_row * full_row_bytes + (x0 as usize) * 4;
            let dst_off = dst_row * crop_row_bytes;
            let src_slice = &bgra[src_off..src_off + crop_row_bytes];
            let dst_slice = &mut dst_pixels[dst_off..dst_off + crop_row_bytes];
            dst_slice.copy_from_slice(src_slice);
            for px in dst_slice.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }

        let _ = GlobalUnlock(hmem);

        let mut opened = false;
        for _ in 0..8 {
            if OpenClipboard(None).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if !opened {
            let _ = GlobalFree(Some(hmem));
            return Err("Failed to open Windows clipboard".into());
        }
        let _ = EmptyClipboard();
        let res = SetClipboardData(CF_DIB, Some(HANDLE(hmem.0)));
        let _ = CloseClipboard();
        if res.is_err() {
            let _ = GlobalFree(Some(hmem));
            return Err("SetClipboardData(CF_DIB) failed".into());
        }
    }
    Ok(())
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let l = (max + min) / 2.0;
    let s = if d == 0.0 {
        0.0
    } else {
        d / (1.0 - (2.0 * l - 1.0).abs())
    };
    let mut h = if d == 0.0 {
        0.0
    } else if max == rf {
        60.0 * (((gf - bf) / d) % 6.0)
    } else if max == gf {
        60.0 * (((bf - rf) / d) + 2.0)
    } else {
        60.0 * (((rf - gf) / d) + 4.0)
    };
    if h < 0.0 {
        h += 360.0;
    }
    (
        h.round() as u16 % 360,
        (s * 100.0).round() as u8,
        (l * 100.0).round() as u8,
    )
}

fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let s = if max == 0.0 { 0.0 } else { d / max };
    let v = max;
    let mut h = if d == 0.0 {
        0.0
    } else if max == rf {
        60.0 * (((gf - bf) / d) % 6.0)
    } else if max == gf {
        60.0 * (((bf - rf) / d) + 2.0)
    } else {
        60.0 * (((rf - gf) / d) + 4.0)
    };
    if h < 0.0 {
        h += 360.0;
    }
    (
        h.round() as u16 % 360,
        (s * 100.0).round() as u8,
        (v * 100.0).round() as u8,
    )
}

fn rgb_to_cmyk(r: u8, g: u8, b: u8) -> (u8, u8, u8, u8) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let k = 1.0 - rf.max(gf).max(bf);
    if (1.0 - k).abs() < 1e-6 {
        return (0, 0, 0, 100);
    }
    let c = (1.0 - rf - k) / (1.0 - k);
    let m = (1.0 - gf - k) / (1.0 - k);
    let y = (1.0 - bf - k) / (1.0 - k);
    (
        (c * 100.0).round() as u8,
        (m * 100.0).round() as u8,
        (y * 100.0).round() as u8,
        (k * 100.0).round() as u8,
    )
}

pub fn format_color(r: u8, g: u8, b: u8, fmt: &str) -> String {
    match fmt {
        "hex_lower" => format!("#{r:02x}{g:02x}{b:02x}"),
        "hex_raw" => format!("{r:02X}{g:02X}{b:02X}"),
        "rgb" => format!("rgb({r}, {g}, {b})"),
        "rgba" => format!("rgba({r}, {g}, {b}, 1)"),
        "rgb_csv" => format!("{r}, {g}, {b}"),
        "hsl" => {
            let (h, s, l) = rgb_to_hsl(r, g, b);
            format!("hsl({h}, {s}%, {l}%)")
        }
        "hsv" => {
            let (h, s, v) = rgb_to_hsv(r, g, b);
            format!("hsv({h}, {s}%, {v}%)")
        }
        "cmyk" => {
            let (c, m, y, k) = rgb_to_cmyk(r, g, b);
            format!("cmyk({c}%, {m}%, {y}%, {k}%)")
        }
        "decimal" => format!("{}", ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)),
        _ => format!("#{r:02X}{g:02X}{b:02X}"),
    }
}

#[tauri::command]
pub async fn pick_color_from_frozen(
    app: AppHandle,
    rx: f64,
    ry: f64,
) -> Result<ColorPickedPayload, String> {
    hide_and_suspend_screenshot_overlay(&app);

    let frozen = FROZEN_CAPTURE
        .lock()
        .ok()
        .and_then(|mut g| g.take())
        .ok_or_else(|| "No frozen screenshot available.".to_string())?;

    let bgra = frozen.bmp.get(BMP_HEADER_LEN..).unwrap_or(&[]);
    let w = frozen.width.max(1);
    let h = frozen.height.max(1);
    let x = ((rx.clamp(0.0, 1.0)) * (w.saturating_sub(1)) as f64).round() as u32;
    let y = ((ry.clamp(0.0, 1.0)) * (h.saturating_sub(1)) as f64).round() as u32;
    let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
    let b = bgra.get(idx).copied().unwrap_or(0);
    let g = bgra.get(idx + 1).copied().unwrap_or(0);
    let r = bgra.get(idx + 2).copied().unwrap_or(0);
    let hex = format!("#{r:02X}{g:02X}{b:02X}");

    let cfg = load_config();
    let fmt = cfg.color_copy_format;
    let formatted = format_color(r, g, b, &fmt);

    drop(frozen);
    let clip_text = formatted.clone();
    tauri::async_runtime::spawn_blocking(move || copy_text_to_clipboard_sync(&clip_text))
        .await
        .map_err(|e| format!("Clipboard task failed: {e}"))??;

    let payload = ColorPickedPayload {
        hex: hex.clone(),
        formatted: formatted.clone(),
        format: fmt,
        r,
        g,
        b,
        x,
        y,
    };

    crate::overlay::show_screen_notification(
        &app,
        &format!("Copied {formatted}"),
        Some(&format!("{hex} • RGB({r}, {g}, {b}) • ({x}, {y})")),
        "success",
    );
    let _ = app.emit("color-picked", payload.clone());

    Ok(payload)
}

/// Wipe any in-memory frozen screen capture.
pub fn clear_frozen_capture() {
    if let Ok(mut g) = FROZEN_CAPTURE.lock() {
        let _ = g.take();
    }
}

fn validate_screenshot_path(path: &str) -> Result<PathBuf, String> {
    let link_meta =
        fs::symlink_metadata(path).map_err(|e| format!("Screenshot not found: {e}"))?;
    if link_meta.file_type().is_symlink() {
        return Err("Refusing to access symbolic link.".into());
    }
    let dir = screenshots_dir();
    let canon_dir = fs::canonicalize(&dir).unwrap_or(dir);
    let canon_target =
        fs::canonicalize(path).map_err(|e| format!("Screenshot not found: {e}"))?;
    if !canon_target.starts_with(&canon_dir) || !canon_target.is_file() {
        return Err("Refusing to access file outside the screenshots folder.".into());
    }
    let ext = canon_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
        return Err("Unsupported image file type.".into());
    }
    Ok(canon_target)
}

fn hide_and_suspend_screenshot_overlay(app: &AppHandle) {
    // Invalidate any in-flight show-ready callback or safety timer for the closed capture.
    let hide_seq = SCREENSHOT_SEQ.fetch_add(1, Ordering::AcqRel) + 1;
    #[cfg(target_os = "windows")]
    freeze_backdrop::hide();
    let app_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(w) = app_main.get_webview_window("screenshot-overlay") {
            let _ = w.emit("screenshot-clear", ());
            let _ = w.hide();
            // Shrink back to 1x1 so DWM & Chromium immediately free the multi-monitor swapchain
            let _ = w.set_size(PhysicalSize::new(1, 1));
            #[cfg(target_os = "windows")]
            set_overlay_memory_level(&w, true);
            std::thread::spawn(|| {
                crate::trim_process_working_set();
            });
        }
    });
    // Destroy the hidden screenshot-overlay WebView2 after 25s idle so its Chromium renderer
    // doesn't sit in RAM while idle (Win32 freeze_backdrop still stays instant on next hotkey).
    let app_idle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(25));
        if SCREENSHOT_SEQ.load(Ordering::Acquire) == hide_seq {
            let app_close = app_idle.clone();
            let _ = app_idle.run_on_main_thread(move || {
                if SCREENSHOT_SEQ.load(Ordering::Acquire) == hide_seq {
                    if let Some(w) = app_close.get_webview_window("screenshot-overlay") {
                        let _ = w.destroy();
                    }
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(300));
                        crate::trim_process_working_set();
                    });
                }
            });
        }
    });
}

#[tauri::command]
pub fn cancel_screenshot_overlay(app: AppHandle) {
    clear_frozen_capture();
    hide_and_suspend_screenshot_overlay(&app);
}

#[tauri::command]
pub async fn save_screenshot_crop(
    app: AppHandle,
    rx: f64,
    ry: f64,
    rw: f64,
    rh: f64,
) -> Result<String, String> {
    hide_and_suspend_screenshot_overlay(&app);

    let frozen = FROZEN_CAPTURE
        .lock()
        .ok()
        .and_then(|mut g| g.take())
        .ok_or_else(|| "No frozen screenshot available.".to_string())?;

    let cfg = load_config();
    let copy_clip = cfg.screenshot_copy_to_clipboard;
    let save_storage = cfg.screenshot_save_to_storage;
    let show_preview = cfg.screenshot_show_preview;
    let app_bg = app.clone();

    let saved_path = tauri::async_runtime::spawn_blocking(move || -> Result<Option<String>, String> {
        let bgra = frozen
            .bmp
            .get(BMP_HEADER_LEN..)
            .ok_or_else(|| "Corrupt frozen screenshot buffer.".to_string())?;
        let x0 = ((rx.clamp(0.0, 1.0)) * frozen.width as f64).round() as u32;
        let y0 = ((ry.clamp(0.0, 1.0)) * frozen.height as f64).round() as u32;
        let cw = (((rw.clamp(0.0, 1.0)) * frozen.width as f64).round() as u32)
            .max(1)
            .min(frozen.width.saturating_sub(x0));
        let ch = (((rh.clamp(0.0, 1.0)) * frozen.height as f64).round() as u32)
            .max(1)
            .min(frozen.height.saturating_sub(y0));

        // Put the cropped image onto the Windows clipboard immediately (in-process CF_DIB, ~1-2ms)
        // before any PNG encoding or disk I/O runs.
        #[cfg(target_os = "windows")]
        if copy_clip {
            let _ = copy_bgra_region_to_clipboard_sync(
                bgra,
                frozen.width,
                x0,
                y0,
                cw,
                ch,
            );
        }

        if !save_storage {
            return Ok(None);
        }

        if let Err(err) = crate::config::check_screenshots_storage_limit() {
            let detail = err
                .strip_prefix(crate::config::STORAGE_LIMIT_ERR_PREFIX)
                .unwrap_or(&err);
            crate::overlay::show_screen_notification(
                &app_bg,
                "Storage limit reached",
                Some(detail),
                "error",
            );
            let _ = app_bg.emit("screenshot-storage-blocked", detail.to_string());
            return Err(err);
        }

        // Convert only the cropped region from BGRA -> RGBA for saving to PNG
        let mut cropped_rgba = Vec::with_capacity((cw as usize) * (ch as usize) * 4);
        let row_bytes = (frozen.width as usize) * 4;
        for row in y0..(y0 + ch) {
            let start = (row as usize) * row_bytes + (x0 as usize) * 4;
            let end = start + (cw as usize) * 4;
            for px in bgra[start..end].chunks_exact(4) {
                cropped_rgba.push(px[2]);
                cropped_rgba.push(px[1]);
                cropped_rgba.push(px[0]);
                cropped_rgba.push(255);
            }
        }
        let cropped = RgbaImage::from_raw(cw, ch, cropped_rgba)
            .ok_or_else(|| "Failed to build cropped image buffer.".to_string())?;

        let (ext, jpeg_quality) = match cfg.screenshot_quality.as_str() {
            "jpeg_95" => ("jpg", Some(95u8)),
            "jpeg_85" => ("jpg", Some(85u8)),
            "jpeg_70" => ("jpg", Some(70u8)),
            _ => ("png", None),
        };

        let out_path = crate::config::unique_formatted_path(
            &screenshots_dir(),
            &cfg.screenshot_name_format,
            "Screenshot_{date}_{time}",
            ext,
        );
        if let Some(q) = jpeg_quality {
            let rgb = image::DynamicImage::ImageRgba8(cropped).to_rgb8();
            let file = fs::File::create(&out_path)
                .map_err(|e| format!("Failed to create JPEG file: {e}"))?;
            let mut writer = std::io::BufWriter::new(file);
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, q);
            enc.encode_image(&rgb)
                .map_err(|e| format!("Failed to save JPEG: {e}"))?;
        } else {
            cropped
                .save_with_format(&out_path, ImageFormat::Png)
                .map_err(|e| format!("Failed to save PNG: {e}"))?;
        }

        Ok(Some(out_path.to_string_lossy().to_string()))
    })
    .await
    .map_err(|e| format!("Screenshot save task failed: {e}"))??;

    crate::sound::play_configured_clip_sound();
    if saved_path.is_some() || copy_clip {
        crate::profile::record_screenshot_captured();
    }
    if let Some(ref path_str) = saved_path {
        let file_name = Path::new(path_str)
            .file_name()
            .map(|n| n.to_string_lossy().to_string());
        let preview = if show_preview {
            Some(path_str.as_str())
        } else {
            None
        };
        crate::overlay::show_screen_notification_with_preview(
            &app,
            "Screenshot saved",
            file_name.as_deref(),
            "success",
            preview,
        );
        let _ = app.emit("screenshot-saved", path_str.clone());
    } else if copy_clip {
        crate::overlay::show_screen_notification(
            &app,
            "Screenshot copied",
            Some("Copied to clipboard"),
            "success",
        );
    }

    Ok(saved_path.unwrap_or_default())
}

fn copy_image_to_clipboard_sync(path: &str) -> Result<(), String> {
    let canon = validate_screenshot_path(path)?;
    #[cfg(target_os = "windows")]
    {
        let img = image::open(&canon)
            .map_err(|e| format!("Failed to open screenshot for clipboard: {e}"))?
            .to_rgba8();
        let (w, h) = img.dimensions();
        let mut bgra = img.into_raw();
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        copy_bgra_region_to_clipboard_sync(&bgra, w, 0, 0, w, h)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn copy_screenshot_to_clipboard(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || copy_image_to_clipboard_sync(&path))
        .await
        .map_err(|e| format!("Clipboard task failed: {e}"))?
}

#[tauri::command]
pub async fn list_screenshots() -> Vec<ScreenshotItem> {
    tauri::async_runtime::spawn_blocking(|| {
        let dir = screenshots_dir();
        let Ok(entries) = fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut items: Vec<ScreenshotItem> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if ext != "png" && ext != "jpg" && ext != "jpeg" && ext != "webp" {
                continue;
            }
            let file_name = entry.file_name().to_string_lossy().to_string();
            if file_name.starts_with('.') {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.len() == 0 {
                continue;
            }
            let modified = meta.modified().ok();
            let modified_epoch = modified
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let created_at = modified
                .map(|t| {
                    let dt: DateTime<Local> = t.into();
                    dt.format("%b %d, %I:%M %p").to_string()
                })
                .unwrap_or_else(|| "Unknown".into());
            // Instant lookup: only attach already-cached thumbnails; never decode
            // full-res PNGs here so folders with 1000+ screenshots open instantly.
            let thumbnail_path = cached_screenshot_thumbnail_only(&path, modified);
            items.push(ScreenshotItem {
                name: file_name,
                path: path.to_string_lossy().to_string(),
                size_bytes: meta.len(),
                created_at,
                modified_epoch,
                width: 0,
                height: 0,
                thumbnail_path,
            });
        }

        items.sort_by(|a, b| b.modified_epoch.cmp(&a.modified_epoch));
        items
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn prepare_screenshot_preview(path: String) -> ScreenshotPreview {
    tauri::async_runtime::spawn_blocking(move || {
        let Ok(link_meta) = fs::symlink_metadata(&path) else {
            return ScreenshotPreview {
                path,
                width: 0,
                height: 0,
                thumbnail_path: None,
            };
        };
        if link_meta.file_type().is_symlink() {
            return ScreenshotPreview {
                path,
                width: 0,
                height: 0,
                thumbnail_path: None,
            };
        }
        let root = screenshots_dir();
        let canon_root = fs::canonicalize(&root).unwrap_or(root);
        let Ok(canon_target) = fs::canonicalize(&path) else {
            return ScreenshotPreview {
                path,
                width: 0,
                height: 0,
                thumbnail_path: None,
            };
        };
        if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
            return ScreenshotPreview {
                path,
                width: 0,
                height: 0,
                thumbnail_path: None,
            };
        }
        let (width, height, thumbnail_path) = ensure_screenshot_thumbnail_and_dims(&canon_target);
        ScreenshotPreview {
            path,
            width,
            height,
            thumbnail_path,
        }
    })
    .await
    .unwrap_or_else(|_| ScreenshotPreview {
        path: String::new(),
        width: 0,
        height: 0,
        thumbnail_path: None,
    })
}

#[tauri::command]
pub async fn delete_screenshots(
    paths: Vec<String>,
    use_recycle_bin: Option<bool>,
) -> Result<crate::clips::BatchDeleteResult, String> {
    let recycle = use_recycle_bin.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || {
        let mut seen = std::collections::HashSet::<PathBuf>::new();
        let mut valid: Vec<(String, PathBuf)> = Vec::with_capacity(paths.len());
        let mut pre_failed: Vec<crate::clips::BatchDeleteFailure> = Vec::new();

        for path in paths {
            match validate_screenshot_path(&path) {
                Ok(canon) => {
                    if seen.insert(canon.clone()) {
                        valid.push((path, canon));
                    }
                }
                Err(e) => pre_failed.push(crate::clips::BatchDeleteFailure { path, error: e }),
            }
        }

        let mut res = crate::clips::delete_media_files_batch(&valid, recycle);
        res.failed.extend(pre_failed);

        let deleted_set: std::collections::HashSet<&str> =
            res.deleted.iter().map(|s| s.as_str()).collect();
        for (orig, canon) in &valid {
            if deleted_set.contains(orig.as_str()) {
                if let Some(thumb) = screenshot_thumbnail_file(canon) {
                    let _ = fs::remove_file(thumb);
                }
            }
        }
        crate::library::prune_deleted_paths(&res.deleted);

        Ok(res)
    })
    .await
    .map_err(|e| format!("Batch delete screenshots task failed: {e}"))?
}

#[tauri::command]
pub async fn delete_screenshot(path: String, use_recycle_bin: Option<bool>) -> Result<(), String> {
    let res = delete_screenshots(vec![path], use_recycle_bin).await?;
    if let Some(fail) = res.failed.into_iter().next() {
        return Err(format!("Failed to delete screenshot: {}", fail.error));
    }
    Ok(())
}

#[tauri::command]
pub async fn open_screenshots_folder(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = screenshots_dir();
        let dir_str = dir.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        #[cfg(target_os = "windows")]
        {
            let _ = &app;
            Command::new("explorer.exe")
                .arg(&dir_str)
                .spawn()
                .map_err(|e| format!("Failed to open Explorer: {e}"))?;
            Ok(())
        }
        #[cfg(not(target_os = "windows"))]
        {
            app.opener()
                .open_path(&dir_str, None::<&str>)
                .map_err(|e| format!("Failed to open folder: {e}"))
        }
    })
    .await
    .map_err(|e| format!("Open folder task failed: {e}"))?
}

const MAX_EDITED_IMAGE_BASE64_BYTES: usize = 68 * 1024 * 1024; // ~50 MB decoded cap

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let s = input
        .split_once(",")
        .map(|(_, rhs)| rhs)
        .unwrap_or(input)
        .trim();
    if s.len() > MAX_EDITED_IMAGE_BASE64_BYTES {
        return Err("Edited image exceeds maximum allowed size (50 MB).".into());
    }
    let mut out = Vec::with_capacity((s.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in s.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return Err("Invalid base64 image payload.".into()),
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn save_edited_screenshot(
    path: String,
    png_base64: String,
    replace: bool,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let canon_target = validate_screenshot_path(&path)?;
        if !replace {
            crate::config::check_screenshots_storage_limit()?;
        }

        let png_bytes = decode_base64(&png_base64)?;
        let ext = canon_target
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_else(|| "png".to_string());
        let is_jpeg = ext == "jpg" || ext == "jpeg";

        let stem = canon_target
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "screenshot".to_string());
        let ts = Local::now().format("%H-%M-%S").to_string();

        let (write_path, final_path) = if replace {
            let tmp = canon_target.with_file_name(format!(".tmp_edit_{ts}_{stem}.{ext}"));
            (tmp, canon_target.clone())
        } else {
            let out = canon_target.with_file_name(format!("{stem}_edited_{ts}.{ext}"));
            (out.clone(), out)
        };

        if is_jpeg {
            let dyn_img = image::load_from_memory(&png_bytes)
                .map_err(|e| format!("Failed to decode edited image: {e}"))?;
            let rgb = dyn_img.to_rgb8();
            let mut file = fs::File::create(&write_path)
                .map_err(|e| format!("Failed to create output file: {e}"))?;
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, 95);
            encoder
                .encode_image(&rgb)
                .map_err(|e| format!("Failed to encode JPEG: {e}"))?;
        } else {
            fs::write(&write_path, &png_bytes)
                .map_err(|e| format!("Failed to write edited image: {e}"))?;
        }

        if replace {
            if let Err(e) = fs::rename(&write_path, &final_path) {
                fs::copy(&write_path, &final_path)
                    .map_err(|copy_err| format!("Failed to replace screenshot: {e} / {copy_err}"))?;
                let _ = fs::remove_file(&write_path);
            }
            if let Some(thumb) = screenshot_thumbnail_file(&final_path) {
                let _ = fs::remove_file(thumb);
            }
        }

        Ok(final_path.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| format!("Save edited screenshot task failed: {e}"))?
}

#[tauri::command]
pub async fn copy_edited_screenshot_to_clipboard(png_base64: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "windows")]
        {
            let png_bytes = decode_base64(&png_base64)?;
            let img = image::load_from_memory(&png_bytes)
                .map_err(|e| format!("Failed to decode edited image: {e}"))?
                .to_rgba8();
            let (w, h) = img.dimensions();
            let mut bgra = img.into_raw();
            for px in bgra.chunks_exact_mut(4) {
                px.swap(0, 2);
                px[3] = 255;
            }
            copy_bgra_region_to_clipboard_sync(&bgra, w, 0, 0, w, h)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("Clipboard task failed: {e}"))?
}
