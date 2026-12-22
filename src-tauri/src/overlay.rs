use crate::config::load_config;
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
#[cfg(not(target_os = "windows"))]
use tauri::{LogicalPosition, LogicalSize};

static OVERLAY_SEQ: AtomicU64 = AtomicU64::new(0);
static LATEST_TOAST: Mutex<Option<OverlayToastPayload>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize)]
pub struct OverlayToastPayload {
    pub seq: u64,
    pub title: String,
    pub detail: Option<String>,
    pub variant: String,
    pub preview_path: Option<String>,
}

const OVERLAY_W: f64 = 420.0;
const OVERLAY_H: f64 = 128.0;
const OVERLAY_MAX_H: f64 = 520.0;
const OVERLAY_PREVIEW_EXTRA_H: f64 = 192.0;
const OVERLAY_MARGIN: f64 = 20.0;

fn estimate_overlay_height(title: &str, detail: Option<&str>, has_preview: bool) -> f64 {
    let title_lines = (title.chars().count().max(1) as f64 / 30.0).ceil();
    let detail_lines = detail
        .map(|d| {
            d.split('\n')
                .map(|line| (line.chars().count().max(1) as f64 / 38.0).ceil())
                .sum::<f64>()
        })
        .unwrap_or(0.0);
    let text_h = 56.0 + title_lines * 22.0 + detail_lines * 21.0;
    let total = text_h + if has_preview { OVERLAY_PREVIEW_EXTRA_H } else { 0.0 };
    total.clamp(OVERLAY_H, OVERLAY_MAX_H)
}

#[cfg(target_os = "windows")]
fn configure_non_activating_overlay(win: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    };

    let _ = win.set_focusable(false);
    if let Ok(raw) = win.hwnd() {
        let hwnd = HWND(raw.0);
        unsafe {
            let cur = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let desired = (cur & !(WS_EX_APPWINDOW.0 as isize))
                | (WS_EX_NOACTIVATE.0 as isize)
                | (WS_EX_TOOLWINDOW.0 as isize)
                | (WS_EX_TRANSPARENT.0 as isize)
                | (WS_EX_TOPMOST.0 as isize);
            if desired != cur {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired);
            }
            let disable_anim: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &disable_anim as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}

#[cfg(target_os = "windows")]
fn show_overlay_no_activate(win: &tauri::WebviewWindow, x: i32, y: i32, w: i32, h: i32) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_SHOWWINDOW,
        SW_SHOWNOACTIVATE,
    };

    configure_non_activating_overlay(win);
    if let Ok(raw) = win.hwnd() {
        let hwnd = HWND(raw.0);
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

#[cfg(target_os = "windows")]
fn hide_overlay_no_activate(win: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
        SWP_NOZORDER,
    };

    if let Ok(raw) = win.hwnd() {
        let hwnd = HWND(raw.0);
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE
                    | SWP_NOSIZE
                    | SWP_NOACTIVATE
                    | SWP_NOZORDER
                    | SWP_NOOWNERZORDER
                    | SWP_HIDEWINDOW,
            );
        }
    } else {
        let _ = win.hide();
    }
}

fn build_overlay_window(app_main: &AppHandle) -> Option<tauri::WebviewWindow> {
    if let Some(existing) = app_main.get_webview_window("overlay") {
        return Some(existing);
    }
    let mut builder = WebviewWindowBuilder::new(
        app_main,
        "overlay",
        WebviewUrl::App("index.html?overlay=1".into()),
    )
    .title("Moment Notification")
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .focused(false)
    .focusable(false)
    .visible(false)
    .inner_size(OVERLAY_W, OVERLAY_H);

    if let Ok(Some(mon)) = app_main.primary_monitor() {
        let scale = mon.scale_factor();
        let pos = mon.position();
        let size = mon.size();
        let logical_right = (pos.x as f64 + size.width as f64) / scale;
        let logical_top = (pos.y as f64) / scale;
        builder = builder.position(
            logical_right - OVERLAY_W - OVERLAY_MARGIN,
            logical_top + OVERLAY_MARGIN,
        );
    }

    match builder.build() {
        Ok(w) => {
            let _ = w.set_shadow(false);
            let _ = w.set_ignore_cursor_events(true);
            #[cfg(target_os = "windows")]
            configure_non_activating_overlay(&w);
            Some(w)
        }
        Err(_) => None,
    }
}

