mod clips;
mod color_convert;
mod config;
mod desktop_audio;
mod env_check;
mod library;
mod mf_recorder;
mod overlay;
mod profile;
mod recorder;
mod screenshots;
mod sound;
mod telemetry;
mod tray_menu;
mod wgc_capture;

use config::{
    CaptureSettings, NotificationFilters, load_capture_settings, load_config,
    save_capture_settings_to_disk, save_config,
};
use recorder::{
    RecorderMode, RecorderState, save_replay_clip_inner, start_recording_inner,
    start_replay_buffer_inner, stop_recording_inner,
};
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, RunEvent, WebviewUrl,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_opener::OpenerExt;

/// GitHub repository (`"owner/repo"`) used by the built-in silent updater.
const GITHUB_REPO: &str = "vendorlang/Moment";

#[derive(Debug, Clone, Serialize)]
struct ShortcutEventPayload {
    action: String,
    detail: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct KeybindsConfig {
    clip_shortcut: String,
    record_shortcut: String,
    screenshot_shortcut: String,
    color_picker_shortcut: String,
    bookmark_shortcut: String,
}

fn toggle_record_background(app: &AppHandle) {
    let state = app.state::<RecorderState>();
    let (mode, encoder, fps) = {
        let inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        (inner.mode, inner.encoder.clone(), inner.fps)
    };
    match mode {
        RecorderMode::Idle | RecorderMode::Buffering => {
            let saved = load_capture_settings();
            let rec_encoder = saved.encoder.unwrap_or(encoder);
            let rec_fps = if saved.fps > 0 { saved.fps } else { fps };
            match start_recording_inner(
                &state,
                rec_encoder,
                rec_fps,
                saved.resolution,
                saved.audio_tracks,
            ) {
                Ok(st) => {
                    let detail = if st.buffer_paused_for_recording {
                        "Clipping disabled while recording"
                    } else {
                        "Capturing primary monitor"
                    };
                    overlay::show_screen_notification(
                        app,
                        "Recording started",
                        Some(detail),
                        "default",
                    );
                    let _ = app.emit(
                        "shortcut-action",
                        ShortcutEventPayload {
                            action: "recording_started".into(),
                            detail: Some(detail.to_string()),
                            error: None,
                        },
                    );
                }
                Err(err) => {
                    let (title, detail) =
                        if let Some(d) = err.strip_prefix(config::STORAGE_LIMIT_ERR_PREFIX) {
                            ("Storage limit reached", d)
                        } else {
                            ("Recording failed", err.as_str())
                        };
                    overlay::show_screen_notification(app, title, Some(detail), "error");
                    let _ = app.emit(
                        "shortcut-action",
                        ShortcutEventPayload {
                            action: "recording_error".into(),
                            detail: None,
                            error: Some(detail.to_string()),
                        },
                    );
                }
            }
        }
        RecorderMode::Recording => {
            let pending_resume = recorder::stop_recording_detach_resume(&state)
                .ok()
                .and_then(|(_, r)| r);
            let will_resume = pending_resume.is_some();
            let detail = if will_resume {
                "Saved to your clips library • Clipping restarting"
            } else {
                "Saved to your clips library"
            };
            // Notify immediately without waiting for replay buffer restart.
            overlay::show_screen_notification(app, "Recording stopped", Some(detail), "success");
            let _ = app.emit(
                "shortcut-action",
                ShortcutEventPayload {
                    action: "recording_stopped".into(),
                    detail: Some(detail.to_string()),
                    error: None,
                },
            );
            if let Some((enc, rec_fps, res, buf_secs, tracks)) = pending_resume {
                let app_resume = app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let st = app_resume.state::<RecorderState>();
                    let _ = start_replay_buffer_inner(&st, enc, rec_fps, res, buf_secs, tracks);
                });
            }
        }
    }
}

fn format_shortcut_error(key: &str, err: impl std::fmt::Display) -> String {
    let raw = err.to_string();
    let lower = raw.to_ascii_lowercase();
    if lower.contains("already registered") || lower.contains("hotkey registered") {
        format!(
            "'{key}' is already reserved by Windows or another app. Try a different key or combo (e.g. Alt+{key})."
        )
    } else {
        format!("Failed to register '{key}': {raw}")
    }
}

fn register_shortcuts_inner(
    app: &AppHandle,
    clip_str: &str,
    record_str: &str,
    screenshot_str: &str,
    color_picker_str: &str,
    bookmark_str: &str,
    strict_mask: [bool; 5],
) -> Result<(), String> {
    let clip_sc =
        Shortcut::from_str(clip_str).map_err(|_| format!("Invalid clip keybind: '{clip_str}'"))?;
    let record_sc = Shortcut::from_str(record_str)
        .map_err(|_| format!("Invalid record keybind: '{record_str}'"))?;
    let screenshot_sc = Shortcut::from_str(screenshot_str)
        .map_err(|_| format!("Invalid screenshot keybind: '{screenshot_str}'"))?;
    let color_picker_sc = Shortcut::from_str(color_picker_str)
        .map_err(|_| format!("Invalid color picker keybind: '{color_picker_str}'"))?;
    let bookmark_sc = Shortcut::from_str(bookmark_str)
        .map_err(|_| format!("Invalid bookmark keybind: '{bookmark_str}'"))?;

    let all_sc = [
        clip_sc,
        record_sc,
        screenshot_sc,
        color_picker_sc,
        bookmark_sc,
    ];
    for i in 0..all_sc.len() {
        for j in (i + 1)..all_sc.len() {
            if all_sc[i] == all_sc[j] {
                return Err(
                    "Clip, Record, Screenshot, Color Picker, and Bookmark keybinds must all be different."
                        .into(),
                );
            }
        }
    }

    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    for sc in all_sc {
        if gs.is_registered(sc) {
            let _ = gs.unregister(sc);
        }
    }

    let handle_clip = app.clone();
    let clip_res = gs.on_shortcut(clip_sc, move |_app, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            let app_bg = handle_clip.clone();
            let mode = {
                let state = app_bg.state::<RecorderState>();
                state
                    .inner
                    .lock()
                    .map(|g| g.mode)
                    .unwrap_or(RecorderMode::Idle)
            };
            if mode == RecorderMode::Recording {
                overlay::show_screen_notification(
                    &app_bg,
                    "Clipping disabled",
                    Some("Clipping is paused while recording is active"),
                    "error",
                );
                return;
            }
            let is_buffering = mode == RecorderMode::Buffering;
            tauri::async_runtime::spawn_blocking(move || {
                let state = app_bg.state::<RecorderState>();
                match save_replay_clip_inner(&state, Some(&app_bg)) {
                    Ok(path) => {
                        let file_name = std::path::Path::new(&path)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string());
                        overlay::show_screen_notification(
                            &app_bg,
                            "Replay clip saved",
                            file_name.as_deref(),
                            "success",
                        );
                        let _ = app_bg.emit(
                            "shortcut-action",
                            ShortcutEventPayload {
                                action: "replay_saved".into(),
                                detail: Some(path),
                                error: None,
                            },
                        );
                    }
                    Err(err) => {
                        let (title, detail) =
                            if let Some(d) = err.strip_prefix(config::STORAGE_LIMIT_ERR_PREFIX) {
                                ("Storage limit reached", d)
                            } else {
                                ("Failed to save replay", err.as_str())
                            };
                        if is_buffering {
                            overlay::show_screen_notification(
                                &app_bg,
                                title,
                                Some(detail),
                                "error",
                            );
                        }
                        let _ = app_bg.emit(
                            "shortcut-action",
                            ShortcutEventPayload {
                                action: "replay_error".into(),
                                detail: None,
                                error: Some(detail.to_string()),
                            },
                        );
                    }
                }
            });
        }
    });
    if let Err(e) = clip_res {
        if strict_mask[0] {
            return Err(format_shortcut_error(clip_str, e));
        }
    }

    let handle_rec = app.clone();
    let rec_res = gs.on_shortcut(record_sc, move |_app, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            let app_bg = handle_rec.clone();
            tauri::async_runtime::spawn_blocking(move || {
                toggle_record_background(&app_bg);
            });
        }
    });
    if let Err(e) = rec_res {
        if strict_mask[1] {
            return Err(format_shortcut_error(record_str, e));
        }
    }

    let handle_shot = app.clone();
    let shot_res = gs.on_shortcut(screenshot_sc, move |_app, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            let app_bg = handle_shot.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let _ = screenshots::begin_screenshot_overlay(&app_bg);
            });
        }
    });
    if let Err(e) = shot_res {
        if strict_mask[2] {
            return Err(format_shortcut_error(screenshot_str, e));
        }
    }

    let handle_picker = app.clone();
    let picker_res = gs.on_shortcut(color_picker_sc, move |_app, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            let app_bg = handle_picker.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let _ = screenshots::begin_color_picker_overlay(&app_bg);
            });
        }
    });
    if let Err(e) = picker_res {
        if strict_mask[3] {
            return Err(format_shortcut_error(color_picker_str, e));
        }
    }

    let handle_bookmark = app.clone();
    let bm_res = gs.on_shortcut(bookmark_sc, move |_app, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            // Execute inline (<0.05ms, zero thread spawn delay) for exact frame-accurate markers.
            let state = handle_bookmark.state::<RecorderState>();
            match recorder::add_bookmark_inner(&state) {
                Ok(secs) => {
                    let total = secs.floor() as u64;
                    let m = total / 60;
                    let s = total % 60;
                    let label = format!("Marked at {m:02}:{s:02}");
                    overlay::show_screen_notification(
                        &handle_bookmark,
                        "Bookmark added",
                        Some(&label),
                        "success",
                    );
                    let _ = handle_bookmark.emit(
                        "shortcut-action",
                        ShortcutEventPayload {
                            action: "bookmark_added".into(),
                            detail: Some(label),
                            error: None,
                        },
                    );
                }
                Err(err) => {
                    overlay::show_screen_notification(
                        &handle_bookmark,
                        "No active session",
                        Some(&err),
                        "error",
                    );
                }
            }
        }
    });
    if let Err(e) = bm_res {
        if strict_mask[4] {
            return Err(format_shortcut_error(bookmark_str, e));
        }
    }

    Ok(())
}

fn register_shortcuts(
    app: &AppHandle,
    clip_str: &str,
    record_str: &str,
    screenshot_str: &str,
    color_picker_str: &str,
    bookmark_str: &str,
) -> Result<(), String> {
    // Best-effort on startup / reset so one OS-reserved key never breaks the other shortcuts
    register_shortcuts_inner(
        app,
        clip_str,
        record_str,
        screenshot_str,
        color_picker_str,
        bookmark_str,
        [false, false, false, false, false],
    )
}

#[tauri::command]
fn get_keybinds() -> KeybindsConfig {
    let cfg = load_config();
    KeybindsConfig {
        clip_shortcut: cfg.clip_shortcut,
        record_shortcut: cfg.record_shortcut,
        screenshot_shortcut: cfg.screenshot_shortcut,
        color_picker_shortcut: cfg.color_picker_shortcut,
        bookmark_shortcut: cfg.bookmark_shortcut,
    }
}

#[tauri::command]
fn set_keybinds(
    app: AppHandle,
    clip_shortcut: String,
    record_shortcut: String,
    screenshot_shortcut: String,
    color_picker_shortcut: String,
    bookmark_shortcut: Option<String>,
) -> Result<KeybindsConfig, String> {
    let prev = load_config();
    let clip_clean = clip_shortcut.trim().to_string();
    let rec_clean = record_shortcut.trim().to_string();
    let shot_clean = screenshot_shortcut.trim().to_string();
    let picker_clean = color_picker_shortcut.trim().to_string();
    let bm_clean = bookmark_shortcut
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| prev.bookmark_shortcut.clone());

    let strict_mask = [
        !clip_clean.eq_ignore_ascii_case(&prev.clip_shortcut),
        !rec_clean.eq_ignore_ascii_case(&prev.record_shortcut),
        !shot_clean.eq_ignore_ascii_case(&prev.screenshot_shortcut),
        !picker_clean.eq_ignore_ascii_case(&prev.color_picker_shortcut),
        !bm_clean.eq_ignore_ascii_case(&prev.bookmark_shortcut),
    ];

    if let Err(err) = register_shortcuts_inner(
        &app,
        &clip_clean,
        &rec_clean,
        &shot_clean,
        &picker_clean,
        &bm_clean,
        strict_mask,
    ) {
        // Roll back to previous working shortcuts on failure
        let _ = register_shortcuts(
            &app,
            &prev.clip_shortcut,
            &prev.record_shortcut,
            &prev.screenshot_shortcut,
            &prev.color_picker_shortcut,
            &prev.bookmark_shortcut,
        );
        return Err(err);
    }

    let mut cfg = prev;
    cfg.clip_shortcut = clip_clean.clone();
    cfg.record_shortcut = rec_clean.clone();
    cfg.screenshot_shortcut = shot_clean.clone();
    cfg.color_picker_shortcut = picker_clean.clone();
    cfg.bookmark_shortcut = bm_clean.clone();
    save_config(&cfg)?;

    Ok(KeybindsConfig {
        clip_shortcut: clip_clean,
        record_shortcut: rec_clean,
        screenshot_shortcut: shot_clean,
        color_picker_shortcut: picker_clean,
        bookmark_shortcut: bm_clean,
    })
}

#[tauri::command]
fn set_notifications_enabled(enabled: bool) -> Result<bool, String> {
    let mut cfg = load_config();
    cfg.notifications_enabled = enabled;
    save_config(&cfg)?;
    Ok(enabled)
}

#[tauri::command]
fn get_notifications_enabled() -> bool {
    load_config().notifications_enabled
}

#[tauri::command]
fn get_notification_duration() -> u32 {
    load_config().notification_duration_ms
}

#[tauri::command]
fn set_notification_duration(duration_ms: u32) -> Result<u32, String> {
    let clamped = duration_ms.clamp(1000, 15000);
    let mut cfg = load_config();
    cfg.notification_duration_ms = clamped;
    save_config(&cfg)?;
    Ok(clamped)
}

#[tauri::command]
fn get_notification_filters() -> NotificationFilters {
    load_config().notification_filters
}

#[tauri::command]
fn set_notification_filters(filters: NotificationFilters) -> Result<NotificationFilters, String> {
    let mut cfg = load_config();
    cfg.notification_filters = filters.clone();
    save_config(&cfg)?;
    Ok(filters)
}

#[derive(Debug, Clone, Serialize)]
struct StartupSettings {
    start_with_windows: bool,
    start_minimized: bool,
    minimize_to_tray_on_exit: bool,
}

