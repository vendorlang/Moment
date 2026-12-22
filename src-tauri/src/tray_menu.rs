use crate::config::load_config;
use crate::recorder::{RecorderMode, RecorderState};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

const MENU_CARD_W: f64 = 232.0;
const DEFAULT_MENU_CARD_H: f64 = 352.0;
const SHADOW_PAD: f64 = 16.0;
const EDGE_GAP: f64 = 6.0;

static MENU_SEQ: AtomicU64 = AtomicU64::new(0);
static IS_OPEN: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static PENDING_SHOW: AtomicBool = AtomicBool::new(false);
static LAST_BLUR_HIDE_MS: AtomicU64 = AtomicU64::new(0);
static LAST_OPEN_MS: AtomicU64 = AtomicU64::new(0);
static SUPPRESS_NEXT_RIGHT_UP: AtomicBool = AtomicBool::new(false);

struct TrayMenuRuntime {
    card_w: f64,
    card_h: f64,
    anchor_x: i32,
    anchor_y: i32,
    last_payload: Option<TrayMenuPayload>,
}

static RUNTIME: Mutex<TrayMenuRuntime> = Mutex::new(TrayMenuRuntime {
    card_w: MENU_CARD_W,
    card_h: DEFAULT_MENU_CARD_H,
    anchor_x: 0,
    anchor_y: 0,
    last_payload: None,
});

#[derive(Debug, Clone, Serialize)]
pub struct TrayMenuPayload {
    pub seq: u64,
    pub mode: String,
    pub clip_shortcut: String,
    pub record_shortcut: String,
    pub screenshot_shortcut: String,
    pub color_picker_shortcut: String,
    pub origin: String,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn recorder_mode_str(app: &AppHandle) -> &'static str {
    let state = app.state::<RecorderState>();
    let mode = state
        .inner
        .lock()
        .map(|g| g.mode)
        .unwrap_or(RecorderMode::Idle);
    match mode {
        RecorderMode::Idle => "idle",
        RecorderMode::Buffering => "buffering",
        RecorderMode::Recording => "recording",
    }
}

fn build_payload(app: &AppHandle, seq: u64, origin: &str) -> TrayMenuPayload {
    let cfg = load_config();
    TrayMenuPayload {
        seq,
        mode: recorder_mode_str(app).to_string(),
        clip_shortcut: cfg.clip_shortcut,
        record_shortcut: cfg.record_shortcut,
        screenshot_shortcut: cfg.screenshot_shortcut,
        color_picker_shortcut: cfg.color_picker_shortcut,
        origin: origin.to_string(),
    }
}

#[cfg(target_os = "windows")]
fn current_cursor_pos(fallback_x: i32, fallback_y: i32) -> (i32, i32) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        (pt.x, pt.y)
    } else {
        (fallback_x, fallback_y)
    }
}

#[cfg(not(target_os = "windows"))]
fn current_cursor_pos(fallback_x: i32, fallback_y: i32) -> (i32, i32) {
    (fallback_x, fallback_y)
}

#[derive(Clone, Copy)]
struct WorkRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    scale: f64,
}

#[cfg(target_os = "windows")]
fn monitor_work_rect_at(app: &AppHandle, cx: i32, cy: i32) -> WorkRect {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };

    let mut scale = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| m.scale_factor())
        .unwrap_or(1.0);

    if let Ok(monitors) = app.available_monitors() {
        for m in monitors {
            let p = m.position();
            let s = m.size();
            if cx >= p.x
                && cx < p.x + s.width as i32
                && cy >= p.y
                && cy < p.y + s.height as i32
            {
                scale = m.scale_factor();
                break;
            }
        }
    }

    let hmon = unsafe { MonitorFromPoint(POINT { x: cx, y: cy }, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut info).as_bool() } {
        let rc = info.rcWork;
        return WorkRect {
            left: rc.left,
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
            scale,
        };
    }

    WorkRect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
        scale,
    }
}