#[cfg(target_os = "windows")]
fn set_notification_memory_level(win: &tauri::WebviewWindow, low: bool) {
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

/// Pre-create the hidden overlay webview so notifications appear with zero startup or cold-resume delay.
pub fn prewarm_overlay(app: &AppHandle) {
    let app_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        let _ = build_overlay_window(&app_main);
    });
    let app_idle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(2000));
        if OVERLAY_SEQ.load(Ordering::SeqCst) == 0 {
            let app_m = app_idle.clone();
            let _ = app_idle.run_on_main_thread(move || {
                if let Some(w) = app_m.get_webview_window("overlay") {
                    if !w.is_visible().unwrap_or(false) {
                        #[cfg(target_os = "windows")]
                        set_notification_memory_level(&w, true);
                    }
                }
            });
        }
    });
}

fn is_notification_allowed(
    filters: &crate::config::NotificationFilters,
    title: &str,
    variant: &str,
) -> bool {
    let lower = title.to_ascii_lowercase();
    if variant == "error" || lower.contains("failed") || lower.contains("disabled") {
        return filters.errors;
    }
    if lower.contains("screenshot") {
        return filters.screenshot;
    }
    if lower.starts_with("copied ") {
        return filters.color_picker;
    }
    if lower.contains("moment started") {
        return filters.startup;
    }
    if lower.contains("recording") {
        return filters.recording;
    }
    if lower.contains("replay") || lower.contains("saving replay") {
        return filters.clip_saved;
    }
    if lower.contains("clipping") {
        return filters.clipping_status;
    }
    true
}

pub fn show_screen_notification(app: &AppHandle, title: &str, detail: Option<&str>, variant: &str) {
    show_screen_notification_with_preview(app, title, detail, variant, None);
}