fn apply_windows_autostart(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        const APPROVED_KEY: &str =
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

        if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Failed to locate app executable: {e}"))?;
            let exe_raw = exe.to_string_lossy();
            let exe_clean = exe_raw.strip_prefix(r"\\?\").unwrap_or(&exe_raw);
            let val = format!("\"{}\" --autostart", exe_clean);
            let out = Command::new("reg")
                .args([
                    "add", RUN_KEY, "/v", "Moment", "/t", "REG_SZ", "/d", &val, "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed to update startup registry: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if err.is_empty() {
                    "Failed to write Windows startup registry key.".into()
                } else {
                    err
                });
            }
            // Clear any prior disabled state in Windows 10/11 StartupApproved so Windows actually launches it.
            let _ = Command::new("reg")
                .args(["delete", APPROVED_KEY, "/v", "Moment", "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        } else {
            let _ = Command::new("reg")
                .args(["delete", RUN_KEY, "/v", "Moment", "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            let _ = Command::new("reg")
                .args(["delete", APPROVED_KEY, "/v", "Moment", "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
    }
    Ok(())
}

#[tauri::command]
fn get_startup_settings() -> StartupSettings {
    let cfg = load_config();
    StartupSettings {
        start_with_windows: cfg.start_with_windows,
        start_minimized: cfg.start_minimized,
        minimize_to_tray_on_exit: cfg.minimize_to_tray_on_exit,
    }
}

#[tauri::command]
fn set_startup_settings(
    start_with_windows: bool,
    start_minimized: bool,
    minimize_to_tray_on_exit: bool,
) -> Result<StartupSettings, String> {
    let mut cfg = load_config();
    apply_windows_autostart(start_with_windows)?;
    cfg.start_with_windows = start_with_windows;
    cfg.start_minimized = start_minimized;
    cfg.minimize_to_tray_on_exit = minimize_to_tray_on_exit;
    save_config(&cfg)?;
    Ok(StartupSettings {
        start_with_windows,
        start_minimized,
        minimize_to_tray_on_exit,
    })
}

/// Dynamically grant Tauri's asset protocol read access ONLY to Moment's active
/// app-data, clips, and screenshots directories (replaces wildcard `**` access).
pub fn sync_asset_protocol_scope(app: &AppHandle) {
    let scope = app.asset_protocol_scope();
    let app_dir = config::app_data_dir();
    let _ = std::fs::create_dir_all(&app_dir);
    let _ = scope.allow_directory(&app_dir, true);

    let cfg = load_config();
    let clips_dir = cfg
        .clips_dir
        .as_ref()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(config::default_clips_dir);
    let _ = std::fs::create_dir_all(&clips_dir);
    let _ = scope.allow_directory(&clips_dir, true);

    let shots_dir = screenshots::screenshots_dir();
    let _ = scope.allow_directory(&shots_dir, true);
}

fn graceful_shutdown(app: &AppHandle) {
    APP_QUITTING.store(true, std::sync::atomic::Ordering::Release);
    screenshots::clear_frozen_capture();
    let state = app.state::<RecorderState>();
    let _ = stop_recording_inner(&state);
    app.exit(0);
}

#[tauri::command]
fn exit_app(app: AppHandle) {
    graceful_shutdown(&app);
}

#[derive(Debug, Clone, Serialize)]
struct ClipSoundSettings {
    clip_sound: String,
    clip_sound_enabled: bool,
    custom_sound_path: Option<String>,
}

#[tauri::command]
fn get_clip_sound_settings() -> ClipSoundSettings {
    let cfg = load_config();
    let enabled = cfg.clip_sound_enabled && cfg.clip_sound != "off";
    let sound = sound::normalize_clip_sound(&cfg.clip_sound);
    ClipSoundSettings {
        clip_sound: sound,
        clip_sound_enabled: enabled,
        custom_sound_path: cfg.custom_sound_path,
    }
}

#[tauri::command]
fn set_clip_sound(clip_sound: String) -> Result<ClipSoundSettings, String> {
    let mut cfg = load_config();
    cfg.clip_sound = sound::normalize_clip_sound(&clip_sound);
    save_config(&cfg)?;
    Ok(ClipSoundSettings {
        clip_sound: cfg.clip_sound,
        clip_sound_enabled: cfg.clip_sound_enabled,
        custom_sound_path: cfg.custom_sound_path,
    })
}

#[tauri::command]
fn set_clip_sound_enabled(enabled: bool) -> Result<bool, String> {
    let mut cfg = load_config();
    cfg.clip_sound_enabled = enabled;
    if enabled && cfg.clip_sound == "off" {
        cfg.clip_sound = "chime".to_string();
    }
    save_config(&cfg)?;
    Ok(cfg.clip_sound_enabled)
}

#[tauri::command]
fn preview_clip_sound(clip_sound: String) {
    let cfg = load_config();
    sound::play_sound_by_id(&clip_sound, cfg.custom_sound_path.as_deref());
}

#[tauri::command]
async fn pick_custom_sound_file() -> Result<Option<ClipSoundSettings>, String> {
    #[cfg(not(target_os = "windows"))]
    {
        return Err("File picker is currently only implemented on Windows.".into());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let ps = r#"
Add-Type -AssemblyName System.Windows.Forms
$dlg = New-Object System.Windows.Forms.OpenFileDialog
$dlg.Title = 'Select Custom Clip Sound'
$dlg.Filter = 'Audio Files (*.wav;*.mp3;*.ogg;*.m4a;*.flac)|*.wav;*.mp3;*.ogg;*.m4a;*.flac|All Files (*.*)|*.*'
if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
    Write-Output $dlg.FileName
}
"#;
        let out = Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to open file picker: {e}"))?;

        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        let selected = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if selected.is_empty() {
            return Ok(None);
        }
        let sel_path = std::path::Path::new(&selected);
        let ext = sel_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !sel_path.is_file() || !matches!(ext.as_str(), "wav" | "mp3" | "ogg" | "m4a" | "flac") {
            return Err("Please select a valid audio file (.wav, .mp3, .ogg, .m4a, .flac).".into());
        }

        sound::prepare_custom_sound_wav(sel_path)?;
        let mut cfg = load_config();
        cfg.clip_sound = "custom".to_string();
        cfg.custom_sound_path = Some(selected);
        save_config(&cfg)?;
        sound::play_sound_by_id("custom", cfg.custom_sound_path.as_deref());

        Ok(Some(ClipSoundSettings {
            clip_sound: cfg.clip_sound,
            clip_sound_enabled: cfg.clip_sound_enabled,
            custom_sound_path: cfg.custom_sound_path,
        }))
    }
}

#[derive(Debug, Clone, Serialize)]
struct HardwareMonitorInfo {
    index: usize,
    name: String,
    width: u32,
    height: u32,
    refresh_rate: u32,
}

#[derive(Debug, Clone, Serialize)]
struct HardwareGpuInfo {
    index: u32,
    name: String,
    vram_mb: u64,
}

#[derive(Debug, Clone, Serialize)]
struct HardwareDevicesInfo {
    outputs: Vec<String>,
    inputs: Vec<String>,
    gpus: Vec<HardwareGpuInfo>,
    monitors: Vec<HardwareMonitorInfo>,
    cpu_threads: u32,
    ram_gb: u32,
}

#[cfg(target_os = "windows")]
fn detect_system_ram_gb() -> u32 {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut status = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok != 0 && status.ull_total_phys > 0 {
        ((status.ull_total_phys as f64) / (1024.0 * 1024.0 * 1024.0)).round() as u32
    } else {
        16
    }
}

#[cfg(not(target_os = "windows"))]
fn detect_system_ram_gb() -> u32 {
    16
}

#[tauri::command]
async fn list_hardware_devices() -> HardwareDevicesInfo {
    tauri::async_runtime::spawn_blocking(|| {
        let (outputs, inputs) = desktop_audio::list_cpal_audio_devices();
        let gpus = wgc_capture::list_capture_gpus()
            .into_iter()
            .map(|(index, name, vram_mb)| HardwareGpuInfo {
                index,
                name,
                vram_mb,
            })
            .collect();
        let monitors = wgc_capture::list_capture_monitors()
            .into_iter()
            .map(|(index, name, width, height, refresh_rate)| HardwareMonitorInfo {
                index,
                name,
                width,
                height,
                refresh_rate,
            })
            .collect();
        let cpu_threads = std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(8);
        let ram_gb = detect_system_ram_gb();
        HardwareDevicesInfo {
            outputs,
            inputs,
            gpus,
            monitors,
            cpu_threads,
            ram_gb,
        }
    })
    .await
    .unwrap_or_else(|_| HardwareDevicesInfo {
        outputs: Vec::new(),
        inputs: Vec::new(),
        gpus: Vec::new(),
        monitors: Vec::new(),
        cpu_threads: 8,
        ram_gb: 16,
    })
}

#[tauri::command]
fn get_capture_settings() -> CaptureSettings {
    load_capture_settings()
}

#[derive(Debug, Clone, Serialize)]
struct SaveCaptureSettingsResult {
    status: recorder::RecorderStatus,
    restarted: bool,
    deferred_for_recording: bool,
}

#[tauri::command]
async fn save_capture_settings(
    app: AppHandle,
    settings: CaptureSettings,
) -> Result<SaveCaptureSettingsResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<RecorderState>();
        let (status, restarted, deferred_for_recording) =
            recorder::apply_capture_settings_inner(&state, &settings)?;
        let _ = app.emit("recorder-status-changed", status.clone());
        Ok(SaveCaptureSettingsResult {
            status,
            restarted,
            deferred_for_recording,
        })
    })
    .await
    .map_err(|e| format!("Save capture settings task failed: {e}"))?
}

#[derive(Debug, Clone, Serialize)]
struct FactoryResetResult {
    clip_shortcut: String,
    record_shortcut: String,
    screenshot_shortcut: String,
    color_picker_shortcut: String,
    bookmark_shortcut: String,
    color_copy_format: String,
    notifications_enabled: bool,
    notification_duration_ms: u32,
    notification_filters: NotificationFilters,
    start_with_windows: bool,
    start_minimized: bool,
    minimize_to_tray_on_exit: bool,
    clip_sound: String,
    clip_sound_enabled: bool,
    custom_sound_path: Option<String>,
    screenshot_copy_to_clipboard: bool,
    screenshot_save_to_storage: bool,
    screenshot_show_preview: bool,
    screenshot_quality: String,
    screenshot_highlight_style: String,
    clip_name_format: String,
    recording_name_format: String,
    screenshot_name_format: String,
    telemetry_enabled: bool,
    auto_check_updates: bool,
    storage_sense_clips_enabled: bool,
    storage_sense_clips_max_gb: u32,
    storage_sense_screenshots_enabled: bool,
    storage_sense_screenshots_max_mb: u32,
    organize_clips_by_game: bool,
    capture: CaptureSettings,
}

#[derive(Debug, Clone, Serialize)]
struct StorageSenseState {
    clips_enabled: bool,
    clips_max_gb: u32,
    clips_used_bytes: u64,
    screenshots_enabled: bool,
    screenshots_max_mb: u32,
    screenshots_used_bytes: u64,
}

#[tauri::command]
async fn get_storage_sense_settings() -> Result<StorageSenseState, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let cfg = load_config();
        StorageSenseState {
            clips_enabled: cfg.storage_sense_clips_enabled,
            clips_max_gb: cfg.storage_sense_clips_max_gb.clamp(1, 250),
            clips_used_bytes: config::compute_clips_storage_bytes(),
            screenshots_enabled: cfg.storage_sense_screenshots_enabled,
            screenshots_max_mb: cfg.storage_sense_screenshots_max_mb.clamp(100, 10000),
            screenshots_used_bytes: config::compute_screenshots_storage_bytes(),
        }
    })
    .await
    .map_err(|e| format!("Failed to read storage usage: {e}"))
}

#[tauri::command]
async fn set_storage_sense_settings(
    clips_enabled: bool,
    clips_max_gb: u32,
    screenshots_enabled: bool,
    screenshots_max_mb: u32,
) -> Result<StorageSenseState, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<StorageSenseState, String> {
        let mut cfg = load_config();
        cfg.storage_sense_clips_enabled = clips_enabled;
        cfg.storage_sense_clips_max_gb = clips_max_gb.clamp(1, 250);
        cfg.storage_sense_screenshots_enabled = screenshots_enabled;
        cfg.storage_sense_screenshots_max_mb = screenshots_max_mb.clamp(100, 10000);
        save_config(&cfg)?;
        Ok(StorageSenseState {
            clips_enabled: cfg.storage_sense_clips_enabled,
            clips_max_gb: cfg.storage_sense_clips_max_gb,
            clips_used_bytes: config::compute_clips_storage_bytes(),
            screenshots_enabled: cfg.storage_sense_screenshots_enabled,
            screenshots_max_mb: cfg.storage_sense_screenshots_max_mb,
            screenshots_used_bytes: config::compute_screenshots_storage_bytes(),
        })
    })
    .await
    .map_err(|e| format!("Failed to save storage sense settings: {e}"))?
}

#[tauri::command]
fn get_organize_clips_by_game() -> bool {
    load_config().organize_clips_by_game
}

#[tauri::command]
fn set_organize_clips_by_game(enabled: bool) -> Result<bool, String> {
    let mut cfg = load_config();
    cfg.organize_clips_by_game = enabled;
    save_config(&cfg)?;
    Ok(cfg.organize_clips_by_game)
}

#[derive(Debug, Clone, Serialize)]
struct NameFormatsPayload {
    clip_name_format: String,
    recording_name_format: String,
    screenshot_name_format: String,
}

#[tauri::command]
fn get_name_formats() -> NameFormatsPayload {
    let cfg = load_config();
    NameFormatsPayload {
        clip_name_format: cfg.clip_name_format,
        recording_name_format: cfg.recording_name_format,
        screenshot_name_format: cfg.screenshot_name_format,
    }
}

#[tauri::command]
fn set_name_formats(
    clip_name_format: String,
    recording_name_format: String,
    screenshot_name_format: String,
) -> Result<NameFormatsPayload, String> {
    let mut cfg = load_config();
    cfg.clip_name_format = clip_name_format;
    cfg.recording_name_format = recording_name_format;
    cfg.screenshot_name_format = screenshot_name_format;
    save_config(&cfg)?;
    Ok(NameFormatsPayload {
        clip_name_format: cfg.clip_name_format,
        recording_name_format: cfg.recording_name_format,
        screenshot_name_format: cfg.screenshot_name_format,
    })
}

#[tauri::command]
fn get_color_copy_format() -> String {
    load_config().color_copy_format
}

#[tauri::command]
fn set_color_copy_format(format: String) -> Result<String, String> {
    let mut cfg = load_config();
    cfg.color_copy_format = format;
    save_config(&cfg)?;
    Ok(cfg.color_copy_format)
}

#[derive(Debug, Clone, Serialize)]
struct ScreenshotSettingsPayload {
    copy_to_clipboard: bool,
    save_to_storage: bool,
    show_preview: bool,
    quality: String,
    highlight_style: String,
    screenshots_dir: String,
}

#[tauri::command]
fn get_screenshot_settings() -> ScreenshotSettingsPayload {
    let cfg = load_config();
    ScreenshotSettingsPayload {
        copy_to_clipboard: cfg.screenshot_copy_to_clipboard,
        save_to_storage: cfg.screenshot_save_to_storage,
        show_preview: cfg.screenshot_show_preview,
        quality: cfg.screenshot_quality,
        highlight_style: cfg.screenshot_highlight_style,
        screenshots_dir: screenshots::screenshots_dir().to_string_lossy().to_string(),
    }
}

