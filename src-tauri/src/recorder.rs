use crate::config::{default_clips_dir, load_config};
use crate::desktop_audio::{GAME_AUDIO_ID, MIC_AUDIO_ID, PcmAudioStream};
use crate::env_check::locate_binary;
use crate::mf_recorder::{
    CompletedSegment, EncodeQuality, NativeRecorderHandle, OutputTarget, VideoCodec,
    write_audio_wav_tracks,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::Manager;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub const DESKTOP_AUDIO_ID: &str = "__desktop__";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioTrackInput {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecorderMode {
    Idle,
    Recording,
    Buffering,
}

pub struct RecorderInner {
    pub mode: RecorderMode,
    pub native: Option<NativeRecorderHandle>,
    pub audio_track_labels: Vec<String>,
    pub current_output: Option<PathBuf>,
    pub buffer_dir: PathBuf,
    pub buffer_seconds: u32,
    pub encoder: String,
    pub fps: u32,
    pub started_at: Option<u64>,
    pub last_clipped_seq: u64,
    pub last_error: Option<String>,
    pub active_buffer_params: Option<(String, u32, Option<u32>, u32, Vec<AudioTrackInput>)>,
    pub paused_buffer: Option<(String, u32, Option<u32>, u32, Vec<AudioTrackInput>)>,
    pub paused_for_lock: Option<(String, u32, Option<u32>, u32, Vec<AudioTrackInput>)>,
    pub bookmarks: Vec<f64>,
    pub current_recording_game: Option<String>,
}

pub struct RecorderState {
    pub inner: Mutex<RecorderInner>,
    pub clip_save_lock: Mutex<()>,
    pub lifecycle_lock: Mutex<()>,
}

impl Default for RecorderState {
    fn default() -> Self {
        Self {
            inner: Mutex::new(RecorderInner {
                mode: RecorderMode::Idle,
                native: None,
                audio_track_labels: Vec::new(),
                current_output: None,
                buffer_dir: std::env::temp_dir().join("moment_replay_buffer"),
                buffer_seconds: 30,
                encoder: "mf_hw".to_string(),
                fps: 60,
                started_at: None,
                last_clipped_seq: 0,
                last_error: None,
                active_buffer_params: None,
                paused_buffer: None,
                paused_for_lock: None,
                bookmarks: Vec::new(),
                current_recording_game: None,
            }),
            clip_save_lock: Mutex::new(()),
            lifecycle_lock: Mutex::new(()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RecorderStatus {
    pub mode: RecorderMode,
    pub elapsed_seconds: u64,
    pub buffer_seconds: u32,
    pub encoder: String,
    pub fps: u32,
    pub current_output: Option<String>,
    pub last_error: Option<String>,
    pub buffer_paused_for_recording: bool,
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn clips_dir() -> PathBuf {
    let cfg = load_config();
    let dir = cfg
        .clips_dir
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(default_clips_dir);
    let _ = fs::create_dir_all(&dir);
    dir
}

fn resolve_ffmpeg() -> Result<PathBuf, String> {
    let cfg = load_config();
    locate_binary("ffmpeg", cfg.custom_ffmpeg_dir.as_deref()).ok_or_else(|| {
        "Clip processing tools not found (needed to save instant replay).".to_string()
    })
}

fn build_audio_streams(
    tracks: &[AudioTrackInput],
    output_device: Option<&str>,
    mic_device: Option<&str>,
) -> Result<(Vec<PcmAudioStream>, Vec<String>), String> {
    let mut streams = Vec::new();
    let mut labels = Vec::new();

    for track in tracks {
        let id = track.id.trim();
        if id.is_empty() {
            continue;
        }
        if id == DESKTOP_AUDIO_ID {
            let s = PcmAudioStream::start_system_device(output_device)?;
            streams.push(s);
            labels.push(track.label.clone());
        } else if id == GAME_AUDIO_ID {
            let s = PcmAudioStream::start_game_auto();
            streams.push(s);
            labels.push(track.label.clone());
        } else if id == MIC_AUDIO_ID {
            if let Ok(s) = PcmAudioStream::start_mic(mic_device) {
                streams.push(s);
                labels.push(track.label.clone());
            }
        } else if let Some(dev_name) = id
            .strip_prefix("mic:")
            .or_else(|| id.strip_prefix("dshow:"))
        {
            if let Ok(s) = PcmAudioStream::start_mic(Some(dev_name)) {
                streams.push(s);
                labels.push(track.label.clone());
            }
        } else if let Some(proc_name) = id.strip_prefix("app:") {
            let s = PcmAudioStream::start_process_auto(proc_name);
            streams.push(s);
            labels.push(track.label.clone());
        }
    }

    Ok((streams, labels))
}

fn refresh_native_state(inner: &mut RecorderInner) {
    if let Some(ref handle) = inner.native {
        if let Ok(guard) = handle.last_error.lock() {
            if let Some(ref err) = *guard {
                inner.last_error = Some(err.clone());
            }
        }
    }
}

fn build_status(inner: &RecorderInner) -> RecorderStatus {
    let elapsed_seconds = inner
        .started_at
        .map(|s| now_epoch().saturating_sub(s))
        .unwrap_or(0);
    RecorderStatus {
        mode: inner.mode,
        elapsed_seconds,
        buffer_seconds: inner.buffer_seconds,
        encoder: inner.encoder.clone(),
        fps: inner.fps,
        current_output: inner
            .current_output
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
        last_error: inner.last_error.clone(),
        buffer_paused_for_recording: inner.paused_buffer.is_some(),
    }
}

#[tauri::command]
pub fn get_recorder_status(state: tauri::State<RecorderState>) -> RecorderStatus {
    let mut inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    refresh_native_state(&mut inner);
    build_status(&inner)
}

#[tauri::command]
pub fn start_recording(
    state: tauri::State<RecorderState>,
    encoder: String,
    fps: u32,
    resolution: Option<u32>,
    audio_tracks: Vec<AudioTrackInput>,
) -> Result<RecorderStatus, String> {
    start_recording_inner(&state, encoder, fps, resolution, audio_tracks)
}

pub fn start_recording_inner(
    state: &RecorderState,
    encoder: String,
    fps: u32,
    resolution: Option<u32>,
    audio_tracks: Vec<AudioTrackInput>,
) -> Result<RecorderStatus, String> {
    let mut inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    refresh_native_state(&mut inner);

    if inner.mode == RecorderMode::Recording {
        return Err("Recorder is already active. Stop it before starting a new recording.".into());
    }

    crate::config::check_clips_storage_limit()?;

    // Snapshot the active game immediately when the clip key is pressed so the
    // clip gets tagged with the game even if it closes while FFmpeg muxes.
    let detected_game = crate::desktop_audio::detect_active_game();
    if let Some((_, ref friendly, pid)) = detected_game {
        let _ = crate::desktop_audio::ensure_game_icon_for_pid(friendly, pid);
    }

    let paused_buffer_cfg = if inner.mode == RecorderMode::Buffering {
        if let Some(mut handle) = inner.native.take() {
            handle.stop();
        }
        inner.mode = RecorderMode::Idle;
        inner.started_at = None;
        inner.last_clipped_seq = 0;
        Some(inner.active_buffer_params.take().unwrap_or_else(|| {
            let cap = crate::config::load_capture_settings();
            (
                cap.encoder.unwrap_or_else(|| inner.encoder.clone()),
                if cap.fps > 0 { cap.fps } else { inner.fps },
                cap.resolution,
                inner.buffer_seconds,
                cap.audio_tracks,
            )
        }))
    } else {
        None
    };

    let cfg = crate::config::load_config();
    let detected_game = crate::desktop_audio::detect_active_game();
    if let Some((_, ref friendly, pid)) = detected_game {
        let _ = crate::desktop_audio::ensure_game_icon_for_pid(friendly, pid);
    }
    let out_dir = crate::config::resolve_clip_output_dir(
        &clips_dir(),
        detected_game.as_ref().map(|(_, friendly, _)| friendly.as_str()),
        cfg.organize_clips_by_game,
    );
    let out_path = crate::config::unique_formatted_path(
        &out_dir,
        &cfg.recording_name_format,
        "Recording_{date}_{time}",
        "mp4",
    );

    let dev_cfg = crate::config::load_capture_settings();
    let quality = EncodeQuality::from_settings(
        &dev_cfg.video_quality,
        dev_cfg.custom_bitrate_mbps,
        dev_cfg.audio_bitrate_kbps,
    );
    let (streams, track_labels) = build_audio_streams(
        &audio_tracks,
        dev_cfg.output_device.as_deref(),
        dev_cfg.mic_device.as_deref(),
    )?;
    let codec = VideoCodec::from_encoder_id(&encoder);
    let handle = NativeRecorderHandle::start(
        OutputTarget::SingleFile(out_path.clone()),
        fps,
        resolution,
        &dev_cfg.capture_framing,
        codec,
        quality,
        streams,
        dev_cfg.monitor_index,
        dev_cfg.gpu_index,
    )?;

    inner.native = Some(handle);
    inner.audio_track_labels = track_labels;
    inner.mode = RecorderMode::Recording;
    inner.current_output = Some(out_path);
    inner.encoder = encoder;
    inner.fps = fps;
    inner.started_at = Some(now_epoch());
    inner.last_error = None;
    inner.paused_buffer = paused_buffer_cfg;
    inner.bookmarks.clear();
    inner.current_recording_game = detected_game.map(|(_, friendly, _)| friendly);

    Ok(build_status(&inner))
}

#[tauri::command]
pub fn stop_recording(state: tauri::State<RecorderState>) -> Result<RecorderStatus, String> {
    stop_recording_inner(&state)
}

#[tauri::command]
pub async fn restart_recorder(app: tauri::AppHandle) -> Result<RecorderStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<RecorderState>();
        let _life = state
            .lifecycle_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (prev_mode, prev_paused) = {
            let mut inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
            let mode = inner.mode;
            let paused = inner.paused_buffer.take();
            if let Some(mut handle) = inner.native.take() {
                handle.stop();
            }
            inner.mode = RecorderMode::Idle;
            inner.started_at = None;
            inner.last_clipped_seq = 0;
            inner.last_error = None;
            inner.active_buffer_params = None;
            (mode, paused)
        };

        let cap = crate::config::load_capture_settings();
        let encoder = cap.encoder.unwrap_or_else(|| "h264_mf".to_string());
        let fps = if cap.fps > 0 { cap.fps } else { 60 };
        let buf_secs = if cap.buffer_seconds >= 10 {
            cap.buffer_seconds
        } else {
            30
        };

        match prev_mode {
            RecorderMode::Recording => {
                let st =
                    start_recording_inner(&state, encoder, fps, cap.resolution, cap.audio_tracks)?;
                if let Some(paused) = prev_paused {
                    let mut inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
                    inner.paused_buffer = Some(paused);
                    return Ok(build_status(&inner));
                }
                Ok(st)
            }
            RecorderMode::Buffering | RecorderMode::Idle => start_replay_buffer_inner(
                &state,
                encoder,
                fps,
                cap.resolution,
                buf_secs,
                cap.audio_tracks,
            ),
        }
    })
    .await
    .map_err(|e| format!("Restart recorder task failed: {e}"))?
}

pub fn pause_clipping_for_lock(state: &RecorderState) -> bool {
    let mut inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    if inner.mode != RecorderMode::Buffering {
        return false;
    }
    if let Some(mut handle) = inner.native.take() {
        handle.stop();
    }
    inner.mode = RecorderMode::Idle;
    inner.started_at = None;
    inner.last_clipped_seq = 0;
    let params = inner.active_buffer_params.take().unwrap_or_else(|| {
        let cap = crate::config::load_capture_settings();
        (
            cap.encoder.unwrap_or_else(|| inner.encoder.clone()),
            if cap.fps > 0 { cap.fps } else { inner.fps },
            cap.resolution,
            inner.buffer_seconds,
            cap.audio_tracks,
        )
    });
    inner.paused_for_lock = Some(params);
    true
}

pub fn resume_clipping_from_lock(state: &RecorderState) -> Result<bool, String> {
    let resume_cfg = {
        let mut inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.mode != RecorderMode::Idle {
            inner.paused_for_lock = None;
            return Ok(false);
        }
        inner.paused_for_lock.take()
    };
    if let Some((enc, fps, res, buf_secs, tracks)) = resume_cfg {
        start_replay_buffer_inner(state, enc, fps, res, buf_secs, tracks)?;
        return Ok(true);
    }
    Ok(false)
}

pub fn add_bookmark_inner(state: &RecorderState) -> Result<f64, String> {
    let mut inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    if inner.mode == RecorderMode::Idle {
        return Err("Start clipping or recording first to drop a bookmark.".into());
    }
    let Some(native) = inner.native.as_ref() else {
        return Err("No active capture session.".into());
    };
    let secs = (native.video_time_ms.load(Ordering::Acquire) as f64) / 1000.0;
    let rounded = (secs * 100.0).round() / 100.0;
    if inner
        .bookmarks
        .last()
        .map(|&prev| (rounded - prev).abs() >= 0.25)
        .unwrap_or(true)
    {
        inner.bookmarks.push(rounded);
        if inner.mode == RecorderMode::Buffering {
            let cutoff = (rounded - 600.0).max(0.0);
            inner.bookmarks.retain(|&t| t >= cutoff);
        }
        if inner.bookmarks.len() > 500 {
            let drop_n = inner.bookmarks.len() - 500;
            inner.bookmarks.drain(..drop_n);
        }
    }
    Ok(rounded)
}

#[tauri::command]
pub fn add_bookmark(state: tauri::State<RecorderState>) -> Result<f64, String> {
    add_bookmark_inner(&state)
}

pub type PendingBufferResume = (String, u32, Option<u32>, u32, Vec<AudioTrackInput>);

/// Stops an active recording and returns any paused replay-buffer parameters so callers can
/// immediately notify the user before resuming the replay buffer asynchronously.
pub fn stop_recording_detach_resume(
    state: &RecorderState,
) -> Result<(RecorderStatus, Option<PendingBufferResume>), String> {
    let (resume_cfg, saved_rec_bookmarks) = {
        let mut inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        let was_recording = inner.mode == RecorderMode::Recording;
        let saved_out = if was_recording {
            inner.current_output.clone()
        } else {
            None
        };
        let saved_bms = if was_recording {
            std::mem::take(&mut inner.bookmarks)
        } else {
            inner.bookmarks.clear();
            Vec::new()
        };
        let saved_game = if was_recording {
            inner.current_recording_game.take()
        } else {
            inner.current_recording_game = None;
            None
        };
        let saved_labels = if was_recording {
            inner.audio_track_labels.clone()
        } else {
            Vec::new()
        };
        let mut saved_had_audio: Vec<bool> = Vec::new();
        if let Some(mut handle) = inner.native.take() {
            handle.stop();
            if was_recording {
                if let Ok(guard) = handle.single_track_had_audio.lock() {
                    saved_had_audio = guard.clone();
                }
            }
            if let Ok(guard) = handle.last_error.lock() {
                if let Some(ref err) = *guard {
                    inner.last_error = Some(err.clone());
                }
            }
        }
        inner.mode = RecorderMode::Idle;
        inner.started_at = None;
        inner.last_clipped_seq = 0;
        let resume = if was_recording {
            inner.paused_buffer.take()
        } else {
            inner.active_buffer_params = None;
            inner.paused_buffer = None;
            None
        };
        (
            resume,
            saved_out.map(|p| (p, saved_bms, saved_game, saved_labels, saved_had_audio)),
        )
    };

    if let Some((path, bms, saved_game, saved_labels, saved_had_audio)) = saved_rec_bookmarks {
        if path.is_file() {
            // Losslessly drop 0-audio tracks (e.g. closed/silent apps) and tag surviving tracks
            // with MomentAudio_<App> names, +faststart, and enabled dispositions for DaVinci Resolve.
            tag_recording_audio_tracks(&path, &saved_labels, &saved_had_audio);
            let path_str = path.to_string_lossy().to_string();
            crate::profile::record_clip_captured();
            if !bms.is_empty() {
                let _ = crate::library::set_clip_bookmarks_inner(&path_str, bms);
            }
            let game_name = saved_game.or_else(|| {
                crate::desktop_audio::detect_active_game().map(|(_, friendly, pid)| {
                    let _ = crate::desktop_audio::ensure_game_icon_for_pid(&friendly, pid);
                    friendly
                })
            });
            if let Some(game) = game_name {
                let _ = crate::library::set_clip_game_inner(&path_str, &game);
            }
        }
    }

    let inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    Ok((build_status(&inner), resume_cfg))
}

fn tag_recording_audio_tracks(
    path: &std::path::Path,
    raw_labels: &[String],
    had_audio: &[bool],
) {
    if raw_labels.is_empty() {
        return;
    }
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    if meta.len() == 0 || meta.len() > 1_500_000_000 {
        return;
    }
    let Ok(ffmpeg) = resolve_ffmpeg() else {
        return;
    };
    let Some(parent) = path.parent() else {
        return;
    };
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("recording.mp4");
    let tmp = parent.join(format!(".tmp_tag_{file_name}"));

    // Keep only tracks that detected non-silent audio during the recording (drop closed/silent apps).
    let active_tracks: Vec<(usize, &String)> = raw_labels
        .iter()
        .enumerate()
        .filter(|(idx, _)| had_audio.get(*idx).copied().unwrap_or(true))
        .collect();

    let mut args = vec![
        "-y".to_string(),
        "-v".to_string(),
        "error".to_string(),
        "-i".to_string(),
        path.to_string_lossy().to_string(),
        "-map".to_string(),
        "0:v".to_string(),
    ];
    for (orig_idx, _) in &active_tracks {
        args.push("-map".to_string());
        args.push(format!("0:a:{orig_idx}"));
    }
    args.extend([
        "-c".to_string(),
        "copy".to_string(),
        "-movflags".to_string(),
        "+faststart+use_metadata_tags".to_string(),
    ]);
    for (out_idx, (_, raw)) in active_tracks.iter().enumerate() {
        let formatted = crate::desktop_audio::format_moment_audio_track_name(raw);
        args.extend([
            format!("-disposition:a:{out_idx}"),
            "default".to_string(),
            format!("-metadata:s:a:{out_idx}"),
            format!("title={formatted}"),
            format!("-metadata:s:a:{out_idx}"),
            format!("handler_name={formatted}"),
        ]);
    }
    args.push(tmp.to_string_lossy().to_string());

    let mut cmd = Command::new(&ffmpeg);
    cmd.args(&args);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    if let Ok(out) = cmd.output() {
        if out.status.success()
            && fs::metadata(&tmp).map(|m| m.len() > 0).unwrap_or(false)
        {
            if fs::rename(&tmp, path).is_err() {
                let _ = fs::remove_file(&tmp);
            }
            return;
        }
    }
    let _ = fs::remove_file(&tmp);
}

pub fn stop_recording_inner(state: &RecorderState) -> Result<RecorderStatus, String> {
    let (st, resume_cfg) = stop_recording_detach_resume(state)?;
    if let Some((enc, fps, res, buf_secs, tracks)) = resume_cfg {
        return start_replay_buffer_inner(state, enc, fps, res, buf_secs, tracks);
    }
    Ok(st)
}

#[tauri::command]
pub fn start_replay_buffer(
    state: tauri::State<RecorderState>,
    encoder: String,
    fps: u32,
    resolution: Option<u32>,
    buffer_seconds: u32,
    audio_tracks: Vec<AudioTrackInput>,
) -> Result<RecorderStatus, String> {
    let _life = state
        .lifecycle_lock
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    start_replay_buffer_inner(
        &state,
        encoder,
        fps,
        resolution,
        buffer_seconds,
        audio_tracks,
    )
}

/// Idempotently start the replay buffer if idle, returning the active status without error
/// if already buffering or recording (eliminates startup races between backend setup and UI mount).
pub fn ensure_replay_buffer_inner(
    state: &RecorderState,
    encoder: String,
    fps: u32,
    resolution: Option<u32>,
    buffer_seconds: u32,
    audio_tracks: Vec<AudioTrackInput>,
) -> Result<RecorderStatus, String> {
    let _life = state
        .lifecycle_lock
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    {
        let mut inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        refresh_native_state(&mut inner);
        if inner.mode != RecorderMode::Idle {
            return Ok(build_status(&inner));
        }
    }
    start_replay_buffer_inner(
        state,
        encoder,
        fps,
        resolution,
        buffer_seconds,
        audio_tracks,
    )
}

#[tauri::command]
pub async fn ensure_replay_buffer(
    app: tauri::AppHandle,
    encoder: String,
    fps: u32,
    resolution: Option<u32>,
    buffer_seconds: u32,
    audio_tracks: Vec<AudioTrackInput>,
) -> Result<RecorderStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<RecorderState>();
        ensure_replay_buffer_inner(
            &state,
            encoder,
            fps,
            resolution,
            buffer_seconds,
            audio_tracks,
        )
    })
    .await
    .map_err(|e| format!("Auto-start replay buffer task failed: {e}"))?
}

/// Persist updated video/audio capture settings and atomically restart the replay buffer
/// if it is currently active (never interrupting an active manual recording).
pub fn apply_capture_settings_inner(
    state: &RecorderState,
    settings: &crate::config::CaptureSettings,
) -> Result<(RecorderStatus, bool, bool), String> {
    let _life = state
        .lifecycle_lock
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::config::save_capture_settings_to_disk(settings)?;

    let encoder = settings
        .encoder
        .clone()
        .unwrap_or_else(|| "h264_mf".to_string());
    let fps = if settings.fps > 0 { settings.fps } else { 60 };
    let buf_secs = if settings.buffer_seconds >= 10 {
        settings.buffer_seconds
    } else {
        30
    };
    let resolution = settings.resolution;
    let audio_tracks = settings.audio_tracks.clone();

    let mode = {
        let mut inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        refresh_native_state(&mut inner);
        match inner.mode {
            RecorderMode::Buffering => {
                if let Some(mut handle) = inner.native.take() {
                    handle.stop();
                }
                inner.mode = RecorderMode::Idle;
                inner.started_at = None;
                inner.last_clipped_seq = 0;
                inner.last_error = None;
                inner.active_buffer_params = None;
                RecorderMode::Buffering
            }
            RecorderMode::Recording => {
                // Keep the active manual recording uninterrupted, and apply the new
                // settings automatically when the replay buffer resumes after stop.
                if inner.paused_buffer.is_some() {
                    inner.paused_buffer = Some((
                        encoder.clone(),
                        fps,
                        resolution,
                        buf_secs,
                        audio_tracks.clone(),
                    ));
                }
                return Ok((build_status(&inner), false, true));
            }
            RecorderMode::Idle => {
                return Ok((build_status(&inner), false, false));
            }
        }
    };

    debug_assert_eq!(mode, RecorderMode::Buffering);
    let status =
        start_replay_buffer_inner(state, encoder, fps, resolution, buf_secs, audio_tracks)?;
    Ok((status, true, false))
}

pub fn start_replay_buffer_inner(
    state: &RecorderState,
    encoder: String,
    fps: u32,
    resolution: Option<u32>,
    buffer_seconds: u32,
    audio_tracks: Vec<AudioTrackInput>,
) -> Result<RecorderStatus, String> {
    let mut inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
    refresh_native_state(&mut inner);

    if inner.mode != RecorderMode::Idle {
        return Err("Recorder is already active.".into());
    }

    let buf_dir = inner.buffer_dir.clone();
    let _ = fs::remove_dir_all(&buf_dir);
    fs::create_dir_all(&buf_dir).map_err(|e| format!("Failed to create buffer dir: {e}"))?;

    let clamped_secs = buffer_seconds.clamp(10, 300);
    // Use 1s segments up to 90s for near-exact clip durations without P-frame seek stalls.
    let seg_time: u32 = if clamped_secs <= 90 {
        1
    } else if clamped_secs <= 180 {
        2
    } else {
        3
    };
    let wrap_count = ((clamped_secs as usize) / (seg_time as usize)) + 8;

    let dev_cfg = crate::config::load_capture_settings();
    let quality = EncodeQuality::from_settings(
        &dev_cfg.video_quality,
        dev_cfg.custom_bitrate_mbps,
        dev_cfg.audio_bitrate_kbps,
    );
    let (streams, track_labels) = build_audio_streams(
        &audio_tracks,
        dev_cfg.output_device.as_deref(),
        dev_cfg.mic_device.as_deref(),
    )?;
    let codec = VideoCodec::from_encoder_id(&encoder);
    let handle = NativeRecorderHandle::start(
        OutputTarget::SegmentRing {
            dir: buf_dir,
            segment_seconds: seg_time,
            wrap_count,
        },
        fps,
        resolution,
        &dev_cfg.capture_framing,
        codec,
        quality,
        streams,
        dev_cfg.monitor_index,
        dev_cfg.gpu_index,
    )?;

    inner.native = Some(handle);
    inner.audio_track_labels = track_labels;
    inner.mode = RecorderMode::Buffering;
    inner.current_output = None;
    inner.buffer_seconds = clamped_secs;
    inner.encoder = encoder.clone();
    inner.fps = fps;
    inner.started_at = Some(now_epoch());
    inner.last_clipped_seq = 0;
    inner.last_error = None;
    inner.active_buffer_params = Some((encoder, fps, resolution, clamped_secs, audio_tracks));
    inner.paused_buffer = None;
    inner.paused_for_lock = None;
    inner.bookmarks.clear();

    Ok(build_status(&inner))
}

fn unique_replay_path(detected_game: Option<&str>) -> PathBuf {
    let cfg = crate::config::load_config();
    let dir = crate::config::resolve_clip_output_dir(
        &clips_dir(),
        detected_game,
        cfg.organize_clips_by_game,
    );
    crate::config::unique_formatted_path(&dir, &cfg.clip_name_format, "Moment_{date}_{time}", "mp4")
}

#[tauri::command]
pub async fn save_replay_clip(app: tauri::AppHandle) -> Result<String, String> {
    let app_clone = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let state = app_clone.state::<RecorderState>();
        save_replay_clip_inner(&state, None)
    })
    .await
    .map_err(|e| format!("Replay save task failed: {e}"))?;
    if let Err(ref err) = res {
        if let Some(detail) = err.strip_prefix(crate::config::STORAGE_LIMIT_ERR_PREFIX) {
            crate::overlay::show_screen_notification(
                &app,
                "Storage limit reached",
                Some(detail),
                "error",
            );
        }
    }
    res
}