#[cfg(not(target_os = "windows"))]
fn monitor_work_rect_at(app: &AppHandle, _cx: i32, _cy: i32) -> WorkRect {
    if let Ok(Some(mon)) = app.primary_monitor() {
        let p = mon.position();
        let s = mon.size();
        return WorkRect {
            left: p.x,
            top: p.y,
            right: p.x + s.width as i32,
            bottom: p.y + s.height as i32,
            scale: mon.scale_factor(),
        };
    }
    WorkRect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
        scale: 1.0,
    }
}

fn compute_window_rect(
    app: &AppHandle,
    cx: i32,
    cy: i32,
    card_w: f64,
    card_h: f64,
) -> (i32, i32, i32, i32, &'static str) {
    let work = monitor_work_rect_at(app, cx, cy);
    let scale = work.scale.max(0.5);
    let pad_px = (SHADOW_PAD * scale).ceil() as i32;
    let gap_px = (EDGE_GAP * scale).ceil() as i32;
    let card_w_px = (card_w * scale).ceil() as i32;
    // Add 4px extra bottom headroom so fractional DPI scaling and the 1px card
    // border/bottom shadow are never clipped by a pixel.
    let card_h_px = (card_h * scale).ceil() as i32 + 4;

    let min_x = work.left + gap_px;
    let max_x = (work.right - card_w_px - gap_px).max(min_x);
    let (card_x, horiz_right) = if cx + card_w_px <= work.right - gap_px {
        (cx.clamp(min_x, max_x), false)
    } else {
        ((cx - card_w_px).clamp(min_x, max_x), true)
    };

    let min_y = work.top + gap_px;
    let max_y = (work.bottom - card_h_px - gap_px).max(min_y);
    let (card_y, open_upward) = if cy >= work.bottom {
        // Cursor is on a bottom taskbar: float cleanly right above the taskbar.
        (max_y, true)
    } else if cy <= work.top {
        // Cursor is on a top taskbar: float cleanly right below the taskbar.
        (min_y, false)
    } else if cy - card_h_px - gap_px >= work.top {
        // Inside work area (e.g. Windows 11 overflow tray flyout): open upward from cursor.
        ((cy - card_h_px - gap_px).clamp(min_y, max_y), true)
    } else {
        ((cy + gap_px).clamp(min_y, max_y), false)
    };

    let origin = match (open_upward, horiz_right) {
        (true, true) => "bottom-right",
        (true, false) => "bottom-left",
        (false, true) => "top-right",
        (false, false) => "top-left",
    };

    (
        card_x - pad_px,
        card_y - pad_px,
        card_w_px + pad_px * 2,
        card_h_px + pad_px * 2,
        origin,
    )
}

#[cfg(target_os = "windows")]
fn configure_tray_popup_window(win: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_DONOTROUND,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST,
    };

    if let Ok(raw) = win.hwnd() {
        let hwnd = HWND(raw.0);
        unsafe {
            let cur = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let desired = (cur & !(WS_EX_APPWINDOW.0 as isize))
                | (WS_EX_TOOLWINDOW.0 as isize)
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
            let corner_pref = DWMWCP_DONOTROUND.0 as i32;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner_pref as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}

#[cfg(target_os = "windows")]
fn set_tray_memory_level(win: &tauri::WebviewWindow, low: bool) {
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
fn position_and_show_popup(win: &tauri::WebviewWindow, x: i32, y: i32, w: i32, h: i32) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOOWNERZORDER,
        SWP_SHOWWINDOW, SW_SHOW,
    };

    configure_tray_popup_window(win);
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
                SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    } else {
        let _ = win.show();
    }
    let _ = win.set_focus();
}

#[cfg(not(target_os = "windows"))]
fn position_and_show_popup(win: &tauri::WebviewWindow, x: i32, y: i32, w: i32, h: i32) {
    use tauri::{PhysicalPosition, PhysicalSize};
    let _ = win.set_size(PhysicalSize::new(w as u32, h as u32));
    let _ = win.set_position(PhysicalPosition::new(x, y));
    let _ = win.show();
    let _ = win.set_focus();
}