#[tauri::command]
fn set_screenshot_settings(
    copy_to_clipboard: bool,
    save_to_storage: bool,
    show_preview: bool,
    quality: String,
    highlight_style: String,
) -> Result<ScreenshotSettingsPayload, String> {
    let mut cfg = load_config();
    cfg.screenshot_copy_to_clipboard = copy_to_clipboard;
    cfg.screenshot_save_to_storage = save_to_storage;
    cfg.screenshot_show_preview = show_preview;
    cfg.screenshot_quality = quality;
    cfg.screenshot_highlight_style = highlight_style;
    save_config(&cfg)?;
    Ok(ScreenshotSettingsPayload {
        copy_to_clipboard: cfg.screenshot_copy_to_clipboard,
        save_to_storage: cfg.screenshot_save_to_storage,
        show_preview: cfg.screenshot_show_preview,
        quality: cfg.screenshot_quality,
        highlight_style: cfg.screenshot_highlight_style,
        screenshots_dir: screenshots::screenshots_dir().to_string_lossy().to_string(),
    })
}

#[tauri::command]
async fn pick_screenshots_dir(app: AppHandle) -> Result<Option<String>, String> {
    #[cfg(not(target_os = "windows"))]
    {
        return Err("Folder picker is currently only implemented on Windows.".into());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let ps = r#"
Add-Type -AssemblyName System.Windows.Forms
$dlg = New-Object System.Windows.Forms.FolderBrowserDialog
$dlg.Description = 'Select Screenshots Storage Folder'
$dlg.UseDescriptionForTitle = $true
if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
    Write-Output $dlg.SelectedPath
}
"#;
        let out = Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to open folder picker: {e}"))?;

        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        let selected = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if selected.is_empty() {
            return Ok(None);
        }
        let old_dir = screenshots::screenshots_dir();
        let new_dir = std::path::PathBuf::from(&selected);
        let mut cfg = load_config();
        if !clips::same_dir_path(&old_dir, &new_dir) {
            if clips::has_migratable_screenshots(&old_dir, &new_dir) {
                cfg.previous_screenshots_dir = Some(old_dir.to_string_lossy().to_string());
            } else if cfg
                .previous_screenshots_dir
                .as_ref()
                .is_some_and(|prev| clips::same_dir_path(std::path::Path::new(prev), &new_dir))
            {
                cfg.previous_screenshots_dir = None;
            }
        }
        cfg.screenshots_dir = Some(selected.clone());
        save_config(&cfg)?;
        let _ = std::fs::create_dir_all(&selected);
        sync_asset_protocol_scope(&app);
        Ok(Some(selected))
    }
}

#[tauri::command]
fn reset_factory_settings(app: AppHandle) -> Result<FactoryResetResult, String> {
    let prev = load_config();
    let _ = apply_windows_autostart(false);

    let cfg = config::AppConfig {
        custom_ffmpeg_dir: prev.custom_ffmpeg_dir,
        setup_completed: prev.setup_completed,
        clips_dir: prev.clips_dir,
        screenshots_dir: prev.screenshots_dir,
        ..Default::default()
    };
    save_config(&cfg)?;

    let capture = CaptureSettings::default();
    save_capture_settings_to_disk(&capture)?;
    sync_asset_protocol_scope(&app);

    let _ = register_shortcuts(
        &app,
        &cfg.clip_shortcut,
        &cfg.record_shortcut,
        &cfg.screenshot_shortcut,
        &cfg.color_picker_shortcut,
        &cfg.bookmark_shortcut,
    );

    Ok(build_factory_reset_result(cfg, capture))
}

fn build_factory_reset_result(
    cfg: config::AppConfig,
    capture: CaptureSettings,
) -> FactoryResetResult {
    FactoryResetResult {
        clip_shortcut: cfg.clip_shortcut,
        record_shortcut: cfg.record_shortcut,
        screenshot_shortcut: cfg.screenshot_shortcut,
        color_picker_shortcut: cfg.color_picker_shortcut,
        bookmark_shortcut: cfg.bookmark_shortcut,
        color_copy_format: cfg.color_copy_format,
        notifications_enabled: cfg.notifications_enabled,
        notification_duration_ms: cfg.notification_duration_ms,
        notification_filters: cfg.notification_filters,
        start_with_windows: cfg.start_with_windows,
        start_minimized: cfg.start_minimized,
        minimize_to_tray_on_exit: cfg.minimize_to_tray_on_exit,
        clip_sound: cfg.clip_sound,
        clip_sound_enabled: cfg.clip_sound_enabled,
        custom_sound_path: cfg.custom_sound_path,
        screenshot_copy_to_clipboard: cfg.screenshot_copy_to_clipboard,
        screenshot_save_to_storage: cfg.screenshot_save_to_storage,
        screenshot_show_preview: cfg.screenshot_show_preview,
        screenshot_quality: cfg.screenshot_quality,
        screenshot_highlight_style: cfg.screenshot_highlight_style,
        clip_name_format: cfg.clip_name_format,
        recording_name_format: cfg.recording_name_format,
        screenshot_name_format: cfg.screenshot_name_format,
        telemetry_enabled: cfg.telemetry_enabled,
        auto_check_updates: cfg.auto_check_updates,
        storage_sense_clips_enabled: cfg.storage_sense_clips_enabled,
        storage_sense_clips_max_gb: cfg.storage_sense_clips_max_gb,
        storage_sense_screenshots_enabled: cfg.storage_sense_screenshots_enabled,
        storage_sense_screenshots_max_mb: cfg.storage_sense_screenshots_max_mb,
        organize_clips_by_game: cfg.organize_clips_by_game,
        capture,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SharedAppearanceSettings {
    #[serde(default)]
    theme: Option<String>,
    #[serde(default)]
    reduced_motion: Option<bool>,
    #[serde(default)]
    sidebar_collapsed: Option<bool>,
    #[serde(default)]
    ui_zoom: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SharedCaptureSettings {
    #[serde(default)]
    encoder: Option<String>,
    #[serde(default)]
    fps: Option<u32>,
    #[serde(default)]
    resolution: Option<Option<u32>>,
    #[serde(default)]
    buffer_seconds: Option<u32>,
    #[serde(default)]
    audio_tracks: Option<Vec<recorder::AudioTrackInput>>,
    #[serde(default)]
    video_quality: Option<String>,
    #[serde(default)]
    custom_bitrate_mbps: Option<u32>,
    #[serde(default)]
    audio_bitrate_kbps: Option<u32>,
    #[serde(default)]
    capture_framing: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SharedAppSettings {
    #[serde(default)]
    clip_shortcut: Option<String>,
    #[serde(default)]
    record_shortcut: Option<String>,
    #[serde(default)]
    screenshot_shortcut: Option<String>,
    #[serde(default)]
    color_picker_shortcut: Option<String>,
    #[serde(default)]
    bookmark_shortcut: Option<String>,
    #[serde(default)]
    color_copy_format: Option<String>,
    #[serde(default)]
    notifications_enabled: Option<bool>,
    #[serde(default)]
    notification_duration_ms: Option<u32>,
    #[serde(default)]
    notification_filters: Option<NotificationFilters>,
    #[serde(default)]
    minimize_to_tray_on_exit: Option<bool>,
    #[serde(default)]
    clip_sound: Option<String>,
    #[serde(default)]
    clip_sound_enabled: Option<bool>,
    #[serde(default)]
    screenshot_copy_to_clipboard: Option<bool>,
    #[serde(default)]
    screenshot_save_to_storage: Option<bool>,
    #[serde(default)]
    screenshot_show_preview: Option<bool>,
    #[serde(default)]
    screenshot_quality: Option<String>,
    #[serde(default)]
    screenshot_highlight_style: Option<String>,
    #[serde(default)]
    clip_name_format: Option<String>,
    #[serde(default)]
    recording_name_format: Option<String>,
    #[serde(default)]
    screenshot_name_format: Option<String>,
    #[serde(default)]
    storage_sense_clips_enabled: Option<bool>,
    #[serde(default)]
    storage_sense_clips_max_gb: Option<u32>,
    #[serde(default)]
    storage_sense_screenshots_enabled: Option<bool>,
    #[serde(default)]
    storage_sense_screenshots_max_mb: Option<u32>,
    #[serde(default)]
    organize_clips_by_game: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MomentSettingsBundle {
    format: String,
    version: u32,
    #[serde(default)]
    app_version: String,
    #[serde(default)]
    exported_at: String,
    #[serde(default)]
    capture: Option<SharedCaptureSettings>,
    #[serde(default)]
    app: Option<SharedAppSettings>,
    #[serde(default)]
    appearance: Option<SharedAppearanceSettings>,
}

#[derive(Debug, Clone, Serialize)]
struct ImportSettingsResult {
    settings: FactoryResetResult,
    appearance: Option<SharedAppearanceSettings>,
    status: recorder::RecorderStatus,
    restarted: bool,
    deferred_for_recording: bool,
    file_name: String,
}

#[tauri::command]
async fn export_settings_file(
    appearance: SharedAppearanceSettings,
) -> Result<Option<String>, String> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = appearance;
        return Err("Settings export dialog is currently only implemented on Windows.".into());
    }
    #[cfg(target_os = "windows")]
    {
        tauri::async_runtime::spawn_blocking(move || -> Result<Option<String>, String> {
            use std::os::windows::process::CommandExt;
            use std::process::Command;
            const CREATE_NO_WINDOW: u32 = 0x08000000;

            let ps = r#"
Add-Type -AssemblyName System.Windows.Forms
$dlg = New-Object System.Windows.Forms.SaveFileDialog
$dlg.Title = 'Export Moment Settings'
$dlg.FileName = 'settings.moment'
$dlg.DefaultExt = 'moment'
$dlg.Filter = 'Moment Settings (*.moment)|*.moment|Config Files (*.conf)|*.conf|All Files (*.*)|*.*'
if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
    Write-Output $dlg.FileName
}
"#;
            let out = Command::new("powershell")
                .args(["-NoProfile", "-STA", "-Command", ps])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed to open save dialog: {e}"))?;

            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            let selected = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if selected.is_empty() {
                return Ok(None);
            }

            let cfg = load_config();
            let cap = load_capture_settings();
            // Never leak custom local sound file paths to another user.
            let safe_sound = if cfg.clip_sound == "custom" {
                "chime".to_string()
            } else {
                cfg.clip_sound.clone()
            };

            let bundle = MomentSettingsBundle {
                format: "moment-settings".to_string(),
                version: 1,
                app_version: env!("CARGO_PKG_VERSION").to_string(),
                exported_at: chrono::Local::now().to_rfc3339(),
                capture: Some(SharedCaptureSettings {
                    encoder: cap.encoder,
                    fps: Some(cap.fps),
                    resolution: Some(cap.resolution),
                    buffer_seconds: Some(cap.buffer_seconds),
                    audio_tracks: Some(cap.audio_tracks),
                    video_quality: Some(cap.video_quality),
                    custom_bitrate_mbps: Some(cap.custom_bitrate_mbps),
                    audio_bitrate_kbps: Some(cap.audio_bitrate_kbps),
                    capture_framing: Some(cap.capture_framing),
                }),
                app: Some(SharedAppSettings {
                    clip_shortcut: Some(cfg.clip_shortcut),
                    record_shortcut: Some(cfg.record_shortcut),
                    screenshot_shortcut: Some(cfg.screenshot_shortcut),
                    color_picker_shortcut: Some(cfg.color_picker_shortcut),
                    bookmark_shortcut: Some(cfg.bookmark_shortcut),
                    color_copy_format: Some(cfg.color_copy_format),
                    notifications_enabled: Some(cfg.notifications_enabled),
                    notification_duration_ms: Some(cfg.notification_duration_ms),
                    notification_filters: Some(cfg.notification_filters),
                    minimize_to_tray_on_exit: Some(cfg.minimize_to_tray_on_exit),
                    clip_sound: Some(safe_sound),
                    clip_sound_enabled: Some(cfg.clip_sound_enabled),
                    screenshot_copy_to_clipboard: Some(cfg.screenshot_copy_to_clipboard),
                    screenshot_save_to_storage: Some(cfg.screenshot_save_to_storage),
                    screenshot_show_preview: Some(cfg.screenshot_show_preview),
                    screenshot_quality: Some(cfg.screenshot_quality),
                    screenshot_highlight_style: Some(cfg.screenshot_highlight_style),
                    clip_name_format: Some(cfg.clip_name_format),
                    recording_name_format: Some(cfg.recording_name_format),
                    screenshot_name_format: Some(cfg.screenshot_name_format),
                    storage_sense_clips_enabled: Some(cfg.storage_sense_clips_enabled),
                    storage_sense_clips_max_gb: Some(cfg.storage_sense_clips_max_gb),
                    storage_sense_screenshots_enabled: Some(cfg.storage_sense_screenshots_enabled),
                    storage_sense_screenshots_max_mb: Some(cfg.storage_sense_screenshots_max_mb),
                    organize_clips_by_game: Some(cfg.organize_clips_by_game),
                }),
                appearance: Some(appearance),
            };

            let json = serde_json::to_string_pretty(&bundle)
                .map_err(|e| format!("Failed to serialize settings bundle: {e}"))?;
            std::fs::write(&selected, json)
                .map_err(|e| format!("Failed to write settings file: {e}"))?;
            Ok(Some(selected))
        })
        .await
        .map_err(|e| format!("Export settings task failed: {e}"))?
    }
}

#[tauri::command]
async fn import_settings_file(app: AppHandle) -> Result<Option<ImportSettingsResult>, String> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        return Err("Settings import dialog is currently only implemented on Windows.".into());
    }
    #[cfg(target_os = "windows")]
    {
        tauri::async_runtime::spawn_blocking(
            move || -> Result<Option<ImportSettingsResult>, String> {
                use std::os::windows::process::CommandExt;
                use std::process::Command;
                const CREATE_NO_WINDOW: u32 = 0x08000000;
                const MAX_SETTINGS_BYTES: u64 = 256 * 1024;

                let ps = r#"
Add-Type -AssemblyName System.Windows.Forms
$dlg = New-Object System.Windows.Forms.OpenFileDialog
$dlg.Title = 'Import Moment Settings'
$dlg.Filter = 'Moment Settings (*.moment;*.conf)|*.moment;*.conf|All Files (*.*)|*.*'
if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
    Write-Output $dlg.FileName
}
"#;
                let out = Command::new("powershell")
                    .args(["-NoProfile", "-STA", "-Command", ps])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .map_err(|e| format!("Failed to open file dialog: {e}"))?;

                if !out.status.success() {
                    return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
                }
                let selected = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if selected.is_empty() {
                    return Ok(None);
                }

                let src_path = std::path::Path::new(&selected);
                let meta = std::fs::metadata(src_path)
                    .map_err(|e| format!("Failed to read settings file: {e}"))?;
                if meta.len() == 0 || meta.len() > MAX_SETTINGS_BYTES {
                    return Err("Selected settings file is empty or too large.".into());
                }
                let raw = std::fs::read_to_string(src_path)
                    .map_err(|e| format!("Failed to read settings file: {e}"))?;
                let bundle: MomentSettingsBundle = serde_json::from_str(&raw).map_err(|_| {
                    "This file is not a valid Moment settings (.moment / .conf) file.".to_string()
                })?;
                if bundle.format != "moment-settings" {
                    return Err("Unsupported settings file format.".into());
                }

                // Merge shareable app settings while preserving local paths, hardware devices,
                // startup registry state, and telemetry choice.
                let mut cfg = load_config();
                let prev_shortcuts = (
                    cfg.clip_shortcut.clone(),
                    cfg.record_shortcut.clone(),
                    cfg.screenshot_shortcut.clone(),
                    cfg.color_picker_shortcut.clone(),
                    cfg.bookmark_shortcut.clone(),
                );

                if let Some(a) = bundle.app {
                    let sanitize_shortcut = |opt: Option<String>, fallback: &str| -> String {
                        opt.map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty() && Shortcut::from_str(s).is_ok())
                            .unwrap_or_else(|| fallback.to_string())
                    };
                    cfg.clip_shortcut = sanitize_shortcut(a.clip_shortcut, &cfg.clip_shortcut);
                    cfg.record_shortcut =
                        sanitize_shortcut(a.record_shortcut, &cfg.record_shortcut);
                    cfg.screenshot_shortcut =
                        sanitize_shortcut(a.screenshot_shortcut, &cfg.screenshot_shortcut);
                    cfg.color_picker_shortcut =
                        sanitize_shortcut(a.color_picker_shortcut, &cfg.color_picker_shortcut);
                    cfg.bookmark_shortcut =
                        sanitize_shortcut(a.bookmark_shortcut, &cfg.bookmark_shortcut);

                    if let Some(fmt) = a.color_copy_format {
                        if matches!(fmt.as_str(), "hex" | "rgb" | "hsl") {
                            cfg.color_copy_format = fmt;
                        }
                    }
                    if let Some(v) = a.notifications_enabled {
                        cfg.notifications_enabled = v;
                    }
                    if let Some(ms) = a.notification_duration_ms {
                        cfg.notification_duration_ms = ms.clamp(1000, 15000);
                    }
                    if let Some(f) = a.notification_filters {
                        cfg.notification_filters = f;
                    }
                    if let Some(v) = a.minimize_to_tray_on_exit {
                        cfg.minimize_to_tray_on_exit = v;
                    }
                    if let Some(s) = a.clip_sound {
                        if !s.trim().is_empty() && s != "custom" {
                            cfg.clip_sound = s.trim().to_string();
                        }
                    }
                    if let Some(v) = a.clip_sound_enabled {
                        cfg.clip_sound_enabled = v;
                    }
                    if let Some(v) = a.screenshot_copy_to_clipboard {
                        cfg.screenshot_copy_to_clipboard = v;
                    }
                    if let Some(v) = a.screenshot_save_to_storage {
                        cfg.screenshot_save_to_storage = v;
                    }
                    if let Some(v) = a.screenshot_show_preview {
                        cfg.screenshot_show_preview = v;
                    }
                    if let Some(q) = a.screenshot_quality {
                        if matches!(q.as_str(), "png" | "jpg_high" | "jpg_medium") {
                            cfg.screenshot_quality = q;
                        }
                    }
                    if let Some(st) = a.screenshot_highlight_style {
                        if !st.trim().is_empty() {
                            cfg.screenshot_highlight_style = st.trim().to_string();
                        }
                    }
                    if let Some(f) = a.clip_name_format {
                        if !f.trim().is_empty() {
                            cfg.clip_name_format = f.trim().chars().take(120).collect();
                        }
                    }
                    if let Some(f) = a.recording_name_format {
                        if !f.trim().is_empty() {
                            cfg.recording_name_format = f.trim().chars().take(120).collect();
                        }
                    }
                    if let Some(f) = a.screenshot_name_format {
                        if !f.trim().is_empty() {
                            cfg.screenshot_name_format = f.trim().chars().take(120).collect();
                        }
                    }
                    if let Some(v) = a.storage_sense_clips_enabled {
                        cfg.storage_sense_clips_enabled = v;
                    }
                    if let Some(gb) = a.storage_sense_clips_max_gb {
                        cfg.storage_sense_clips_max_gb = gb.clamp(1, 250);
                    }
                    if let Some(v) = a.storage_sense_screenshots_enabled {
                        cfg.storage_sense_screenshots_enabled = v;
                    }
                    if let Some(mb) = a.storage_sense_screenshots_max_mb {
                        cfg.storage_sense_screenshots_max_mb = mb.clamp(100, 10000);
                    }
                    if let Some(v) = a.organize_clips_by_game {
                        cfg.organize_clips_by_game = v;
                    }
                }

                // Re-register imported shortcuts; revert shortcuts cleanly if OS rejects a conflict.
                if register_shortcuts(
                    &app,
                    &cfg.clip_shortcut,
                    &cfg.record_shortcut,
                    &cfg.screenshot_shortcut,
                    &cfg.color_picker_shortcut,
                    &cfg.bookmark_shortcut,
                )
                .is_err()
                {
                    cfg.clip_shortcut = prev_shortcuts.0;
                    cfg.record_shortcut = prev_shortcuts.1;
                    cfg.screenshot_shortcut = prev_shortcuts.2;
                    cfg.color_picker_shortcut = prev_shortcuts.3;
                    cfg.bookmark_shortcut = prev_shortcuts.4;
                    let _ = register_shortcuts(
                        &app,
                        &cfg.clip_shortcut,
                        &cfg.record_shortcut,
                        &cfg.screenshot_shortcut,
                        &cfg.color_picker_shortcut,
                        &cfg.bookmark_shortcut,
                    );
                }
                save_config(&cfg)?;

                // Merge shareable capture settings while keeping local GPU/monitor/mic/output devices.
                let mut cap = load_capture_settings();
                if let Some(c) = bundle.capture {
                    if let Some(enc) = c.encoder {
                        if !enc.trim().is_empty() {
                            cap.encoder = Some(enc.trim().to_string());
                        }
                    }
                    if let Some(fps) = c.fps {
                        cap.fps = fps.clamp(15, 240);
                    }
                    if let Some(res) = c.resolution {
                        cap.resolution = res.map(|r| r.clamp(360, 2160));
                    }
                    if let Some(buf) = c.buffer_seconds {
                        cap.buffer_seconds = buf.clamp(10, 300);
                    }
                    if let Some(tracks) = c.audio_tracks {
                        if !tracks.is_empty() {
                            cap.audio_tracks = tracks.into_iter().take(6).collect();
                        }
                    }
                    if let Some(q) = c.video_quality {
                        if matches!(q.as_str(), "low" | "medium" | "high" | "ultra" | "custom") {
                            cap.video_quality = q;
                        }
                    }
                    if let Some(mbps) = c.custom_bitrate_mbps {
                        cap.custom_bitrate_mbps = mbps.clamp(5, 150);
                    }
                    if let Some(kbps) = c.audio_bitrate_kbps {
                        cap.audio_bitrate_kbps = kbps.clamp(64, 320);
                    }
                    if let Some(framing) = c.capture_framing {
                        if !framing.trim().is_empty() {
                            cap.capture_framing = framing.trim().to_string();
                        }
                    }
                }

                let state = app.state::<RecorderState>();
                let (status, restarted, deferred_for_recording) =
                    recorder::apply_capture_settings_inner(&state, &cap)?;
                let _ = app.emit("recorder-status-changed", status.clone());

                let file_name = src_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "settings.moment".to_string());

                Ok(Some(ImportSettingsResult {
                    settings: build_factory_reset_result(cfg, cap),
                    appearance: bundle.appearance.map(|ap| SharedAppearanceSettings {
                        theme: ap.theme.filter(|t| !t.trim().is_empty()),
                        reduced_motion: ap.reduced_motion,
                        sidebar_collapsed: ap.sidebar_collapsed,
                        ui_zoom: ap.ui_zoom.map(|z| z.clamp(0.6, 1.75)),
                    }),
                    status,
                    restarted,
                    deferred_for_recording,
                    file_name,
                }))
            },
        )
        .await
        .map_err(|e| format!("Import settings task failed: {e}"))?
    }
}