pub fn show_screen_notification_with_preview(
    app: &AppHandle,
    title: &str,
    detail: Option<&str>,
    variant: &str,
    preview_path: Option<&str>,
) {
    let cfg = load_config();
    if !cfg.notifications_enabled {
        return;
    }
    if !is_notification_allowed(&cfg.notification_filters, title, variant) {
        return;
    }
    let dur_ms = (cfg.notification_duration_ms as u64).clamp(1000, 15000);

    let seq = OVERLAY_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let payload = OverlayToastPayload {
        seq,
        title: title.to_string(),
        detail: detail.map(String::from),
        variant: variant.to_string(),
        preview_path: preview_path.map(String::from),
    };
    let has_preview = payload.preview_path.is_some();

    if let Ok(mut guard) = LATEST_TOAST.lock() {
        *guard = Some(payload.clone());
    }

    let app_main = app.clone();
    let payload_main = payload.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(win) = build_overlay_window(&app_main) else {
            return;
        };

        let overlay_h = estimate_overlay_height(
            &payload_main.title,
            payload_main.detail.as_deref(),
            has_preview,
        );
        let _ = win.set_shadow(false);
        let _ = win.set_ignore_cursor_events(true);
        #[cfg(target_os = "windows")]
        set_notification_memory_level(&win, false);
        #[cfg(not(target_os = "windows"))]
        crate::resume_webview(&win);

        #[cfg(target_os = "windows")]
        {
            let (phys_x, phys_y, phys_w, phys_h) = if let Ok(Some(mon)) = app_main.primary_monitor() {
                let scale = mon.scale_factor();
                let pos = mon.position();
                let size = mon.size();
                let pw = (OVERLAY_W * scale).round() as i32;
                let ph = (overlay_h * scale).round() as i32;
                let margin = (OVERLAY_MARGIN * scale).round() as i32;
                (pos.x + size.width as i32 - pw - margin, pos.y + margin, pw, ph)
            } else {
                (20, 20, OVERLAY_W as i32, overlay_h as i32)
            };
            // Position, size, and show atomically WITHOUT activating or stealing focus from games!
            show_overlay_no_activate(&win, phys_x, phys_y, phys_w, phys_h);
        }
        #[cfg(not(target_os = "windows"))]
        {
            if let Ok(Some(mon)) = app_main.primary_monitor() {
                let scale = mon.scale_factor();
                let pos = mon.position();
                let size = mon.size();
                let logical_right = (pos.x as f64 + size.width as f64) / scale;
                let logical_top = (pos.y as f64) / scale;
                let _ = win.set_position(LogicalPosition::new(
                    logical_right - OVERLAY_W - OVERLAY_MARGIN,
                    logical_top + OVERLAY_MARGIN,
                ));
            }
            let _ = win.set_size(LogicalSize::new(OVERLAY_W, overlay_h));
            let _ = win.show();
        }
        let _ = win.emit("overlay-toast", payload_main);
    });

    let app_handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(dur_ms));
        if OVERLAY_SEQ.load(Ordering::SeqCst) != seq {
            return;
        }
        let app_hide_emit = app_handle.clone();
        let _ = app_handle.run_on_main_thread(move || {
            if let Some(w) = app_hide_emit.get_webview_window("overlay") {
                let _ = w.emit("overlay-toast-hide", seq);
            }
        });
        std::thread::sleep(Duration::from_millis(320));
        if OVERLAY_SEQ.load(Ordering::SeqCst) == seq {
            if let Ok(mut guard) = LATEST_TOAST.lock() {
                if guard.as_ref().is_some_and(|t| t.seq == seq) {
                    *guard = None;
                }
            }
            let app_hide = app_handle.clone();
            let _ = app_handle.run_on_main_thread(move || {
                if let Some(w) = app_hide.get_webview_window("overlay") {
                    #[cfg(target_os = "windows")]
                    {
                        hide_overlay_no_activate(&w);
                        set_notification_memory_level(&w, true);
                        std::thread::spawn(|| {
                            crate::trim_process_working_set();
                        });
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        let _ = w.hide();
                        crate::suspend_webview(&w);
                    }
                }
            });
            // Destroy the hidden overlay WebView2 after 25s idle to free its entire Chromium renderer process.
            std::thread::sleep(Duration::from_secs(25));
            if OVERLAY_SEQ.load(Ordering::SeqCst) == seq {
                let app_close = app_handle.clone();
                let _ = app_handle.run_on_main_thread(move || {
                    if OVERLAY_SEQ.load(Ordering::SeqCst) == seq {
                        if let Some(w) = app_close.get_webview_window("overlay") {
                            let _ = w.destroy();
                        }
                        std::thread::spawn(|| {
                            std::thread::sleep(Duration::from_millis(300));
                            crate::trim_process_working_set();
                        });
                    }
                });
            }
        }
    });
}

#[tauri::command]
pub fn resize_overlay_window(app: AppHandle, height: f64, seq: Option<u64>) {
    if let Some(s) = seq {
        if OVERLAY_SEQ.load(Ordering::SeqCst) != s {
            return;
        }
    }
    let clamped_h = height.clamp(72.0, OVERLAY_MAX_H);
    let app_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(win) = app_main.get_webview_window("overlay") else {
            return;
        };
        #[cfg(target_os = "windows")]
        {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOZORDER,
            };
            let scale = app_main
                .primary_monitor()
                .ok()
                .flatten()
                .map(|m| m.scale_factor())
                .unwrap_or(1.0);
            let pw = (OVERLAY_W * scale).round() as i32;
            let ph = (clamped_h * scale).round() as i32;
            if let Ok(raw) = win.hwnd() {
                unsafe {
                    let _ = SetWindowPos(
                        HWND(raw.0),
                        None,
                        0,
                        0,
                        pw,
                        ph,
                        SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
                    );
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = win.set_size(LogicalSize::new(OVERLAY_W, clamped_h));
        }
    });
}

#[tauri::command]
pub fn get_latest_overlay_toast() -> Option<OverlayToastPayload> {
    LATEST_TOAST.lock().ok().and_then(|g| g.clone())
}

#[tauri::command]
pub fn notify_screen(app: AppHandle, title: String, detail: Option<String>, variant: String) {
    show_screen_notification(&app, &title, detail.as_deref(), &variant);
}