#[cfg(target_os = "windows")]
fn hide_popup_native(win: &tauri::WebviewWindow) {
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

#[cfg(not(target_os = "windows"))]
fn hide_popup_native(win: &tauri::WebviewWindow) {
    let _ = win.hide();
}

fn build_tray_menu_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    if let Some(existing) = app.get_webview_window("tray-menu") {
        return Some(existing);
    }
    let init_w = MENU_CARD_W + SHADOW_PAD * 2.0;
    let init_h = DEFAULT_MENU_CARD_H + SHADOW_PAD * 2.0;

    let builder = WebviewWindowBuilder::new(
        app,
        "tray-menu",
        WebviewUrl::App("index.html?tray-menu=1".into()),
    )
    .title("Moment Tray Menu")
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .focused(false)
    .visible(false)
    .inner_size(init_w, init_h);

    match builder.build() {
        Ok(w) => {
            let _ = w.set_shadow(false);
            #[cfg(target_os = "windows")]
            configure_tray_popup_window(&w);
            Some(w)
        }
        Err(_) => None,
    }
}

/// Called on right mouse button down on the tray icon.
/// Detects toggle-close clicks cleanly even when Windows blurs the popup milliseconds earlier.
pub fn on_tray_right_down(app: &AppHandle) {
    let recently_blurred = now_ms().saturating_sub(LAST_BLUR_HIDE_MS.load(Ordering::SeqCst)) < 260;
    if IS_OPEN.load(Ordering::SeqCst) || recently_blurred {
        SUPPRESS_NEXT_RIGHT_UP.store(true, Ordering::SeqCst);
        hide_tray_menu_inner(app, false);
    } else {
        SUPPRESS_NEXT_RIGHT_UP.store(false, Ordering::SeqCst);
    }
}

/// Called on right mouse button up on the tray icon to display the custom context menu.
pub fn on_tray_right_up(app: &AppHandle, fallback_x: i32, fallback_y: i32) {
    if SUPPRESS_NEXT_RIGHT_UP.swap(false, Ordering::SeqCst) {
        return;
    }

    let (cx, cy) = current_cursor_pos(fallback_x, fallback_y);
    let seq = MENU_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let app_main = app.clone();

    let _ = app.run_on_main_thread(move || {
        let (card_w, card_h) = RUNTIME
            .lock()
            .map(|r| (r.card_w, r.card_h))
            .unwrap_or((MENU_CARD_W, DEFAULT_MENU_CARD_H));

        let (wx, wy, ww, wh, origin) = compute_window_rect(&app_main, cx, cy, card_w, card_h);
        let payload = build_payload(&app_main, seq, origin);

        if let Ok(mut rt) = RUNTIME.lock() {
            rt.anchor_x = cx;
            rt.anchor_y = cy;
            rt.last_payload = Some(payload.clone());
        }

        let Some(win) = build_tray_menu_window(&app_main) else {
            return;
        };

        #[cfg(target_os = "windows")]
        set_tray_memory_level(&win, false);

        if READY.load(Ordering::SeqCst) {
            PENDING_SHOW.store(false, Ordering::SeqCst);
            let _ = app_main.emit_to("tray-menu", "tray-menu-open", &payload);
            IS_OPEN.store(true, Ordering::SeqCst);
            LAST_OPEN_MS.store(now_ms(), Ordering::SeqCst);
            position_and_show_popup(&win, wx, wy, ww, wh);
        } else {
            // Very first open: wait for TrayMenuWindow to mount, apply theme, and report exact size.
            PENDING_SHOW.store(true, Ordering::SeqCst);
        }
    });
}

/// Called when the tray menu loses focus (e.g. clicking anywhere outside the menu).
pub fn on_window_blur(app: &AppHandle) {
    if !IS_OPEN.load(Ordering::SeqCst) {
        return;
    }
    if now_ms().saturating_sub(LAST_OPEN_MS.load(Ordering::SeqCst)) < 60 {
        return;
    }
    hide_tray_menu_inner(app, true);
}