#[derive(Debug, Clone, Serialize)]
struct AppInfo {
    name: String,
    version: String,
    build_profile: String,
    target_os: String,
    target_arch: String,
    github_repo: String,
}

#[derive(Debug, Clone, Serialize)]
struct UpdateCheckResult {
    status: String, // "up_to_date" | "update_available" | "unconfigured"
    current_version: String,
    latest_version: Option<String>,
    release_url: Option<String>,
    download_url: Option<String>,
    notes: Option<String>,
}

fn parse_semver(v: &str) -> (u32, u32, u32) {
    let clean = v.trim().trim_start_matches(['v', 'V']);
    let clean = clean.split(['-', '+']).next().unwrap_or(clean);
    let mut parts = clean.split('.');
    let maj = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let min = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let pat = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (maj, min, pat)
}

#[tauri::command]
fn get_telemetry_enabled() -> bool {
    load_config().telemetry_enabled
}

#[tauri::command]
fn set_telemetry_enabled(enabled: bool) -> Result<bool, String> {
    let mut cfg = load_config();
    cfg.telemetry_enabled = enabled;
    save_config(&cfg)?;
    Ok(cfg.telemetry_enabled)
}

#[tauri::command]
fn get_auto_check_updates() -> bool {
    load_config().auto_check_updates
}

#[tauri::command]
fn set_auto_check_updates(enabled: bool) -> Result<bool, String> {
    let mut cfg = load_config();
    cfg.auto_check_updates = enabled;
    save_config(&cfg)?;
    Ok(cfg.auto_check_updates)
}

#[tauri::command]
fn get_app_info() -> AppInfo {
    AppInfo {
        name: "Moment".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        build_profile: if cfg!(debug_assertions) {
            "Debug".to_string()
        } else {
            "Release".to_string()
        },
        target_os: std::env::consts::OS.to_string(),
        target_arch: std::env::consts::ARCH.to_string(),
        github_repo: GITHUB_REPO.to_string(),
    }
}

fn curl_get(url: &str, accept: &str) -> Result<Vec<u8>, String> {
    let mut cmd = std::process::Command::new("curl");
    cmd.args([
        "-fsSL",
        "--connect-timeout",
        "10",
        "--max-time",
        "20",
        "-H",
        &format!("Accept: {accept}"),
        "-H",
        "User-Agent: Moment-Updater",
        url,
    ]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to reach GitHub: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "Could not fetch latest release from GitHub.".into()
        } else {
            err
        });
    }
    Ok(out.stdout)
}

fn unescape_entities(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn html_release_notes_to_markdown(xml_escaped_html: &str) -> Option<String> {
    let html = unescape_entities(xml_escaped_html);
    let mut s = html
        .replace("\r\n", "\n")
        .replace("<h1>", "\n### ")
        .replace("</h1>", "\n")
        .replace("<h2>", "\n### ")
        .replace("</h2>", "\n")
        .replace("<h3>", "\n### ")
        .replace("</h3>", "\n")
        .replace("<h4>", "\n### ")
        .replace("</h4>", "\n")
        .replace("<li>", "\n- ")
        .replace("</li>", "")
        .replace("<p>", "\n")
        .replace("</p>", "\n")
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("<strong>", "**")
        .replace("</strong>", "**")
        .replace("<b>", "**")
        .replace("</b>", "**")
        .replace("<code>", "`")
        .replace("</code>", "`");

    // Strip any remaining HTML tags (e.g. <ul>, </ul>, <a ...>, </a>).
    let mut stripped = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => stripped.push(ch),
            _ => {}
        }
    }
    s = unescape_entities(&stripped);

    let mut lines: Vec<String> = Vec::new();
    let mut prev_blank = true;
    for raw in s.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            if !prev_blank {
                lines.push(String::new());
                prev_blank = true;
            }
        } else {
            lines.push(trimmed.to_string());
            prev_blank = false;
        }
    }
    let joined = lines.join("\n").trim().to_string();
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

fn pick_preferred_asset(assets: &[(String, String)]) -> Option<String> {
    // Prefer NSIS *-setup.exe (clean silent /S upgrade), then .msi, then any .exe
    let find_by = |pred: &dyn Fn(&str) -> bool| -> Option<String> {
        assets.iter().find_map(|(name, url)| {
            let lower = name.to_ascii_lowercase();
            if pred(&lower) {
                Some(url.clone())
            } else {
                None
            }
        })
    };
    find_by(&|n| n.ends_with("-setup.exe"))
        .or_else(|| find_by(&|n| n.ends_with(".msi")))
        .or_else(|| find_by(&|n| n.ends_with(".exe")))
}

fn fetch_latest_tag_web(repo: &str) -> Result<String, String> {
    let url = format!("https://github.com/{repo}/releases/latest");
    let raw = curl_get(&url, "application/json")?;
    let body: serde_json::Value =
        serde_json::from_slice(&raw).map_err(|e| format!("Invalid GitHub response: {e}"))?;
    let tag = body
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if tag.is_empty() {
        return Err("No published release tag found on GitHub.".into());
    }
    Ok(tag)
}

fn fetch_release_asset_web(repo: &str, tag: &str) -> Option<String> {
    let url = format!("https://github.com/{repo}/releases/expanded_assets/{tag}");
    let raw = curl_get(&url, "text/html").ok()?;
    let html = String::from_utf8_lossy(&raw);
    let needle = format!("/{repo}/releases/download/{tag}/");
    let needle_lower = needle.to_ascii_lowercase();
    let html_lower = html.to_ascii_lowercase();

    let mut assets: Vec<(String, String)> = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel_idx) = html_lower[search_from..].find(&needle_lower) {
        let start = search_from + rel_idx + needle.len();
        if let Some(end_rel) = html[start..].find(['"', '\'', '?', '#', '<', ' ']) {
            let file_name = &html[start..start + end_rel];
            if !file_name.is_empty() && !file_name.contains('/') {
                let full_url =
                    format!("https://github.com/{repo}/releases/download/{tag}/{file_name}");
                assets.push((file_name.to_string(), full_url));
            }
            search_from = start + end_rel;
        } else {
            break;
        }
    }
    pick_preferred_asset(&assets)
}

fn fetch_release_notes_atom(repo: &str, tag: &str) -> Option<String> {
    let url = format!("https://github.com/{repo}/releases.atom");
    let raw = curl_get(&url, "application/atom+xml").ok()?;
    let xml = String::from_utf8_lossy(&raw);
    let tag_href = format!("/releases/tag/{tag}\"");

    let mut rest = xml.as_ref();
    while let Some(entry_start) = rest.find("<entry>") {
        let after_start = &rest[entry_start + 7..];
        let Some(entry_end) = after_start.find("</entry>") else {
            break;
        };
        let entry = &after_start[..entry_end];
        if entry.contains(&tag_href) || entry.contains(&format!("<title>{tag}</title>")) {
            if let Some(c_start) = entry.find("<content") {
                if let Some(gt) = entry[c_start..].find('>') {
                    let content_body = &entry[c_start + gt + 1..];
                    if let Some(c_end) = content_body.find("</content>") {
                        return html_release_notes_to_markdown(&content_body[..c_end]);
                    }
                }
            }
            return None;
        }
        rest = &after_start[entry_end + 8..];
    }
    None
}