pub fn save_replay_clip_inner(
    state: &RecorderState,
    app: Option<&tauri::AppHandle>,
) -> Result<String, String> {
    let save_guard = state
        .clip_save_lock
        .lock()
        .map_err(|_| "Clip save lock poisoned".to_string())?;

    crate::config::check_clips_storage_limit()?;

    // Snapshot the active game immediately when the clip key is pressed so the
    // clip gets tagged with the game even if it closes while FFmpeg muxes.
    let detected_game = crate::desktop_audio::detect_active_game();
    if let Some((_, ref friendly, pid)) = detected_game {
        let _ = crate::desktop_audio::ensure_game_icon_for_pid(friendly, pid);
    }

    let (buf_dir, track_labels, last_clipped_seq, buffer_seconds, _fps, handles) = {
        let mut inner = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        refresh_native_state(&mut inner);
        if inner.mode != RecorderMode::Buffering {
            return Err("Clipping is not active.".into());
        }
        let h = inner
            .native
            .as_ref()
            .map(|n| {
                (
                    Arc::clone(&n.rotate_now),
                    Arc::clone(&n.active_seg_seq),
                    Arc::clone(&n.current_seg_frames),
                    Arc::clone(&n.completed_segments),
                    Arc::clone(&n.audio_rings),
                )
            })
            .ok_or_else(|| "Replay recorder handle missing.".to_string())?;
        (
            inner.buffer_dir.clone(),
            inner.audio_track_labels.clone(),
            inner.last_clipped_seq,
            inner.buffer_seconds,
            inner.fps,
            h,
        )
    };

    let (rotate_now, active_seg_seq, current_seg_frames, completed_segments, audio_rings) = handles;

    // Wait briefly until the recorder has advanced past `last_clipped_seq` and
    // captured at least 2 frames into the active segment (exits immediately in
    // normal use, or in ~16-33ms on rapid back-to-back clips) so Finalize() never
    // runs on an empty segment.
    let frame_deadline = Instant::now() + Duration::from_millis(600);
    while Instant::now() < frame_deadline {
        let cur_seq = active_seg_seq.load(Ordering::Acquire);
        let cur_frames = current_seg_frames.load(Ordering::Acquire);
        if cur_seq > last_clipped_seq && cur_frames >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }

    // Trigger rotation IMMEDIATELY, fire instant audio/visual feedback, and resolve FFmpeg in
    // parallel while IMFSinkWriter::Finalize() seals the tail segment.
    let target_seq = active_seg_seq.load(Ordering::Acquire);
    let has_new_active =
        target_seq > last_clipped_seq && current_seg_frames.load(Ordering::Acquire) >= 1;
    if has_new_active {
        rotate_now.store(true, Ordering::Release);
    }

    crate::sound::play_configured_clip_sound();
    if let Some(app_handle) = app {
        crate::overlay::show_screen_notification(
            app_handle,
            "Saving replay...",
            Some("Clipping your instant replay"),
            "default",
        );
    }

    let ffmpeg = resolve_ffmpeg()?;

    if has_new_active {
        let fin_deadline = Instant::now() + Duration::from_millis(2500);
        while Instant::now() < fin_deadline {
            let ready = completed_segments
                .lock()
                .map(|q| q.iter().any(|s| s.seq >= target_seq))
                .unwrap_or(false);
            if ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    let eligible: Vec<CompletedSegment> = {
        let q: std::sync::MutexGuard<'_, VecDeque<CompletedSegment>> = completed_segments
            .lock()
            .map_err(|_| "Segment queue poisoned".to_string())?;
        q.iter()
            .filter(|s| s.seq <= target_seq && s.seq > last_clipped_seq && s.path.is_file())
            .cloned()
            .collect()
    };

    if eligible.is_empty() {
        return Err(
            "No new footage since your last clip yet — wait a second and try again.".into(),
        );
    }

    // Select trailing segments backwards matching target_secs (rounded cleanly to exact 30s, never 31s!)
    let mut chosen_rev: Vec<CompletedSegment> = Vec::new();
    let mut acc_secs = 0.0f64;
    let target_secs = buffer_seconds as f64;
    for seg in eligible.iter().rev() {
        let seg_len = (seg.end_secs - seg.start_secs).max(0.0);
        let new_acc = acc_secs + seg_len;
        if !chosen_rev.is_empty()
            && acc_secs >= target_secs - 0.50
            && (new_acc >= target_secs + 0.48
                || (new_acc - target_secs).abs() >= (target_secs - acc_secs).abs())
        {
            break;
        }
        chosen_rev.push(seg.clone());
        acc_secs = new_acc;
    }
    chosen_rev.reverse();

    let clip_start_secs = chosen_rev.first().map(|s| s.start_secs).unwrap_or(0.0);
    let clip_end_secs = chosen_rev
        .last()
        .map(|s| s.end_secs)
        .unwrap_or(clip_start_secs);
    let newest_included_seq = chosen_rev.last().map(|s| s.seq).unwrap_or(target_seq);

    // Commit last_clipped_seq immediately BEFORE FFmpeg muxing so a second clip can never
    // overlap this one, and release clip_save_lock so back-to-back clips don't stall on FFmpeg.
    let clip_bookmarks: Vec<f64> = if let Ok(mut inner) = state.inner.lock() {
        if newest_included_seq > inner.last_clipped_seq {
            inner.last_clipped_seq = newest_included_seq;
        }
        inner
            .bookmarks
            .iter()
            .copied()
            .filter(|&t| t >= clip_start_secs && t <= clip_end_secs)
            .map(|t| (t - clip_start_secs).max(0.0))
            .collect()
    } else {
        Vec::new()
    };

    let concat_list = buf_dir.join(format!("concat_{target_seq}.txt"));
    let mut content = String::new();
    for seg in &chosen_rev {
        let escaped = seg
            .path
            .to_string_lossy()
            .replace('\\', "/")
            .replace('\'', "'\\''");
        content.push_str(&format!("file '{escaped}'\n"));
    }
    fs::write(&concat_list, content).map_err(|e| format!("Failed to write concat list: {e}"))?;

    // Extract unbroken continuous WAV tracks strictly for tracks with actual audio in [clip_start_secs, clip_end_secs]
    let wav_prefix = format!("aud_{target_seq}");
    let active_wavs = write_audio_wav_tracks(
        &audio_rings,
        clip_start_secs,
        clip_end_secs,
        &buf_dir,
        &wav_prefix,
    )?;

    // Tail segment is sealed and audio is extracted — release lock so back-to-back clips can proceed.
    drop(save_guard);

    let out_path = unique_replay_path(
        detected_game
            .as_ref()
            .map(|(_, friendly, _)| friendly.as_str()),
    );

    let mut args = vec![
        "-y".to_string(),
        "-f".to_string(),
        "concat".to_string(),
        "-safe".to_string(),
        "0".to_string(),
        "-i".to_string(),
        concat_list.to_string_lossy().to_string(),
    ];
    for (_, wp) in &active_wavs {
        args.push("-i".to_string());
        args.push(wp.to_string_lossy().to_string());
    }
    args.push("-map".to_string());
    args.push("0:v".to_string());

    let mut out_labels: Vec<String> = Vec::new();
    if active_wavs.len() > 1 {
        // Put a combined mix on stream 0 so external players (Windows Media Player, Discord, browsers)
        // hear all tracks together, while keeping separated tracks on streams 1..N for the editor.
        let mut fc = String::new();
        for idx in 0..active_wavs.len() {
            fc.push_str(&format!("[{}:a]", idx + 1));
        }
        fc.push_str(&format!(
            "amix=inputs={}:duration=longest:dropout_transition=0:normalize=0,alimiter=limit=0.98[amix]",
            active_wavs.len()
        ));
        args.push("-filter_complex".to_string());
        args.push(fc);
        args.push("-map".to_string());
        args.push("[amix]".to_string());
        out_labels.push("All Audio".to_string());
        for (slot_idx, (orig_idx, _)) in active_wavs.iter().enumerate() {
            args.push("-map".to_string());
            args.push(format!("{}:a", slot_idx + 1));
            out_labels.push(
                track_labels
                    .get(*orig_idx)
                    .cloned()
                    .unwrap_or_else(|| format!("Audio {}", orig_idx + 1)),
            );
        }
    } else if let Some((orig_idx, _)) = active_wavs.first() {
        args.push("-map".to_string());
        args.push("1:a".to_string());
        out_labels.push(
            track_labels
                .get(*orig_idx)
                .cloned()
                .unwrap_or_else(|| format!("Audio {}", orig_idx + 1)),
        );
    }

    args.extend(["-c:v".to_string(), "copy".to_string()]);
    if !out_labels.is_empty() {
        let cap_cfg = crate::config::load_capture_settings();
        let audio_kbps = match cap_cfg.audio_bitrate_kbps {
            128 | 192 | 256 | 320 => cap_cfg.audio_bitrate_kbps,
            _ => 192,
        };
        args.extend([
            "-c:a".to_string(),
            "aac".to_string(),
            "-ar".to_string(),
            "48000".to_string(),
            "-ac".to_string(),
            "2".to_string(),
            "-b:a".to_string(),
            format!("{audio_kbps}k"),
            "-shortest".to_string(),
        ]);
    }
    args.extend([
        "-movflags".to_string(),
        "+faststart+use_metadata_tags".to_string(),
    ]);
    for (idx, label) in out_labels.iter().enumerate() {
        let formatted = crate::desktop_audio::format_moment_audio_track_name(label);
        // Mark EVERY audio track with `default` disposition so FFmpeg sets `tkhd.flags = 0x3`
        // (`TRACK_ENABLED | TRACK_IN_MOVIE`, `alternate_group = 0`) on all tracks — preventing
        // DaVinci Resolve & Premiere Pro from importing secondary tracks as locked/disabled,
        // while standard media players still play stream 0 (`MomentAudio_All`) cleanly.
        args.extend([
            format!("-disposition:a:{idx}"),
            "default".to_string(),
            format!("-metadata:s:a:{idx}"),
            format!("title={formatted}"),
            format!("-metadata:s:a:{idx}"),
            format!("handler_name={formatted}"),
        ]);
    }
    args.push(out_path.to_string_lossy().to_string());

    let mut cmd = Command::new(&ffmpeg);
    cmd.args(&args);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to join replay segments: {e}"))?;
    let _ = fs::remove_file(&concat_list);
    for (_, wp) in &active_wavs {
        let _ = fs::remove_file(wp);
    }

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Failed to save replay clip: {}", err.trim()));
    }

    let out_str = out_path.to_string_lossy().to_string();
    crate::profile::record_clip_captured();
    if !clip_bookmarks.is_empty() {
        let _ = crate::library::set_clip_bookmarks_inner(&out_str, clip_bookmarks);
    }
    if let Some((_, friendly, _)) = detected_game {
        let _ = crate::library::set_clip_game_inner(&out_str, &friendly);
    }

    Ok(out_str)
}