pub fn hide_tray_menu_inner(app: &AppHandle, from_blur: bool) {
    let was_open = IS_OPEN.swap(false, Ordering::SeqCst);
    PENDING_SHOW.store(false, Ordering::SeqCst);
    if from_blur && was_open {
        LAST_BLUR_HIDE_MS.store(now_ms(), Ordering::SeqCst);
    }

    let hide_seq = MENU_SEQ.load(Ordering::SeqCst);
    let app_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = app_main.get_webview_window("tray-menu") {
            let _ = app_main.emit_to("tray-menu", "tray-menu-hide", hide_seq);
            hide_popup_native(&win);
        }
    });

    // Drop WebView2 memory target to LOW after 2s idle, then destroy the renderer after 25s idle.
    let app_idle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(2000));
        if !IS_OPEN.load(Ordering::SeqCst) && MENU_SEQ.load(Ordering::SeqCst) == hide_seq {
            let app_m = app_idle.clone();
            let _ = app_idle.run_on_main_thread(move || {
                if !IS_OPEN.load(Ordering::SeqCst) {
                    if let Some(win) = app_m.get_webview_window("tray-menu") {
                        #[cfg(target_os = "windows")]
                        set_tray_memory_level(&win, true);
                        std::thread::spawn(|| {
                            crate::trim_process_working_set();
                        });
                    }
                }
            });
        }
        std::thread::sleep(Duration::from_secs(23));
        if !IS_OPEN.load(Ordering::SeqCst) && MENU_SEQ.load(Ordering::SeqCst) == hide_seq {
            let app_close = app_idle.clone();
            let _ = app_idle.run_on_main_thread(move || {
                if !IS_OPEN.load(Ordering::SeqCst) && MENU_SEQ.load(Ordering::SeqCst) == hide_seq {
                    READY.store(false, Ordering::SeqCst);
                    if let Some(win) = app_close.get_webview_window("tray-menu") {
                        let _ = win.destroy();
                    }
                    std::thread::spawn(|| {
                        std::thread::sleep(Duration::from_millis(300));
                        crate::trim_process_working_set();
                    });
                }
            });
        }
    });
}

#[tauri::command]
pub fn get_tray_menu_state(app: AppHandle) -> TrayMenuPayload {
    if let Ok(rt) = RUNTIME.lock() {
        if let Some(p) = rt.last_payload.clone() {
            return p;
        }
    }
    let seq = MENU_SEQ.load(Ordering::SeqCst);
    build_payload(&app, seq, "bottom-right")
}

#[tauri::command]
pub fn show_tray_menu_ready(app: AppHandle, card_width: f64, card_height: f64) {
    let clamped_w = card_width.clamp(190.0, 320.0);
    let clamped_h = card_height.clamp(120.0, 620.0);

    let (cx, cy) = if let Ok(mut rt) = RUNTIME.lock() {
        rt.card_w = clamped_w;
        rt.card_h = clamped_h;
        (rt.anchor_x, rt.anchor_y)
    } else {
        (0, 0)
    };

    READY.store(true, Ordering::SeqCst);

    let should_show = PENDING_SHOW.swap(false, Ordering::SeqCst) || IS_OPEN.load(Ordering::SeqCst);
    if !should_show {
        return;
    }

    let app_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(win) = app_main.get_webview_window("tray-menu") else {
            return;
        };
        let (wx, wy, ww, wh, origin) =
            compute_window_rect(&app_main, cx, cy, clamped_w, clamped_h);
        if let Ok(mut rt) = RUNTIME.lock() {
            if let Some(ref mut p) = rt.last_payload {
                p.origin = origin.to_string();
            }
        }
        IS_OPEN.store(true, Ordering::SeqCst);
        LAST_OPEN_MS.store(now_ms(), Ordering::SeqCst);
        position_and_show_popup(&win, wx, wy, ww, wh);
    });
}

#[tauri::command]
pub fn hide_tray_menu(app: AppHandle) {
    hide_tray_menu_inner(&app, false);
}

#[tauri::command]
pub fn tray_menu_action(app: AppHandle, action: String) {
    hide_tray_menu_inner(&app, false);
    crate::execute_tray_action(&app, &action);
}