fn fetch_release_details_api(
    repo: &str,
) -> Result<(String, Option<String>, Option<String>, Option<String>), String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let raw = curl_get(&url, "application/vnd.github+json")?;
    let body: serde_json::Value =
        serde_json::from_slice(&raw).map_err(|e| format!("Invalid GitHub response: {e}"))?;
    let tag = body
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let release_url = body
        .get("html_url")
        .and_then(|v| v.as_str())
        .map(String::from);
    let notes = body
        .get("body")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let assets: Vec<(String, String)> = body
        .get("assets")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|asset| {
                    let name = asset.get("name")?.as_str()?.to_string();
                    let dl = asset.get("browser_download_url")?.as_str()?.to_string();
                    Some((name, dl))
                })
                .collect()
        })
        .unwrap_or_default();
    let download_url = pick_preferred_asset(&assets);
    Ok((tag, release_url, download_url, notes))
}

#[tauri::command]
async fn check_for_updates() -> Result<UpdateCheckResult, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let repo = GITHUB_REPO.trim().to_string();
    if repo.is_empty() {
        return Ok(UpdateCheckResult {
            status: "unconfigured".to_string(),
            current_version: current,
            latest_version: None,
            release_url: None,
            download_url: None,
            notes: None,
        });
    }

    tauri::async_runtime::spawn_blocking(move || -> Result<UpdateCheckResult, String> {
        // 1. Check latest tag via github.com (not api.github.com) so routine update checks
        // never hit GitHub's 60 req/hr unauthenticated REST API rate limit (HTTP 403).
        if let Ok(web_tag) = fetch_latest_tag_web(&repo) {
            let is_newer = parse_semver(&web_tag) > parse_semver(&current);
            let web_release_url = Some(format!("https://github.com/{repo}/releases/tag/{web_tag}"));

            if !is_newer {
                return Ok(UpdateCheckResult {
                    status: "up_to_date".to_string(),
                    current_version: current,
                    latest_version: Some(web_tag),
                    release_url: web_release_url,
                    download_url: None,
                    notes: None,
                });
            }

            // Newer release exists: prefer REST API for pristine Markdown notes + assets,
            // falling back seamlessly to github.com expanded_assets + releases.atom if rate-limited.
            if let Ok((api_tag, api_url, api_dl, api_notes)) = fetch_release_details_api(&repo) {
                if !api_tag.is_empty() {
                    let dl = api_dl.or_else(|| fetch_release_asset_web(&repo, &api_tag));
                    let notes = api_notes.or_else(|| fetch_release_notes_atom(&repo, &api_tag));
                    return Ok(UpdateCheckResult {
                        status: "update_available".to_string(),
                        current_version: current,
                        latest_version: Some(api_tag),
                        release_url: api_url.or(web_release_url),
                        download_url: dl,
                        notes,
                    });
                }
            }

            let download_url = fetch_release_asset_web(&repo, &web_tag);
            let notes = fetch_release_notes_atom(&repo, &web_tag);
            return Ok(UpdateCheckResult {
                status: "update_available".to_string(),
                current_version: current,
                latest_version: Some(web_tag),
                release_url: web_release_url,
                download_url,
                notes,
            });
        }

        // 2. Fallback to GitHub REST API if github.com/releases/latest JSON ever changes format.
        let (tag, release_url, download_url, notes) = fetch_release_details_api(&repo)?;
        let is_newer = !tag.is_empty() && parse_semver(&tag) > parse_semver(&current);
        Ok(UpdateCheckResult {
            status: if is_newer {
                "update_available".to_string()
            } else {
                "up_to_date".to_string()
            },
            current_version: current,
            latest_version: if tag.is_empty() { None } else { Some(tag) },
            release_url,
            download_url,
            notes,
        })
    })
    .await
    .map_err(|e| format!("Update check task failed: {e}"))?
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
struct PendingWhatsNew {
    version: String,
    notes: Option<String>,
}

fn pending_whats_new_path() -> std::path::PathBuf {
    config::app_data_dir().join("pending_whats_new.json")
}

#[tauri::command]
fn get_pending_whats_new() -> Option<PendingWhatsNew> {
    let path = pending_whats_new_path();
    let raw = std::fs::read_to_string(&path).ok()?;
    let pending: PendingWhatsNew = serde_json::from_str(&raw).ok()?;
    let current = env!("CARGO_PKG_VERSION");
    if parse_semver(current) >= parse_semver(&pending.version) {
        Some(pending)
    } else {
        None
    }
}

#[tauri::command]
fn dismiss_whats_new() {
    let _ = std::fs::remove_file(pending_whats_new_path());
}

#[tauri::command]
async fn simulate_update(app: AppHandle) -> Result<(), String> {
    #[cfg(not(debug_assertions))]
    {
        let _ = app;
        return Err("Update simulation is only available in Debug builds.".into());
    }
    #[cfg(debug_assertions)]
    {
        let app_dl = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let emit_progress = |stage: &str, percent: Option<u8>, detail: &str| {
                let _ = app_dl.emit(
                    "download-progress",
                    env_check::DownloadProgressEvent {
                        id: "app-update".to_string(),
                        title: "Updating Moment (Simulated)".to_string(),
                        stage: stage.to_string(),
                        percent,
                        detail: detail.to_string(),
                    },
                );
            };

            let total_mb = 2.8_f32;
            emit_progress("downloading", Some(0), "Starting simulated download...");
            for pct in (10..=100).step_by(10) {
                std::thread::sleep(std::time::Duration::from_millis(160));
                let cur_mb = (total_mb * (pct as f32 / 100.0) * 10.0).round() / 10.0;
                emit_progress(
                    "downloading",
                    Some(pct),
                    &format!("{cur_mb:.1} / {total_mb:.1} MB"),
                );
            }
            emit_progress(
                "extracting",
                Some(100),
                "Installing update silently (simulated)...",
            );
            std::thread::sleep(std::time::Duration::from_millis(900));
            emit_progress("done", Some(100), "Simulated update complete.");
        })
        .await
        .map_err(|e| format!("Simulation failed: {e}"))?;
        Ok(())
    }
}

#[tauri::command]
async fn uninstall_app(app: AppHandle) -> Result<(), String> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        return Err("Uninstalling from inside the app is only supported on Windows.".into());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let pid = std::process::id();
        let nsis_uninstaller = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|dir| dir.join("uninstall.exe")))
            .filter(|p| p.is_file());

        if let Some(uninst) = nsis_uninstaller {
            let _ = apply_windows_autostart(false);
            let uninst_esc = uninst.to_string_lossy().replace('\'', "''");
            let ps = format!(
                "try {{ Wait-Process -Id {pid} -Timeout 15 -ErrorAction SilentlyContinue }} catch {{}}; Start-Sleep -Milliseconds 300; Start-Process -FilePath '{uninst_esc}'"
            );
            Command::new("powershell")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("Failed to launch uninstaller: {e}"))?;

            let app_exit = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(250));
                graceful_shutdown(&app_exit);
            });
            return Ok(());
        }

        // Fallback: look up MSI / installed entry in Windows Registry
        let reg_lookup = r#"
$paths = @(
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'
)
$entry = Get-ItemProperty -Path $paths -ErrorAction SilentlyContinue |
    Where-Object { $_.DisplayName -eq 'Moment' -and $_.UninstallString } |
    Select-Object -First 1
if ($entry) { Write-Output $entry.UninstallString }
"#;
        let out = Command::new("powershell")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                reg_lookup,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to query installed apps: {e}"))?;

        let uninst_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if uninst_str.is_empty() {
            return Err(
                "Moment is running as a portable build with no installer registered. Close Moment and delete the executable directly."
                    .into(),
            );
        }

        let _ = apply_windows_autostart(false);
        let lower = uninst_str.to_ascii_lowercase();
        let ps = if lower.contains("msiexec") {
            let args = uninst_str.replace("/I", "/X").replace("/i", "/X");
            let args_part = args
                .split_once(' ')
                .map(|(_, rest)| rest.trim())
                .unwrap_or("")
                .replace('\'', "''");
            format!(
                "try {{ Wait-Process -Id {pid} -Timeout 15 -ErrorAction SilentlyContinue }} catch {{}}; Start-Sleep -Milliseconds 300; Start-Process -FilePath 'msiexec.exe' -ArgumentList '{args_part}'"
            )
        } else {
            let exe_clean = uninst_str.trim_matches('"').replace('\'', "''");
            format!(
                "try {{ Wait-Process -Id {pid} -Timeout 15 -ErrorAction SilentlyContinue }} catch {{}}; Start-Sleep -Milliseconds 300; Start-Process -FilePath '{exe_clean}'"
            )
        };

        Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to launch uninstaller: {e}"))?;

        let app_exit = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(250));
            graceful_shutdown(&app_exit);
        });
        Ok(())
    }
}

#[tauri::command]
async fn install_update(
    app: AppHandle,
    download_url: String,
    version: Option<String>,
    notes: Option<String>,
) -> Result<(), String> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, download_url, version, notes);
        return Err("Silent auto-install is currently only implemented on Windows.".into());
    }

    #[cfg(target_os = "windows")]
    {
        use std::io::{BufRead, BufReader};
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let trimmed = download_url.trim().to_string();
        let repo = GITHUB_REPO.trim();
        let expected_prefix = format!("https://github.com/{repo}/releases/download/");
        if repo.is_empty()
            || !trimmed.starts_with(&expected_prefix)
            || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err("Refusing to download update from untrusted URL.".into());
        }
        let lower = trimmed.to_ascii_lowercase();
        let ext = if lower.ends_with(".msi") {
            "msi"
        } else if lower.ends_with(".exe") {
            "exe"
        } else {
            return Err("Update asset must be a Windows .exe or .msi installer.".into());
        };

        let app_dl = app.clone();
        let installer_path = tauri::async_runtime::spawn_blocking(move || -> Result<std::path::PathBuf, String> {
            let emit_progress = |stage: &str, percent: Option<u8>, detail: &str| {
                let _ = app_dl.emit(
                    "download-progress",
                    env_check::DownloadProgressEvent {
                        id: "app-update".to_string(),
                        title: "Updating Moment".to_string(),
                        stage: stage.to_string(),
                        percent,
                        detail: detail.to_string(),
                    },
                );
            };

            let updates_dir = config::app_data_dir().join("updates");
            std::fs::create_dir_all(&updates_dir)
                .map_err(|e| format!("Failed to create updates folder: {e}"))?;
            let dest = updates_dir.join(format!("moment_update.{ext}"));
            let _ = std::fs::remove_file(&dest);

            emit_progress("downloading", Some(0), "Downloading update...");

            let url_esc = trimmed.replace('\'', "''");
            let dest_esc = dest.to_string_lossy().replace('\'', "''");
            let ps_dl = format!(
                r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Net.Http
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$handler = New-Object System.Net.Http.HttpClientHandler
$handler.AllowAutoRedirect = $true
$client = New-Object System.Net.Http.HttpClient($handler)
$client.Timeout = [TimeSpan]::FromMinutes(10)
$resp = $client.GetAsync('{url_esc}', [System.Net.Http.HttpCompletionOption]::ResponseHeadersRead).Result
$resp.EnsureSuccessStatusCode() | Out-Null
$total = $resp.Content.Headers.ContentLength
$inStream = $resp.Content.ReadAsStreamAsync().Result
$outStream = [System.IO.File]::Create('{dest_esc}')
$buf = New-Object byte[] 131072
$readTotal = [long]0
$lastPct = -1
try {{
    while (($n = $inStream.Read($buf, 0, $buf.Length)) -gt 0) {{
        $outStream.Write($buf, 0, $n)
        $readTotal += $n
        if ($total -and $total -gt 0) {{
            $pct = [int][Math]::Floor(($readTotal * 100.0) / $total)
            if ($pct -ne $lastPct) {{
                $lastPct = $pct
                $mb = [Math]::Round($readTotal / 1MB, 1)
                $totMb = [Math]::Round($total / 1MB, 1)
                [Console]::Out.WriteLine("PROGRESS|$pct|$mb / $totMb MB")
                [Console]::Out.Flush()
            }}
        }}
    }}
}} finally {{
    $outStream.Dispose()
    $inStream.Dispose()
    $resp.Dispose()
    $client.Dispose()
}}
"#
            );

            let mut child = Command::new("powershell")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps_dl])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("Failed to start update download: {e}"))?;

            if let Some(stdout) = child.stdout.take() {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    if let Some(rest) = line.trim().strip_prefix("PROGRESS|") {
                        let mut parts = rest.splitn(2, '|');
                        let pct = parts.next().and_then(|p| p.parse::<u8>().ok());
                        let detail = parts.next().unwrap_or("Downloading...");
                        emit_progress("downloading", pct, detail);
                    }
                }
            }

            let out = child
                .wait_with_output()
                .map_err(|e| format!("Update download failed: {e}"))?;
            if !out.status.success() || !dest.is_file() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let msg = if err.is_empty() {
                    "Failed to download update installer.".to_string()
                } else {
                    err
                };
                emit_progress("error", None, &msg);
                return Err(msg);
            }

            emit_progress("extracting", Some(100), "Installing update silently...");
            Ok(dest)
        })
        .await
        .map_err(|e| format!("Update task failed: {e}"))??;

        let pid = std::process::id();
        let current_exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let inst_esc = installer_path.to_string_lossy().replace('\'', "''");
        let exe_esc = current_exe.replace('\'', "''");

        let install_cmd = if ext == "msi" {
            format!(
                "Start-Process -FilePath 'msiexec.exe' -ArgumentList '/i','{inst_esc}','/qn','/norestart' -Wait -WindowStyle Hidden"
            )
        } else {
            format!(
                "Start-Process -FilePath '{inst_esc}' -ArgumentList '/S' -Wait -WindowStyle Hidden"
            )
        };

        let ps_apply = format!(
            r#"
try {{ Wait-Process -Id {pid} -Timeout 15 -ErrorAction SilentlyContinue }} catch {{}}
Start-Sleep -Milliseconds 350
{install_cmd}
Remove-Item -Path '{inst_esc}' -Force -ErrorAction SilentlyContinue
if ('{exe_esc}' -and (Test-Path '{exe_esc}')) {{
    Start-Process -FilePath '{exe_esc}'
}}
"#
        );

        if let Some(ver) = version
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
        {
            let pending = PendingWhatsNew {
                version: ver,
                notes: notes
                    .map(|n| n.trim().to_string())
                    .filter(|n| !n.is_empty()),
            };
            if let Ok(json) = serde_json::to_string_pretty(&pending) {
                let _ = std::fs::create_dir_all(config::app_data_dir());
                let _ = std::fs::write(pending_whats_new_path(), json);
            }
        }

        Command::new("powershell")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &ps_apply,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to launch silent updater: {e}"))?;

        let app_exit = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(250));
            graceful_shutdown(&app_exit);
        });

        Ok(())
    }
}

#[tauri::command]
async fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    let trimmed = url.trim().to_string();
    if !trimmed.starts_with("https://")
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("Only valid HTTPS URLs may be opened externally.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        app.opener()
            .open_url(&trimmed, None::<&str>)
            .map_err(|e| format!("Failed to open URL: {e}"))
    })
    .await
    .map_err(|e| format!("Open URL task failed: {e}"))?
}

#[tauri::command]
fn set_ui_zoom(window: tauri::WebviewWindow, zoom: f64) -> Result<f64, String> {
    let clamped = zoom.clamp(0.6, 1.75);
    window
        .set_zoom(clamped)
        .map_err(|e| format!("Failed to set zoom: {e}"))?;
    Ok(clamped)
}

#[derive(Debug, Clone, Serialize)]
struct WallpaperPalette {
    color_scheme: String,
    bg: String,
    surface: String,
    surface_2: String,
    border: String,
    border_strong: String,
    text: String,
    text_secondary: String,
    muted: String,
    accent: String,
    accent_hover: String,
    accent_fg: String,
}

#[tauri::command]
async fn extract_wallpaper_theme() -> Result<WallpaperPalette, String> {
    #[cfg(not(target_os = "windows"))]
    {
        return Err("Wallpaper matching is currently only supported on Windows.".into());
    }
    #[cfg(target_os = "windows")]
    {
        tauri::async_runtime::spawn_blocking(move || -> Result<WallpaperPalette, String> {
            use windows::Win32::UI::WindowsAndMessaging::{
                SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
            };

            let mut buf = vec![0u16; 520];
            let mut candidates: Vec<std::path::PathBuf> = Vec::new();
            unsafe {
                if SystemParametersInfoW(
                    SPI_GETDESKWALLPAPER,
                    buf.len() as u32,
                    Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                )
                .is_ok()
                {
                    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
                    if !s.is_empty() {
                        candidates.push(std::path::PathBuf::from(s));
                    }
                }
            }
            if let Some(roaming) = dirs::config_dir() {
                candidates.push(
                    roaming
                        .join("Microsoft")
                        .join("Windows")
                        .join("Themes")
                        .join("TranscodedWallpaper"),
                );
            }

            let mut decoded = None;
            for p in &candidates {
                if p.is_file() {
                    if let Ok(img) = image::open(p) {
                        decoded = Some(img);
                        break;
                    }
                }
            }
            let img = decoded.ok_or_else(|| {
                "Could not read your current Windows desktop wallpaper.".to_string()
            })?;
            let small = img
                .resize_exact(64, 64, image::imageops::FilterType::Triangle)
                .to_rgb8();

            let mut sum_r = 0.0f64;
            let mut sum_g = 0.0f64;
            let mut sum_b = 0.0f64;
            let mut count = 0.0f64;

            // Bucket hues into 24 bins to pick the most prominent vibrant accent color
            let mut bins = [(0.0f64, 0.0f64, 0.0f64, 0.0f64); 24];

            for px in small.pixels() {
                let r = px[0] as f64 / 255.0;
                let g = px[1] as f64 / 255.0;
                let b = px[2] as f64 / 255.0;
                sum_r += r;
                sum_g += g;
                sum_b += b;
                count += 1.0;

                let max = r.max(g).max(b);
                let min = r.min(g).min(b);
                let d = max - min;
                let l = (max + min) * 0.5;
                let s = if d < 1e-5 {
                    0.0
                } else {
                    d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-5)
                };
                if s > 0.16 && l > 0.08 && l < 0.92 {
                    let mut h = if max == r {
                        ((g - b) / d) % 6.0
                    } else if max == g {
                        (b - r) / d + 2.0
                    } else {
                        (r - g) / d + 4.0
                    } * 60.0;
                    if h < 0.0 {
                        h += 360.0;
                    }
                    let idx = ((h / 15.0) as usize).min(23);
                    let w = s * s * (1.0 - (l - 0.52).abs()).max(0.25);
                    bins[idx].0 += w;
                    bins[idx].1 += r * w;
                    bins[idx].2 += g * w;
                    bins[idx].3 += b * w;
                }
            }

            let avg_r = (sum_r / count.max(1.0)).clamp(0.0, 1.0);
            let avg_g = (sum_g / count.max(1.0)).clamp(0.0, 1.0);
            let avg_b = (sum_b / count.max(1.0)).clamp(0.0, 1.0);
            let avg_lum = 0.2126 * avg_r + 0.7152 * avg_g + 0.0722 * avg_b;

            let best_bin = bins
                .iter()
                .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
                .copied()
                .unwrap_or((0.0, 0.0, 0.0, 0.0));

            let has_vivid = best_bin.0 > 0.35;
            let (base_acc_r, base_acc_g, base_acc_b) = if has_vivid {
                (
                    best_bin.1 / best_bin.0,
                    best_bin.2 / best_bin.0,
                    best_bin.3 / best_bin.0,
                )
            } else {
                (avg_r, avg_g, avg_b)
            };

            let hex = |r: f64, g: f64, b: f64| -> String {
                format!(
                    "#{:02x}{:02x}{:02x}",
                    (r.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (g.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (b.clamp(0.0, 1.0) * 255.0).round() as u8
                )
            };
            let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
            let mix_rgb = |a: (f64, f64, f64), b: (f64, f64, f64), t: f64| {
                (lerp(a.0, b.0, t), lerp(a.1, b.1, t), lerp(a.2, b.2, t))
            };

            // Normalize tint direction toward the vivid accent + average wallpaper hue
            let tint = mix_rgb(
                (avg_r, avg_g, avg_b),
                (base_acc_r, base_acc_g, base_acc_b),
                0.65,
            );

            if avg_lum > 0.62 {
                // Bright/light wallpaper -> crisp light theme (like Glacier / Sky / Sakura)
                let (mut ar, mut ag, mut ab) = if has_vivid {
                    (base_acc_r, base_acc_g, base_acc_b)
                } else {
                    (0.14, 0.15, 0.18)
                };
                // Ensure dark enough accent on light backgrounds
                let a_lum = 0.2126 * ar + 0.7152 * ag + 0.0722 * ab;
                if a_lum > 0.48 {
                    let scale = 0.42 / a_lum.max(0.01);
                    ar *= scale;
                    ag *= scale;
                    ab *= scale;
                }
                let bg_c = mix_rgb((0.94, 0.94, 0.96), tint, 0.14);
                let surf_c = mix_rgb((0.985, 0.985, 0.992), tint, 0.09);
                let surf2_c = mix_rgb((0.90, 0.90, 0.93), tint, 0.18);
                let text_c = mix_rgb((0.08, 0.08, 0.10), tint, 0.12);
                let text2_c = mix_rgb((0.28, 0.29, 0.34), tint, 0.18);
                let muted_c = mix_rgb((0.46, 0.47, 0.52), tint, 0.16);
                let hov = (ar * 0.86, ag * 0.86, ab * 0.86);
                let ar_u8 = (ar.clamp(0.0, 1.0) * 255.0).round() as u8;
                let ag_u8 = (ag.clamp(0.0, 1.0) * 255.0).round() as u8;
                let ab_u8 = (ab.clamp(0.0, 1.0) * 255.0).round() as u8;

                Ok(WallpaperPalette {
                    color_scheme: "light".to_string(),
                    bg: hex(bg_c.0, bg_c.1, bg_c.2),
                    surface: hex(surf_c.0, surf_c.1, surf_c.2),
                    surface_2: hex(surf2_c.0, surf2_c.1, surf2_c.2),
                    border: format!("rgba({ar_u8}, {ag_u8}, {ab_u8}, 0.16)"),
                    border_strong: format!("rgba({ar_u8}, {ag_u8}, {ab_u8}, 0.34)"),
                    text: hex(text_c.0, text_c.1, text_c.2),
                    text_secondary: hex(text2_c.0, text2_c.1, text2_c.2),
                    muted: hex(muted_c.0, muted_c.1, muted_c.2),
                    accent: hex(ar, ag, ab),
                    accent_hover: hex(hov.0, hov.1, hov.2),
                    accent_fg: "#ffffff".to_string(),
                })
            } else {
                // Dark or colorful wallpaper -> rich colored dark theme (like Galaxy / Ocean / Moss)
                let (mut ar, mut ag, mut ab) = if has_vivid {
                    (base_acc_r, base_acc_g, base_acc_b)
                } else {
                    (0.92, 0.93, 0.96)
                };
                // Lift accent brightness so it pops cleanly on dark surfaces
                let a_lum = 0.2126 * ar + 0.7152 * ag + 0.0722 * ab;
                if a_lum < 0.52 {
                    let lift = ((0.60 - a_lum) / (1.0 - a_lum).max(0.1)).clamp(0.0, 0.72);
                    ar += (1.0 - ar) * lift;
                    ag += (1.0 - ag) * lift;
                    ab += (1.0 - ab) * lift;
                }
                let bg_c = mix_rgb((0.035, 0.036, 0.042), tint, 0.16);
                let surf_c = mix_rgb((0.062, 0.064, 0.074), tint, 0.22);
                let surf2_c = mix_rgb((0.095, 0.098, 0.112), tint, 0.28);
                let text_c = mix_rgb((0.96, 0.96, 0.98), (ar, ag, ab), 0.10);
                let text2_c = mix_rgb((0.68, 0.70, 0.75), (ar, ag, ab), 0.20);
                let muted_c = mix_rgb((0.42, 0.44, 0.49), (ar, ag, ab), 0.22);
                let hov = mix_rgb((ar, ag, ab), (1.0, 1.0, 1.0), 0.18);
                let ar_u8 = (ar.clamp(0.0, 1.0) * 255.0).round() as u8;
                let ag_u8 = (ag.clamp(0.0, 1.0) * 255.0).round() as u8;
                let ab_u8 = (ab.clamp(0.0, 1.0) * 255.0).round() as u8;
                let final_lum = 0.2126 * ar + 0.7152 * ag + 0.0722 * ab;

                Ok(WallpaperPalette {
                    color_scheme: "dark".to_string(),
                    bg: hex(bg_c.0, bg_c.1, bg_c.2),
                    surface: hex(surf_c.0, surf_c.1, surf_c.2),
                    surface_2: hex(surf2_c.0, surf2_c.1, surf2_c.2),
                    border: format!("rgba({ar_u8}, {ag_u8}, {ab_u8}, 0.16)"),
                    border_strong: format!("rgba({ar_u8}, {ag_u8}, {ab_u8}, 0.34)"),
                    text: hex(text_c.0, text_c.1, text_c.2),
                    text_secondary: hex(text2_c.0, text2_c.1, text2_c.2),
                    muted: hex(muted_c.0, muted_c.1, muted_c.2),
                    accent: hex(ar, ag, ab),
                    accent_hover: hex(hov.0, hov.1, hov.2),
                    accent_fg: if final_lum > 0.45 {
                        "#09090b".to_string()
                    } else {
                        "#ffffff".to_string()
                    },
                })
            }
        })
        .await
        .map_err(|e| format!("Wallpaper theme task failed: {e}"))?
    }
}

#[tauri::command]
fn list_system_fonts() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        use std::collections::BTreeSet;
        use windows::Win32::Foundation::LPARAM;
        use windows::Win32::Graphics::Gdi::{
            DEFAULT_CHARSET, EnumFontFamiliesExW, GetDC, LOGFONTW, ReleaseDC, TEXTMETRICW,
        };

        unsafe extern "system" fn enum_proc(
            lpelfe: *const LOGFONTW,
            _lpntme: *const TEXTMETRICW,
            _font_type: u32,
            lparam: LPARAM,
        ) -> i32 {
            if !lpelfe.is_null() && lparam.0 != 0 {
                let lf = unsafe { &*lpelfe };
                let end = lf
                    .lfFaceName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(lf.lfFaceName.len());
                let name = String::from_utf16_lossy(&lf.lfFaceName[..end])
                    .trim()
                    .to_string();
                if !name.is_empty() && !name.starts_with('@') {
                    let set = unsafe { &mut *(lparam.0 as *mut BTreeSet<String>) };
                    set.insert(name);
                }
            }
            1
        }

        let mut fonts = BTreeSet::<String>::new();
        unsafe {
            let hdc = GetDC(None);
            if !hdc.is_invalid() {
                let mut lf = LOGFONTW::default();
                lf.lfCharSet = DEFAULT_CHARSET;
                let ptr = (&mut fonts as *mut BTreeSet<String>) as isize;
                EnumFontFamiliesExW(hdc, &lf, Some(enum_proc), LPARAM(ptr), 0);
                ReleaseDC(None, hdc);
            }
        }
        fonts.into_iter().collect()
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec![
            "Inter".to_string(),
            "Arial".to_string(),
            "Georgia".to_string(),
            "Courier New".to_string(),
        ]
    }
}

#[cfg(target_os = "windows")]
pub fn trim_process_working_set() {
    use std::collections::{HashMap, HashSet};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, PROCESS_SET_QUOTA, SetProcessWorkingSetSize,
    };

    unsafe {
        // Avoid paging out the active Media Foundation / WGC / audio capture working set while
        // recording or buffering; still trim descendant WebView2 processes where UI RAM lives.
        if !crate::mf_recorder::is_recording_active() {
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }

        // Also trim working sets of our own child WebView2 processes (msedgewebview2.exe)
        // without ever touching any unrelated system or user processes.
        let my_pid = std::process::id();
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return;
        };
        let mut children_by_parent: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                children_by_parent
                    .entry(entry.th32ParentProcessID)
                    .or_default()
                    .push(entry.th32ProcessID);
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);

        // BFS from our PID to collect all descendant PIDs (WebView2 browser, GPU, renderer, utility)
        let mut visited = HashSet::new();
        let mut stack = vec![my_pid];
        let mut descendants = Vec::new();
        while let Some(pid) = stack.pop() {
            if let Some(kids) = children_by_parent.get(&pid) {
                for &kid in kids {
                    if kid != my_pid && visited.insert(kid) {
                        descendants.push(kid);
                        stack.push(kid);
                    }
                }
            }
        }

        for pid in descendants {
            if let Ok(handle) = OpenProcess(PROCESS_SET_QUOTA, false, pid) {
                let _ = SetProcessWorkingSetSize(handle, usize::MAX, usize::MAX);
                let _ = CloseHandle(handle);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn trim_process_working_set() {}

/// Suspend a hidden WebView2 window so Windows reclaims its JS heap, decoded images,
/// and GPU compositor memory while Rust background recording/clipping continues unaffected.
pub fn suspend_webview(win: &tauri::WebviewWindow) {
    let suspend_seq = MAIN_VIS_SEQ.load(std::sync::atomic::Ordering::Acquire);
    #[cfg(target_os = "windows")]
    {
        let _ = win.with_webview(move |wv| unsafe {
            use webview2_com::Microsoft::Web::WebView2::Win32::{
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, ICoreWebView2_3, ICoreWebView2_19,
            };
            use webview2_com::TrySuspendCompletedHandler;
            use windows_core::Interface;

            let controller = wv.controller();
            // CRITICAL: TrySuspend silently fails in WebView2 unless IsVisible is FALSE first!
            let _ = controller.SetIsVisible(false);
            if let Ok(core) = controller.CoreWebView2() {
                if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                    let _ = core19
                        .SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
                }
                if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                    let handler = TrySuspendCompletedHandler::create(Box::new(move |_, _| {
                        if MAIN_VIS_SEQ.load(std::sync::atomic::Ordering::Acquire) == suspend_seq {
                            std::thread::spawn(|| {
                                trim_process_working_set();
                            });
                        }
                        Ok(())
                    }));
                    let _ = core3.TrySuspend(&handler);
                }
            }
        });
    }
    // Trim immediately and again once Chromium finishes async GC / GPU cache eviction,
    // cancelling immediately if the user reopens/restores the window.
    std::thread::spawn(move || {
        if MAIN_VIS_SEQ.load(std::sync::atomic::Ordering::Acquire) != suspend_seq {
            return;
        }
        trim_process_working_set();
        std::thread::sleep(std::time::Duration::from_millis(650));
        if MAIN_VIS_SEQ.load(std::sync::atomic::Ordering::Acquire) != suspend_seq {
            return;
        }
        trim_process_working_set();
        std::thread::sleep(std::time::Duration::from_millis(1800));
        if MAIN_VIS_SEQ.load(std::sync::atomic::Ordering::Acquire) != suspend_seq {
            return;
        }
        trim_process_working_set();
    });
}

/// Resume a previously suspended WebView2 window right before showing it.
pub fn resume_webview(win: &tauri::WebviewWindow) {
    #[cfg(target_os = "windows")]
    {
        let _ = win.with_webview(move |wv| unsafe {
            use webview2_com::Microsoft::Web::WebView2::Win32::{
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, ICoreWebView2_3, ICoreWebView2_19,
            };
            use windows_core::Interface;

            let controller = wv.controller();
            if let Ok(core) = controller.CoreWebView2() {
                // Resume renderer BEFORE toggling visibility so Chromium immediately starts thawing.
                if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                    let _ = core3.Resume();
                }
                if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                    let _ = core19
                        .SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
                }
            }
            let _ = controller.SetIsVisible(true);
        });
    }
}

#[cfg(target_os = "windows")]
fn spawn_session_lock_watcher(app: AppHandle) {
    use std::sync::OnceLock;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG,
        RegisterClassW, TranslateMessage, WM_WTSSESSION_CHANGE, WNDCLASSW, WTS_SESSION_LOCK,
        WTS_SESSION_UNLOCK,
    };
    use windows::core::w;

    static WATCHER_APP: OnceLock<AppHandle> = OnceLock::new();
    let _ = WATCHER_APP.set(app);

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_WTSSESSION_CHANGE {
            if let Some(app_handle) = WATCHER_APP.get() {
                let code = wparam.0 as u32;
                if code == WTS_SESSION_LOCK {
                    let app_bg = app_handle.clone();
                    std::thread::spawn(move || {
                        let state = app_bg.state::<RecorderState>();
                        if recorder::pause_clipping_for_lock(&state) {
                            let _ = app_bg.emit(
                                "shortcut-action",
                                ShortcutEventPayload {
                                    action: "buffer_stopped".into(),
                                    detail: Some("Paused while PC is locked".into()),
                                    error: None,
                                },
                            );
                        }
                        trim_process_working_set();
                    });
                } else if code == WTS_SESSION_UNLOCK {
                    let app_bg = app_handle.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(450));
                        let state = app_bg.state::<RecorderState>();
                        let resumed = match recorder::resume_clipping_from_lock(&state) {
                            Ok(true) => true,
                            Ok(false) => false,
                            Err(_) => {
                                // DisplayPort / HDR monitors can take ~1s to finish mode re-init after wake.
                                std::thread::sleep(std::time::Duration::from_millis(1200));
                                matches!(recorder::resume_clipping_from_lock(&state), Ok(true))
                            }
                        };
                        if resumed {
                            let _ = app_bg.emit(
                                "shortcut-action",
                                ShortcutEventPayload {
                                    action: "buffer_started".into(),
                                    detail: Some("Resumed after unlock".into()),
                                    error: None,
                                },
                            );
                        }
                    });
                }
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    std::thread::spawn(move || unsafe {
        let class_name = w!("MomentSessionWatcher");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            Default::default(),
            class_name,
            w!("MomentSessionWatcher"),
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        ) else {
            return;
        };
        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = WTSUnRegisterSessionNotification(hwnd);
    });
}

#[cfg(not(target_os = "windows"))]
fn spawn_session_lock_watcher(_app: AppHandle) {}

static APP_QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static MAIN_VIS_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static MAIN_MINIMIZED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static MAIN_WANT_VISIBLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static MAIN_UI_BOOTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static MAIN_RECREATED_FOR_SHOW: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static MAIN_UI_KEEP_ALIVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static MAIN_UI_SNAPSHOT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static PENDING_TRAY_NAV: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static MAIN_WINDOW_BOUNDS: std::sync::Mutex<Option<MainWindowBounds>> =
    std::sync::Mutex::new(None);

#[derive(Debug, Clone, Copy)]
struct MainWindowBounds {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
}

#[derive(Debug, Clone, Serialize)]
struct MainUiBootstrap {
    snapshot: Option<String>,
    pending_nav: Option<String>,
    already_booted: bool,
    show_on_ready: bool,
    should_be_visible: bool,
}

#[tauri::command]
fn save_main_ui_snapshot(snapshot: String) {
    if let Ok(mut g) = MAIN_UI_SNAPSHOT.lock() {
        *g = Some(snapshot);
    }
}

#[tauri::command]
fn get_main_ui_bootstrap() -> MainUiBootstrap {
    let snapshot = MAIN_UI_SNAPSHOT.lock().ok().and_then(|g| g.clone());
    let pending_nav = PENDING_TRAY_NAV.lock().ok().and_then(|mut g| g.take());
    let already_booted = MAIN_UI_BOOTED.swap(true, std::sync::atomic::Ordering::AcqRel);
    let show_on_ready = MAIN_RECREATED_FOR_SHOW.swap(false, std::sync::atomic::Ordering::AcqRel);
    let should_be_visible = MAIN_WANT_VISIBLE.load(std::sync::atomic::Ordering::Acquire);
    MainUiBootstrap {
        snapshot,
        pending_nav,
        already_booted,
        show_on_ready,
        should_be_visible,
    }
}

/// Reliably delivers `main-window-visibility: true` across WebView2's async `TrySuspend -> Resume`
/// thaw window so the UI pops back immediately without ever requiring an Alt-Tab to wake up.
fn notify_main_visible(app: &AppHandle, seq: u64) {
    MAIN_WANT_VISIBLE.store(true, std::sync::atomic::Ordering::Release);
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.emit("main-window-visibility", true);
    }
    let app_retry = app.clone();
    std::thread::spawn(move || {
        for delay_ms in [70u64, 150u64] {
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            if MAIN_VIS_SEQ.load(std::sync::atomic::Ordering::Acquire) != seq
                || !MAIN_WANT_VISIBLE.load(std::sync::atomic::Ordering::Acquire)
            {
                return;
            }
            if let Some(win) = app_retry.get_webview_window("main") {
                let _ = win.emit("main-window-visibility", true);
            }
        }
    });
}

#[tauri::command]
fn set_main_ui_keep_alive(keep_alive: bool) {
    MAIN_UI_KEEP_ALIVE.store(keep_alive, std::sync::atomic::Ordering::Release);
}

#[tauri::command]
fn show_main_window_ready(app: AppHandle) {
    let app_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = app_main.get_webview_window("main") {
            let want_max = MAIN_WINDOW_BOUNDS
                .lock()
                .ok()
                .and_then(|g| *g)
                .map(|b| b.maximized)
                .unwrap_or(false);
            if !win.is_visible().unwrap_or(false) {
                resume_webview(&win);
                let _ = win.show();
                if want_max {
                    let _ = win.maximize();
                }
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }
    });
}

fn configure_main_window(app: &AppHandle, win: &tauri::WebviewWindow) {
    #[cfg(target_os = "windows")]
    {
        let _ = win.with_webview(move |wv| unsafe {
            use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
            use windows_core::Interface;
            if let Ok(core) = wv.controller().CoreWebView2() {
                if let Ok(settings) = core.Settings() {
                    if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
                        let _ = s4.SetIsGeneralAutofillEnabled(false);
                        let _ = s4.SetIsPasswordAutosaveEnabled(false);
                    }
                }
            }
        });
    }
    if let Some(icon) = app.default_window_icon().cloned() {
        let _ = win.set_icon(icon);
    }
}

fn capture_main_window_bounds(win: &tauri::Window) {
    if win.is_minimized().unwrap_or(false) {
        return;
    }
    let maximized = win.is_maximized().unwrap_or(false);
    if let Ok(mut guard) = MAIN_WINDOW_BOUNDS.lock() {
        if maximized {
            if let Some(prev) = *guard {
                *guard = Some(MainWindowBounds {
                    maximized: true,
                    ..prev
                });
            } else {
                *guard = Some(MainWindowBounds {
                    x: 0,
                    y: 0,
                    width: 1340,
                    height: 860,
                    maximized: true,
                });
            }
        } else if let (Ok(pos), Ok(size)) = (win.outer_position(), win.inner_size()) {
            if size.width >= 600 && size.height >= 400 {
                *guard = Some(MainWindowBounds {
                    x: pos.x,
                    y: pos.y,
                    width: size.width,
                    height: size.height,
                    maximized: false,
                });
            }
        }
    }
}

/// Suspends the hidden `main` WebView2 immediately after React unmounts, then completely destroys
/// the `main` WebView2 window after `destroy_after_ms` so all `msedgewebview2.exe` processes exit
/// (0 MB WebView2 RAM) while the native Rust recorder, shortcuts, and tray stay 100% active.
fn schedule_main_tray_unload(app: &AppHandle, destroy_after_ms: u64) {
    MAIN_WANT_VISIBLE.store(false, std::sync::atomic::Ordering::Release);
    let seq = MAIN_VIS_SEQ.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
    let app_bg = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(180));
        if MAIN_VIS_SEQ.load(std::sync::atomic::Ordering::Acquire) != seq {
            return;
        }
        let app_susp = app_bg.clone();
        let _ = app_bg.run_on_main_thread(move || {
            if MAIN_VIS_SEQ.load(std::sync::atomic::Ordering::Acquire) != seq {
                return;
            }
            if let Some(w) = app_susp.get_webview_window("main") {
                if !w.is_visible().unwrap_or(false) {
                    suspend_webview(&w);
                }
            }
        });

        std::thread::sleep(std::time::Duration::from_millis(destroy_after_ms));
        if MAIN_VIS_SEQ.load(std::sync::atomic::Ordering::Acquire) != seq {
            return;
        }
        if MAIN_UI_KEEP_ALIVE.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        if !load_config().setup_completed {
            return;
        }
        let app_destroy = app_bg.clone();
        let _ = app_bg.run_on_main_thread(move || {
            if MAIN_VIS_SEQ.load(std::sync::atomic::Ordering::Acquire) != seq {
                return;
            }
            if MAIN_UI_KEEP_ALIVE.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            if let Some(w) = app_destroy.get_webview_window("main") {
                if !w.is_visible().unwrap_or(false) {
                    let _ = w.destroy();
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(350));
                        trim_process_working_set();
                    });
                }
            }
        });
    });
}

pub(crate) fn show_main_window(app: &AppHandle, tab: Option<&str>) {
    let seq = MAIN_VIS_SEQ.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
    MAIN_MINIMIZED.store(false, std::sync::atomic::Ordering::Release);
    MAIN_WANT_VISIBLE.store(true, std::sync::atomic::Ordering::Release);
    let tab_owned = tab.map(|s| s.to_string());
    let app_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = app_main.get_webview_window("main") {
            resume_webview(&win);
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
            notify_main_visible(&app_main, seq);
            if let Some(ref t) = tab_owned {
                let _ = app_main.emit("tray-navigate", t.as_str());
            }
            return;
        }

        if let Some(t) = tab_owned {
            if let Ok(mut g) = PENDING_TRAY_NAV.lock() {
                *g = Some(t);
            }
        }

        MAIN_RECREATED_FOR_SHOW.store(true, std::sync::atomic::Ordering::Release);
        let saved_bounds = MAIN_WINDOW_BOUNDS.lock().ok().and_then(|g| *g);
        // Show immediately with a dark `#111111` background so Chromium runs JS/React at full
        // foreground speed (hidden WebView2 windows throttle JS & pause requestAnimationFrame)
        // with zero white flash.
        if let Ok(win) = WebviewWindowBuilder::new(
            &app_main,
            "main",
            WebviewUrl::App("index.html".into()),
        )
        .title("Moment")
        .inner_size(1340.0, 860.0)
        .min_inner_size(880.0, 600.0)
        .background_color(tauri::window::Color(17, 17, 17, 255))
        .decorations(false)
        .visible(false)
        .build()
        {
            configure_main_window(&app_main, &win);
            let mut want_max = false;
            if let Some(b) = saved_bounds {
                want_max = b.maximized;
                if b.width >= 600 && b.height >= 400 && !b.maximized {
                    let _ = win.set_size(PhysicalSize::new(b.width, b.height));
                    let _ = win.set_position(PhysicalPosition::new(b.x, b.y));
                } else {
                    let _ = win.center();
                }
            } else {
                let _ = win.center();
            }
            let _ = win.show();
            if want_max {
                let _ = win.maximize();
            }
            let _ = win.set_focus();
            notify_main_visible(&app_main, seq);
        }
    });
}

pub(crate) fn execute_tray_action(app: &AppHandle, action: &str) {
    match action {
        "save-clip" => {
            let app_bg = app.clone();
            std::thread::spawn(move || {
                let state = app_bg.state::<RecorderState>();
                match save_replay_clip_inner(&state, Some(&app_bg)) {
                    Ok(path) => {
                        let file_name = std::path::Path::new(&path)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string());
                        overlay::show_screen_notification(
                            &app_bg,
                            "Replay clip saved",
                            file_name.as_deref(),
                            "success",
                        );
                        let _ = app_bg.emit(
                            "shortcut-action",
                            ShortcutEventPayload {
                                action: "replay_saved".into(),
                                detail: Some(path),
                                error: None,
                            },
                        );
                    }
                    Err(err) => {
                        let (title, detail) =
                            if let Some(d) = err.strip_prefix(config::STORAGE_LIMIT_ERR_PREFIX) {
                                ("Storage limit reached", d)
                            } else {
                                telemetry::report_error("replay.save", &err);
                                ("Failed to save replay", err.as_str())
                            };
                        overlay::show_screen_notification(&app_bg, title, Some(detail), "error");
                        let _ = app_bg.emit(
                            "shortcut-action",
                            ShortcutEventPayload {
                                action: "replay_error".into(),
                                detail: None,
                                error: Some(detail.to_string()),
                            },
                        );
                    }
                }
            });
        }
        "toggle-record" => {
            let app_bg = app.clone();
            std::thread::spawn(move || {
                toggle_record_background(&app_bg);
            });
        }
        "toggle-buffer" => {
            let app_bg = app.clone();
            std::thread::spawn(move || {
                let state = app_bg.state::<RecorderState>();
                let mode = state
                    .inner
                    .lock()
                    .map(|g| g.mode)
                    .unwrap_or(RecorderMode::Idle);
                match mode {
                    RecorderMode::Idle => {
                        let cap = load_capture_settings();
                        let encoder = cap.encoder.unwrap_or_else(|| "h264_mf".to_string());
                        let fps = if cap.fps > 0 { cap.fps } else { 60 };
                        let buf_secs = if cap.buffer_seconds >= 10 {
                            cap.buffer_seconds
                        } else {
                            30
                        };
                        match start_replay_buffer_inner(
                            &state,
                            encoder,
                            fps,
                            cap.resolution,
                            buf_secs,
                            cap.audio_tracks,
                        ) {
                            Ok(_) => {
                                overlay::show_screen_notification(
                                    &app_bg,
                                    "Clipping started",
                                    Some("Listening in the background"),
                                    "default",
                                );
                                let _ = app_bg.emit(
                                    "shortcut-action",
                                    ShortcutEventPayload {
                                        action: "buffer_started".into(),
                                        detail: None,
                                        error: None,
                                    },
                                );
                            }
                            Err(err) => {
                                overlay::show_screen_notification(
                                    &app_bg,
                                    "Clipping failed",
                                    Some(&err),
                                    "error",
                                );
                            }
                        }
                    }
                    RecorderMode::Buffering => {
                        let _ = stop_recording_inner(&state);
                        overlay::show_screen_notification(
                            &app_bg,
                            "Clipping stopped",
                            None,
                            "default",
                        );
                        let _ = app_bg.emit(
                            "shortcut-action",
                            ShortcutEventPayload {
                                action: "buffer_stopped".into(),
                                detail: None,
                                error: None,
                            },
                        );
                    }
                    RecorderMode::Recording => {
                        overlay::show_screen_notification(
                            &app_bg,
                            "Recording in progress",
                            Some("Stop recording first."),
                            "error",
                        );
                    }
                }
            });
        }
        "open-clips" => show_main_window(app, Some("clips")),
        "open-screenshots" => show_main_window(app, Some("screenshots")),
        "open-settings" => show_main_window(app, Some("settings")),
        "take-screenshot" => {
            let app_bg = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(45));
                let _ = screenshots::begin_screenshot_overlay(&app_bg);
            });
        }
        "color-picker" => {
            let app_bg = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(45));
                let _ = screenshots::begin_color_picker_overlay(&app_bg);
            });
        }
        "show" => show_main_window(app, None),
        "quit" => {
            graceful_shutdown(app);
        }
        _ => {}
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .register_uri_scheme_protocol("frozen", |_ctx, req| {
            if req.method() == tauri::http::Method::OPTIONS {
                return tauri::http::Response::builder()
                    .status(204)
                    .header("Access-Control-Allow-Origin", "*")
                    .header("Access-Control-Allow-Methods", "GET, OPTIONS")
                    .body(Vec::new())
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()));
            }
            let path = req.uri().path().trim_start_matches('/');
            let seq = path
                .strip_suffix(".bmp")
                .unwrap_or(path)
                .parse::<u64>()
                .unwrap_or(0);
            if let Some(bytes) = screenshots::get_frozen_bmp_bytes(seq) {
                tauri::http::Response::builder()
                    .status(200)
                    .header("Content-Type", "image/bmp")
                    .header("Access-Control-Allow-Origin", "*")
                    .header("Cache-Control", "no-store")
                    .body(bytes)
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
            } else {
                tauri::http::Response::builder()
                    .status(404)
                    .header("Access-Control-Allow-Origin", "*")
                    .body(Vec::new())
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
            }
        })
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app, None);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(RecorderState::default())
        .setup(|app| {
            sound::ensure_builtin_sounds();
            // Do NOT prewarm secondary WebView2 windows (overlay / screenshot-overlay) at startup:
            // each prewarmed window spawns an extra ~60-120MB Chromium renderer process + GPU buffers.
            // Both create lazily on first use and auto-destroy after idle.
            spawn_session_lock_watcher(app.handle().clone());
            let cfg = load_config();
            if cfg.start_with_windows {
                let _ = apply_windows_autostart(true);
            }
            let _ = register_shortcuts(
                app.handle(),
                &cfg.clip_shortcut,
                &cfg.record_shortcut,
                &cfg.screenshot_shortcut,
                &cfg.color_picker_shortcut,
                &cfg.bookmark_shortcut,
            );

            let mut tray_builder = TrayIconBuilder::with_id("main-tray")
                .tooltip("Moment — Clipping & Instant Replay")
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button,
                        button_state,
                        position,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        match (button, button_state) {
                            (MouseButton::Left, MouseButtonState::Up) => {
                                tray_menu::hide_tray_menu_inner(app, false);
                                show_main_window(app, None);
                            }
                            (MouseButton::Right, MouseButtonState::Down) => {
                                tray_menu::on_tray_right_down(app);
                            }
                            (MouseButton::Right, MouseButtonState::Up) => {
                                tray_menu::on_tray_right_up(
                                    app,
                                    position.x.round() as i32,
                                    position.y.round() as i32,
                                );
                            }
                            _ => {}
                        }
                    }
                });

            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            let _ = tray_builder.build(app)?;

            MAIN_WANT_VISIBLE.store(!cfg.start_minimized, std::sync::atomic::Ordering::Release);
            if let Some(win) = app.get_webview_window("main") {
                configure_main_window(app.handle(), &win);
                let _ = win.center();
                if !cfg.start_minimized {
                    let seq = MAIN_VIS_SEQ.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
                    let _ = win.show();
                    let _ = win.set_focus();
                    notify_main_visible(app.handle(), seq);
                }
            }

            sync_asset_protocol_scope(app.handle());
            std::thread::spawn(|| {
                clips::cleanup_orphan_caches();
            });

            let launched_autostart = std::env::args().any(|a| a == "--autostart");
            if cfg.start_minimized || launched_autostart {
                if cfg.start_minimized {
                    if let Some(win) = app.get_webview_window("main") {
                        if !win.is_visible().unwrap_or(false) {
                            let _ = win.emit("main-window-visibility", false);
                        }
                    }
                    // Suspend quickly and destroy the hidden main WebView2 so starting minimized
                    // leaves zero msedgewebview2.exe processes running in the background.
                    schedule_main_tray_unload(app.handle(), 1500);
                    let app_notify = app.handle().clone();
                    let buf_active = cfg.setup_completed;
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(350));
                        let detail = if buf_active {
                            "Minimized to system tray • Clipping active"
                        } else {
                            "Minimized to system tray"
                        };
                        overlay::show_screen_notification(
                            &app_notify,
                            "Moment started",
                            Some(detail),
                            "default",
                        );
                    });
                }
                if cfg.setup_completed {
                    let app_buf = app.handle().clone();
                    std::thread::spawn(move || {
                        let cap = load_capture_settings();
                        let state = app_buf.state::<RecorderState>();
                        let encoder = cap.encoder.unwrap_or_else(|| "h264_mf".to_string());
                        let fps = if cap.fps > 0 { cap.fps } else { 60 };
                        let buf_secs = if cap.buffer_seconds >= 10 {
                            cap.buffer_seconds
                        } else {
                            30
                        };
                        if let Ok(st) = recorder::ensure_replay_buffer_inner(
                            &state,
                            encoder,
                            fps,
                            cap.resolution,
                            buf_secs,
                            cap.audio_tracks,
                        ) {
                            let _ = app_buf.emit("recorder-status-changed", st);
                        }
                    });
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "tray-menu" {
                match event {
                    WindowEvent::Focused(false) => {
                        tray_menu::on_window_blur(window.app_handle());
                    }
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        tray_menu::hide_tray_menu_inner(window.app_handle(), false);
                    }
                    _ => {}
                }
                return;
            }
            if window.label() == "main" {
                match event {
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let cfg = load_config();
                        if cfg.minimize_to_tray_on_exit {
                            capture_main_window_bounds(window);
                            MAIN_MINIMIZED.store(false, std::sync::atomic::Ordering::Release);
                            MAIN_WANT_VISIBLE.store(false, std::sync::atomic::Ordering::Release);
                            let _ = window.emit("main-window-visibility", false);
                            let _ = window.hide();
                            schedule_main_tray_unload(window.app_handle(), 4000);
                        } else {
                            let seq =
                                MAIN_VIS_SEQ.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
                            MAIN_MINIMIZED.store(false, std::sync::atomic::Ordering::Release);
                            if let Some(w) = window.app_handle().get_webview_window("main") {
                                resume_webview(&w);
                            }
                            let _ = window.show();
                            let _ = window.unminimize();
                            let _ = window.set_focus();
                            notify_main_visible(window.app_handle(), seq);
                            let _ = window.emit("confirm-exit-requested", ());
                        }
                    }
                    WindowEvent::Resized(_) => {
                        if !window.is_visible().unwrap_or(false) {
                            return;
                        }
                        let minimized = window.is_minimized().unwrap_or(false);
                        let was_minimized =
                            MAIN_MINIMIZED.swap(minimized, std::sync::atomic::Ordering::AcqRel);
                        if !was_minimized && minimized {
                            // Unmount the full UI tree and suspend WebView2 while minimized to the
                            // taskbar (keeping the taskbar icon intact & preserving all UI state).
                            MAIN_WANT_VISIBLE.store(false, std::sync::atomic::Ordering::Release);
                            let seq =
                                MAIN_VIS_SEQ.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
                            let _ = window.emit("main-window-visibility", false);
                            let app_h = window.app_handle().clone();
                            std::thread::spawn(move || {
                                std::thread::sleep(std::time::Duration::from_millis(180));
                                if MAIN_VIS_SEQ.load(std::sync::atomic::Ordering::Acquire) != seq {
                                    return;
                                }
                                let app_main = app_h.clone();
                                let _ = app_h.run_on_main_thread(move || {
                                    if MAIN_VIS_SEQ.load(std::sync::atomic::Ordering::Acquire)
                                        != seq
                                    {
                                        return;
                                    }
                                    if let Some(w) = app_main.get_webview_window("main") {
                                        if w.is_minimized().unwrap_or(false) {
                                            suspend_webview(&w);
                                        }
                                    }
                                });
                            });
                        } else if was_minimized && !minimized {
                            let seq =
                                MAIN_VIS_SEQ.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
                            if let Some(w) = window.app_handle().get_webview_window("main") {
                                resume_webview(&w);
                            }
                            notify_main_visible(window.app_handle(), seq);
                        } else if !minimized {
                            capture_main_window_bounds(window);
                        }
                    }
                    WindowEvent::Focused(true) => {
                        if MAIN_MINIMIZED.swap(false, std::sync::atomic::Ordering::AcqRel)
                            || !MAIN_WANT_VISIBLE.load(std::sync::atomic::Ordering::Acquire)
                        {
                            let seq =
                                MAIN_VIS_SEQ.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
                            if let Some(w) = window.app_handle().get_webview_window("main") {
                                resume_webview(&w);
                            }
                            notify_main_visible(window.app_handle(), seq);
                        }
                    }
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            env_check::check_environment,
            env_check::complete_setup,
            env_check::set_custom_ffmpeg_dir,
            env_check::pick_clips_dir,
            env_check::install_ffmpeg_winget,
            env_check::download_ffmpeg,
            env_check::uninstall_dependencies,
            recorder::get_recorder_status,
            recorder::start_recording,
            recorder::stop_recording,
            recorder::restart_recorder,
            recorder::start_replay_buffer,
            recorder::ensure_replay_buffer,
            recorder::save_replay_clip,
            recorder::add_bookmark,
            clips::list_clips,
            clips::prepare_clip_preview,
            clips::delete_clip,
            clips::delete_clips,
            clips::open_clips_folder,
            clips::open_clip_file,
            clips::show_clip_in_files,
            clips::get_clip_details,
            clips::probe_clip_audio_tracks,
            clips::prepare_clip_audio_tracks,
            clips::trim_clip,
            clips::copy_clip_to_clipboard,
            clips::export_clip_for_discord,
            clips::export_clip_as_gif,
            library::get_library_meta,
            library::toggle_favorite,
            library::create_library_folder,
            library::rename_library_folder,
            library::delete_library_folder,
            library::assign_items_to_folder,
            library::set_clip_bookmarks,
            desktop_audio::list_audio_apps,
            desktop_audio::get_detected_game_audio,
            overlay::notify_screen,
            overlay::get_latest_overlay_toast,
            overlay::resize_overlay_window,
            tray_menu::get_tray_menu_state,
            tray_menu::show_tray_menu_ready,
            tray_menu::hide_tray_menu,
            tray_menu::tray_menu_action,
            profile::get_capture_totals,
            screenshots::trigger_screenshot,
            screenshots::trigger_color_picker,
            screenshots::get_frozen_screenshot,
            screenshots::sample_frozen_loupe,
            screenshots::show_screenshot_overlay_ready,
            screenshots::cancel_screenshot_overlay,
            screenshots::pick_color_from_frozen,
            get_screenshot_settings,
            set_screenshot_settings,
            get_color_copy_format,
            set_color_copy_format,
            pick_screenshots_dir,
            get_name_formats,
            set_name_formats,
            get_storage_sense_settings,
            set_storage_sense_settings,
            get_organize_clips_by_game,
            set_organize_clips_by_game,
            clips::get_pending_migrations,
            clips::migrate_clips_storage,
            clips::migrate_screenshots_storage,
            screenshots::save_screenshot_crop,
            screenshots::list_screenshots,
            screenshots::prepare_screenshot_preview,
            screenshots::delete_screenshot,
            screenshots::delete_screenshots,
            screenshots::open_screenshots_folder,
            screenshots::copy_screenshot_to_clipboard,
            screenshots::save_edited_screenshot,
            screenshots::copy_edited_screenshot_to_clipboard,
            get_keybinds,
            set_keybinds,
            get_notifications_enabled,
            set_notifications_enabled,
            get_notification_duration,
            set_notification_duration,
            get_notification_filters,
            set_notification_filters,
            get_startup_settings,
            set_startup_settings,
            exit_app,
            get_clip_sound_settings,
            set_clip_sound,
            set_clip_sound_enabled,
            preview_clip_sound,
            pick_custom_sound_file,
            get_capture_settings,
            save_capture_settings,
            list_hardware_devices,
            reset_factory_settings,
            export_settings_file,
            import_settings_file,
            get_telemetry_enabled,
            set_telemetry_enabled,
            get_auto_check_updates,
            set_auto_check_updates,
            telemetry::report_telemetry_error,
            get_app_info,
            check_for_updates,
            install_update,
            get_pending_whats_new,
            dismiss_whats_new,
            simulate_update,
            uninstall_app,
            open_external_url,
            set_ui_zoom,
            extract_wallpaper_theme,
            list_system_fonts,
            save_main_ui_snapshot,
            get_main_ui_bootstrap,
            set_main_ui_keep_alive,
            show_main_window_ready,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app_handle, event| {
            if let RunEvent::ExitRequested { api, code, .. } = event {
                if code.is_none() && !APP_QUITTING.load(std::sync::atomic::Ordering::Acquire) {
                    api.prevent_exit();
                }
            }
        });
}
