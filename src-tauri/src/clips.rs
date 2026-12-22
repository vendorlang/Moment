use crate::config::{app_data_dir, default_clips_dir, load_config};
use crate::env_check::locate_binary;
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Serialize)]
pub struct ClipItem {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub created_at: String,
    pub duration_seconds: Option<f64>,
    pub thumbnail_path: Option<String>,
    pub game_name: Option<String>,
    pub game_icon_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClipDetails {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub created_at: String,
    pub duration_seconds: Option<f64>,
    pub resolution: Option<String>,
    pub fps: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipAudioTrack {
    pub index: usize,
    pub title: String,
    pub audio_path: String,
    pub peaks: Vec<f32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClipAudioProbeResult {
    pub tracks: Vec<ClipAudioTrack>,
    pub ready: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClipPreview {
    pub path: String,
    pub duration_seconds: Option<f64>,
    pub thumbnail_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AudioTrackEdit {
    pub index: usize,
    pub volume: f64,
}

fn resolve_clips_dir() -> PathBuf {
    let cfg = load_config();
    let dir = cfg
        .clips_dir
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(default_clips_dir);
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Validate that `path` resolves to an actual regular video file (never a symlink/reparse point)
/// strictly inside `clips_dir`.
fn validate_clip_path(path: &str) -> Result<PathBuf, String> {
    let link_meta = fs::symlink_metadata(path).map_err(|e| format!("Clip not found: {e}"))?;
    if link_meta.file_type().is_symlink() {
        return Err("Refusing to access symbolic link.".into());
    }
    let clips_root = resolve_clips_dir();
    let canon_root = fs::canonicalize(&clips_root).unwrap_or(clips_root);
    let canon_target = fs::canonicalize(path).map_err(|e| format!("Clip not found: {e}"))?;
    if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
        return Err("Refusing to access file outside the clips directory.".into());
    }
    let ext = canon_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "mp4" | "mkv" | "mov" | "webm") {
        return Err("Unsupported clip file type.".into());
    }
    Ok(canon_target)
}

/// Validate that `path` resolves to a regular media file strictly inside either
/// `clips_dir` or `screenshots_dir` (never arbitrary executables or system files).
fn validate_media_path(path: &str) -> Result<PathBuf, String> {
    let clips_root = resolve_clips_dir();
    let canon_clips = fs::canonicalize(&clips_root).unwrap_or(clips_root);
    let shots_root = crate::screenshots::screenshots_dir();
    let canon_shots = fs::canonicalize(&shots_root).unwrap_or(shots_root);
    let canon_target = fs::canonicalize(path).map_err(|e| format!("Media file not found: {e}"))?;

    let in_clips = canon_target.starts_with(&canon_clips);
    let in_shots = canon_target.starts_with(&canon_shots);
    if (!in_clips && !in_shots) || !canon_target.is_file() {
        return Err("Refusing to open file outside Moment's media folders.".into());
    }
    let ext = canon_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(
        ext.as_str(),
        "mp4" | "mkv" | "mov" | "webm" | "png" | "jpg" | "jpeg" | "webp"
    ) {
        return Err("Unsupported media file type.".into());
    }
    Ok(canon_target)
}

/// Collect the root clips directory plus all immediate non-hidden, non-symlink
/// subdirectories (such as `Edits`, `Clips`, and per-game folders like `Valorant`).
fn collect_clip_search_dirs(clips_root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![clips_root.to_path_buf()];
    if let Ok(entries) = fs::read_dir(clips_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.file_type().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name.eq_ignore_ascii_case("Screenshots") {
                continue;
            }
            dirs.push(path);
        }
    }
    dirs
}

/// Background startup maintenance: removes orphaned thumbnails, orphaned audio track caches,
/// and any stale temporary snip/edit/screenshot BMP files left behind after a crash.
pub fn cleanup_orphan_caches() {
    let clips_root = resolve_clips_dir();
    let mut existing_names = std::collections::HashSet::<String>::new();
    let scan_dirs = collect_clip_search_dirs(&clips_root);
    for d in &scan_dirs {
        if let Ok(entries) = fs::read_dir(d) {
            for entry in entries.flatten() {
                let p = entry.path();
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    if name.starts_with(".tmp_snip_")
                        || name.starts_with(".tmp_edit_")
                        || name.starts_with(".tmp_tag_")
                        || name.starts_with(".moment_del_")
                    {
                        let _ = fs::remove_file(&p);
                    } else if p.is_file() {
                        existing_names.insert(name.to_string());
                    }
                }
            }
        }
    }

    // Remove leftover temporary frozen screenshot BMPs in app_data_dir
    if let Ok(entries) = fs::read_dir(app_data_dir()) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("temp_snip_") && name.ends_with(".bmp") {
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }

    let mut existing_shots = std::collections::HashSet::<String>::new();
    if let Ok(entries) = fs::read_dir(crate::screenshots::screenshots_dir()) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    if name.starts_with(".moment_del_") {
                        let _ = fs::remove_file(&p);
                    } else {
                        existing_shots.insert(name.to_string());
                    }
                }
            }
        }
    }

    // Prune orphaned thumbnails (clips + screenshots)
    if let Ok(entries) = fs::read_dir(thumbnails_dir()) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if let Some(rest) = name.strip_prefix("shot_") {
                    if let Some(src) = rest.strip_suffix(".jpg") {
                        if !existing_shots.contains(src) {
                            let _ = fs::remove_file(&p);
                        }
                    }
                    continue;
                }
                let source_name = name
                    .strip_suffix("_960.jpg")
                    .or_else(|| name.strip_suffix(".jpg"));
                if let Some(src) = source_name {
                    if !existing_names.contains(src) {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
        }
    }

    // Prune orphaned extracted audio tracks & waveform caches
    if let Ok(entries) = fs::read_dir(audio_cache_dir()) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                let src_opt = name
                    .split_once("_track_")
                    .or_else(|| name.split_once("_tracks_"))
                    .map(|(src, _)| src);
                if let Some(src) = src_opt {
                    if !existing_names.contains(src) {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
        }
    }
}

fn thumbnails_dir() -> PathBuf {
    let dir = app_data_dir().join("thumbnails");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn probe_duration(ffprobe: Option<&Path>, file: &Path) -> Option<f64> {
    let probe = ffprobe?;
    let mut cmd = Command::new(probe);
    cmd.args([
        "-v",
        "error",
        "-show_entries",
        "format=duration",
        "-of",
        "default=noprint_wrappers=1:nokey=1",
    ])
    .arg(file);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<f64>()
        .ok()
}

fn ensure_thumbnail(ffmpeg: Option<&Path>, file: &Path) -> Option<String> {
    let stem = file.file_name()?.to_string_lossy().to_string();
    let thumb = thumbnails_dir().join(format!("{stem}_960.jpg"));
    if thumb.is_file() && fs::metadata(&thumb).map(|m| m.len() > 0).unwrap_or(false) {
        return Some(thumb.to_string_lossy().to_string());
    }

    let ff = ffmpeg?;
    for seek in ["00:00:01", "00:00:00"] {
        let mut cmd = Command::new(ff);
        cmd.args([
            "-y",
            "-ss",
            seek,
            "-i",
        ])
        .arg(file)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=640:-1",
            "-q:v",
            "4",
        ])
        .arg(&thumb);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        if let Ok(out) = cmd.output() {
            if out.status.success()
                && thumb.is_file()
                && fs::metadata(&thumb).map(|m| m.len() > 0).unwrap_or(false)
            {
                return Some(thumb.to_string_lossy().to_string());
            }
        }
    }
    None
}

fn cached_thumbnail_only(file: &Path) -> Option<String> {
    let stem = file.file_name()?.to_string_lossy().to_string();
    let thumb = thumbnails_dir().join(format!("{stem}_960.jpg"));
    if thumb.is_file() && fs::metadata(&thumb).map(|m| m.len() > 0).unwrap_or(false) {
        Some(thumb.to_string_lossy().to_string())
    } else {
        None
    }
}

#[tauri::command]
pub async fn list_clips() -> Vec<ClipItem> {
    tauri::async_runtime::spawn_blocking(list_clips_sync)
        .await
        .unwrap_or_default()
}

fn list_clips_sync() -> Vec<ClipItem> {
    let dir = resolve_clips_dir();

    // Opportunistically cache `.exe` icons for any currently running known games
    // so existing and new clips display their logo immediately.
    crate::desktop_audio::cache_running_game_icons();

    let lib_meta = crate::library::get_library_meta();
    let clip_games_map: std::collections::HashMap<String, String> = lib_meta
        .clip_games
        .into_iter()
        .map(|(k, v)| {
            (
                k.trim().trim_start_matches(r"\\?\").to_ascii_lowercase(),
                v,
            )
        })
        .collect();

    let search_dirs = collect_clip_search_dirs(&dir);

    let mut items: Vec<(std::time::SystemTime, ClipItem)> = Vec::new();
    for scan_dir in search_dirs {
        let folder_game_fallback = if scan_dir != dir {
            scan_dir
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(crate::desktop_audio::detect_game_from_filename)
        } else {
            None
        };
        let Ok(entries) = fs::read_dir(&scan_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_lowercase());
            if !matches!(ext.as_deref(), Some("mp4" | "mkv" | "mov")) {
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
            let modified = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            let dt: DateTime<Local> = modified.into();
            let thumbnail_path = cached_thumbnail_only(&path);
            let path_str = path.to_string_lossy().to_string();
            let norm_path = path_str
                .trim()
                .trim_start_matches(r"\\?\")
                .to_ascii_lowercase();
            let game_name = clip_games_map
                .get(&norm_path)
                .cloned()
                .or_else(|| crate::desktop_audio::detect_game_from_filename(&file_name))
                .or_else(|| folder_game_fallback.clone());
            let game_icon_path = game_name
                .as_deref()
                .and_then(crate::desktop_audio::cached_game_icon_path);

            items.push((
                modified,
                ClipItem {
                    name: file_name,
                    path: path_str,
                    size_bytes: meta.len(),
                    created_at: dt.format("%b %d, %Y %H:%M").to_string(),
                    duration_seconds: None,
                    thumbnail_path,
                    game_name,
                    game_icon_path,
                },
            ));
        }
    }

    items.sort_by(|a, b| b.0.cmp(&a.0));
    items.into_iter().map(|(_, item)| item).collect()
}

#[tauri::command]
pub async fn prepare_clip_preview(path: String) -> ClipPreview {
    tauri::async_runtime::spawn_blocking(move || {
        let Ok(target) = validate_clip_path(&path) else {
            return ClipPreview {
                path,
                duration_seconds: None,
                thumbnail_path: None,
            };
        };
        let cfg = load_config();
        let ffprobe = locate_binary("ffprobe", cfg.custom_ffmpeg_dir.as_deref());
        let ffmpeg = locate_binary("ffmpeg", cfg.custom_ffmpeg_dir.as_deref());
        let duration_seconds = probe_duration(ffprobe.as_deref(), &target);
        let thumbnail_path = ensure_thumbnail(ffmpeg.as_deref(), &target);
        ClipPreview {
            path,
            duration_seconds,
            thumbnail_path,
        }
    })
    .await
    .unwrap_or_else(|_| ClipPreview {
        path: String::new(),
        duration_seconds: None,
        thumbnail_path: None,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchDeleteFailure {
    pub path: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchDeleteResult {
    pub deleted: Vec<String>,
    pub failed: Vec<BatchDeleteFailure>,
}

fn clear_readonly_flag(target: &Path) {
    if let Ok(meta) = fs::metadata(target) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = fs::set_permissions(target, perms);
        }
    }
}

/// Safely delete a media file even if a reader (e.g. WebView2 media cache,
/// Explorer preview, or Defender scan) momentarily holds a handle to it.
///
/// 1. Clears any read-only attribute.
/// 2. Retries direct deletion with short backoff for transient locks.
/// 3. Falls back to renaming the file to a hidden `.moment_del_*.tmp` staging
///    name in the same folder and deleting it in a background retry thread
///    (with a startup sweep in `cleanup_orphan_caches`).
pub fn force_delete_media_file(target: &Path) -> Result<(), String> {
    clear_readonly_flag(target);

    let mut last_err = None;
    for attempt in 0..8u64 {
        match fs::remove_file(target) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(25 + attempt * 20));
            }
        }
    }

    // Fallback: if the locking process opened the file with FILE_SHARE_DELETE
    // (standard for WebView2/Chromium and Windows Explorer), renaming it to a
    // hidden temp file succeeds immediately and we can finish removing it once
    // the handle closes.
    if let Some(parent) = target.parent() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let orig = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file");
        let hidden = parent.join(format!(".moment_del_{stamp}_{orig}.tmp"));
        if fs::rename(target, &hidden).is_ok() {
            #[cfg(target_os = "windows")]
            {
                let mut cmd = Command::new("attrib");
                cmd.arg("+H").arg(&hidden).creation_flags(CREATE_NO_WINDOW);
                let _ = cmd.output();
            }
            if fs::remove_file(&hidden).is_err() {
                std::thread::spawn(move || {
                    for _ in 0..90 {
                        std::thread::sleep(std::time::Duration::from_secs(2));
                        match fs::remove_file(&hidden) {
                            Ok(()) => break,
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                            Err(_) => {}
                        }
                    }
                });
            }
            return Ok(());
        }
    }

    let detail = last_err
        .map(|e| e.to_string())
        .unwrap_or_else(|| "file is in use".to_string());
    Err(format!(
        "File is locked by another program and couldn't be removed ({detail}). Close any player or editor using it and try again."
    ))
}

#[cfg(target_os = "windows")]
fn sh_recycle_batch(targets: &[&Path]) -> i32 {
    use windows::Win32::UI::Shell::{
        FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE,
        SHFileOperationW, SHFILEOPSTRUCTW,
    };
    use windows::core::PCWSTR;

    let mut wide: Vec<u16> = Vec::new();
    for target in targets {
        clear_readonly_flag(target);
        let clean = target
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string();
        wide.extend(clean.encode_utf16());
        wide.push(0);
    }
    wide.push(0);

    let mut op = SHFILEOPSTRUCTW {
        hwnd: Default::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(wide.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        fAnyOperationsAborted: Default::default(),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };
    let code = unsafe { SHFileOperationW(&mut op) };
    if code == 0 && op.fAnyOperationsAborted.as_bool() {
        1223 // ERROR_CANCELLED
    } else {
        code
    }
}

#[cfg(target_os = "windows")]
fn move_file_to_recycle_bin(target: &Path) -> Result<(), String> {
    let mut last_code: i32 = 0;
    for attempt in 0..8u64 {
        if !target.exists() {
            return Ok(());
        }
        let code = sh_recycle_batch(&[target]);
        if code == 0 && !target.exists() {
            return Ok(());
        }
        last_code = code;
        std::thread::sleep(std::time::Duration::from_millis(25 + attempt * 20));
    }
    Err(format!(
        "Could not move file to Recycle Bin (Windows error 0x{last_code:X}). It may be locked by another program."
    ))
}

pub fn delete_media_file(target: &Path, use_recycle_bin: bool) -> Result<(), String> {
    if use_recycle_bin {
        #[cfg(target_os = "windows")]
        {
            return move_file_to_recycle_bin(target);
        }
    }
    force_delete_media_file(target)
}

/// Fast, verified batch deletion of validated `(original_path, canonical_path)` pairs.
/// On Windows Recycle Bin mode, submits all files in a single `SHFileOperationW` shell call
/// (~50ms even for 100+ files) and falls back per-file only for any item that remained locked.
pub fn delete_media_files_batch(
    items: &[(String, PathBuf)],
    use_recycle_bin: bool,
) -> BatchDeleteResult {
    let mut deleted = Vec::with_capacity(items.len());
    let mut failed = Vec::new();
    if items.is_empty() {
        return BatchDeleteResult { deleted, failed };
    }

    if use_recycle_bin {
        #[cfg(target_os = "windows")]
        {
            let refs: Vec<&Path> = items.iter().map(|(_, p)| p.as_path()).collect();
            let _ = sh_recycle_batch(&refs);

            // Verify every file individually: fast-accept vanished items, retry only leftovers
            let mut remaining = Vec::new();
            for (orig, canon) in items {
                if !canon.exists() {
                    deleted.push(orig.clone());
                } else {
                    remaining.push((orig, canon));
                }
            }
            for (orig, canon) in remaining {
                match move_file_to_recycle_bin(canon) {
                    Ok(()) => deleted.push(orig.clone()),
                    Err(e) => failed.push(BatchDeleteFailure {
                        path: orig.clone(),
                        error: e,
                    }),
                }
            }
            return BatchDeleteResult { deleted, failed };
        }
    }

    // Permanent delete: process in bounded parallel chunks for large batches
    if items.len() >= 6 {
        let workers = items.len().min(6);
        let chunk_size = items.len().div_ceil(workers);
        let results: Vec<Vec<Result<String, BatchDeleteFailure>>> = std::thread::scope(|s| {
            let mut handles = Vec::new();
            for chunk in items.chunks(chunk_size) {
                handles.push(s.spawn(move || {
                    let mut out = Vec::with_capacity(chunk.len());
                    for (orig, canon) in chunk {
                        match force_delete_media_file(canon) {
                            Ok(()) => out.push(Ok(orig.clone())),
                            Err(e) => out.push(Err(BatchDeleteFailure {
                                path: orig.clone(),
                                error: e,
                            })),
                        }
                    }
                    out
                }));
            }
            handles
                .into_iter()
                .filter_map(|h| h.join().ok())
                .collect()
        });
        for chunk in results {
            for r in chunk {
                match r {
                    Ok(p) => deleted.push(p),
                    Err(f) => failed.push(f),
                }
            }
        }
    } else {
        for (orig, canon) in items {
            match force_delete_media_file(canon) {
                Ok(()) => deleted.push(orig.clone()),
                Err(e) => failed.push(BatchDeleteFailure {
                    path: orig.clone(),
                    error: e,
                }),
            }
        }
    }

    BatchDeleteResult { deleted, failed }
}

fn cleanup_clip_caches_batch(stems: &[String]) {
    if stems.is_empty() {
        return;
    }
    let thumb_dir = thumbnails_dir();
    for s in stems {
        let _ = fs::remove_file(thumb_dir.join(format!("{s}.jpg")));
        let _ = fs::remove_file(thumb_dir.join(format!("{s}_960.jpg")));
    }
    if let Ok(entries) = fs::read_dir(audio_cache_dir()) {
        let prefixes: Vec<(String, String)> = stems
            .iter()
            .map(|s| (format!("{s}_track_"), format!("{s}_tracks_")))
            .collect();
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if prefixes
                .iter()
                .any(|(p1, p2)| fname.starts_with(p1) || fname.starts_with(p2))
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

#[tauri::command]
pub async fn delete_clips(
    app: AppHandle,
    paths: Vec<String>,
    use_recycle_bin: Option<bool>,
) -> Result<BatchDeleteResult, String> {
    let recycle = use_recycle_bin.unwrap_or(true);
    // Snapshot any active recording output so we never delete a file mid-write
    let active_recording: Option<PathBuf> = app
        .try_state::<crate::recorder::RecorderState>()
        .and_then(|st| {
            st.inner.lock().ok().and_then(|g| {
                if g.mode == crate::recorder::RecorderMode::Recording {
                    g.current_output
                        .as_ref()
                        .and_then(|p| fs::canonicalize(p).ok().or_else(|| Some(p.clone())))
                } else {
                    None
                }
            })
        });

    tauri::async_runtime::spawn_blocking(move || {
        let mut seen = std::collections::HashSet::<PathBuf>::new();
        let mut valid: Vec<(String, PathBuf)> = Vec::with_capacity(paths.len());
        let mut pre_failed: Vec<BatchDeleteFailure> = Vec::new();

        for path in paths {
            match validate_clip_path(&path) {
                Ok(canon) => {
                    if active_recording.as_ref().is_some_and(|a| a == &canon) {
                        pre_failed.push(BatchDeleteFailure {
                            path,
                            error: "Cannot delete a file while it is actively being recorded.".into(),
                        });
                        continue;
                    }
                    if seen.insert(canon.clone()) {
                        valid.push((path, canon));
                    }
                }
                Err(e) => pre_failed.push(BatchDeleteFailure { path, error: e }),
            }
        }

        let mut res = delete_media_files_batch(&valid, recycle);
        res.failed.extend(pre_failed);

        // Clean up thumbnails, audio caches, and library metadata for deleted clips in one pass
        let deleted_set: std::collections::HashSet<&str> =
            res.deleted.iter().map(|s| s.as_str()).collect();
        let stems: Vec<String> = valid
            .iter()
            .filter(|(orig, _)| deleted_set.contains(orig.as_str()))
            .filter_map(|(_, canon)| {
                canon
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|s| s.to_string())
            })
            .collect();
        cleanup_clip_caches_batch(&stems);
        crate::library::prune_deleted_paths(&res.deleted);

        Ok(res)
    })
    .await
    .map_err(|e| format!("Batch delete clips task failed: {e}"))?
}

#[tauri::command]
pub async fn delete_clip(
    app: AppHandle,
    path: String,
    use_recycle_bin: Option<bool>,
) -> Result<(), String> {
    let res = delete_clips(app, vec![path], use_recycle_bin).await?;
    if let Some(fail) = res.failed.into_iter().next() {
        return Err(format!("Failed to delete clip: {}", fail.error));
    }
    Ok(())
}

#[tauri::command]
pub async fn open_clips_folder(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = resolve_clips_dir();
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

#[tauri::command]
pub async fn open_clip_file(app: AppHandle, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let canon = validate_media_path(&path)?;
        let clean = canon.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        app.opener()
            .open_path(&clean, None::<&str>)
            .map_err(|e| format!("Failed to open media file: {e}"))
    })
    .await
    .map_err(|e| format!("Open file task failed: {e}"))?
}

#[tauri::command]
pub async fn show_clip_in_files(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let canon = validate_media_path(&path)?;
        let clean = canon.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        #[cfg(target_os = "windows")]
        {
            Command::new("explorer.exe")
                .arg(format!("/select,{clean}"))
                .spawn()
                .map_err(|e| format!("Failed to reveal file in Explorer: {e}"))?;
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("Reveal file task failed: {e}"))?
}

#[tauri::command]
pub async fn get_clip_details(path: String) -> Result<ClipDetails, String> {
    tauri::async_runtime::spawn_blocking(move || get_clip_details_sync(path))
        .await
        .map_err(|e| format!("Clip details task failed: {e}"))?
}

fn get_clip_details_sync(path: String) -> Result<ClipDetails, String> {
    let target = validate_clip_path(&path)?;
    let meta = fs::metadata(&target).map_err(|e| format!("Clip not found: {e}"))?;
    let modified = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
    let dt: DateTime<Local> = modified.into();

    let cfg = load_config();
    let ffprobe = locate_binary("ffprobe", cfg.custom_ffmpeg_dir.as_deref());
    let duration_seconds = probe_duration(ffprobe.as_deref(), &target);

    let mut resolution = None;
    let mut fps = None;
    let mut video_codec = None;
    let mut audio_codec = None;

    if let Some(ref probe) = ffprobe {
        let mut cmd = Command::new(probe);
        cmd.args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name,width,height,r_frame_rate",
            "-of",
            "json",
        ])
        .arg(&target);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        if let Ok(out) = cmd.output() {
            if out.status.success() {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                    if let Some(streams) = val.get("streams").and_then(|s| s.as_array()) {
                        for st in streams {
                            let ctype = st.get("codec_type").and_then(|v| v.as_str());
                            let cname = st.get("codec_name").and_then(|v| v.as_str()).map(String::from);
                            if ctype == Some("video") && video_codec.is_none() {
                                video_codec = cname;
                                if let (Some(w), Some(h)) = (
                                    st.get("width").and_then(|v| v.as_u64()),
                                    st.get("height").and_then(|v| v.as_u64()),
                                ) {
                                    resolution = Some(format!("{w} × {h}"));
                                }
                                if let Some(rate) = st.get("r_frame_rate").and_then(|v| v.as_str()) {
                                    if let Some((num, den)) = rate.split_once('/') {
                                        if let (Ok(n), Ok(d)) = (num.parse::<f64>(), den.parse::<f64>()) {
                                            if d > 0.0 {
                                                fps = Some(format!("{:.0} FPS", n / d));
                                            }
                                        }
                                    }
                                }
                            } else if ctype == Some("audio") && audio_codec.is_none() {
                                audio_codec = cname;
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(ClipDetails {
        name: target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.clone()),
        path: target.to_string_lossy().to_string(),
        size_bytes: meta.len(),
        created_at: dt.format("%b %d, %Y %H:%M").to_string(),
        duration_seconds,
        resolution,
        fps,
        video_codec,
        audio_codec,
    })
}

fn audio_cache_dir() -> PathBuf {
    let dir = app_data_dir().join("audio_cache");
    let _ = fs::create_dir_all(&dir);
    dir
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedClipAudioTracks {
    size_bytes: u64,
    modified_ms: u128,
    tracks: Vec<ClipAudioTrack>,
}

fn compute_waveform_peaks_from_file(
    ffmpeg: &Path,
    file: &Path,
    track_idx: Option<usize>,
    buckets: usize,
) -> (Vec<f32>, bool) {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-v", "error", "-discard:v", "all", "-i"])
        .arg(file)
        .args(["-vn", "-sn", "-dn"]);
    if let Some(idx) = track_idx {
        cmd.args(["-map", &format!("0:a:{idx}")]);
    } else {
        cmd.args(["-map", "0:a:0"]);
    }
    cmd.args([
        "-ac",
        "1",
        "-ar",
        "1000",
        "-f",
        "s16le",
        "pipe:1",
    ]);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let Ok(out) = cmd.output() else {
        return (vec![0.15; buckets], true);
    };
    if !out.status.success() || out.stdout.len() < 4 {
        return (vec![0.15; buckets], false);
    }

    let sample_count = out.stdout.len() / 2;
    if sample_count == 0 {
        return (vec![0.15; buckets], false);
    }

    let step = (sample_count as f64 / buckets as f64).max(1.0);
    let mut peaks = Vec::with_capacity(buckets);
    let mut global_max_amp = 0.0f32;
    for b in 0..buckets {
        let start = (b as f64 * step) as usize;
        let end = (((b + 1) as f64 * step) as usize).min(sample_count);
        let mut max_amp = 0.0f32;
        for s_idx in start..end {
            let byte_off = s_idx * 2;
            let sample = i16::from_le_bytes([out.stdout[byte_off], out.stdout[byte_off + 1]]);
            let amp = (sample as f32 / 32768.0).abs();
            if amp > max_amp {
                max_amp = amp;
            }
        }
        if max_amp > global_max_amp {
            global_max_amp = max_amp;
        }
        // Perceptual root curve so quiet voices/audio are clearly visible
        let boosted = (max_amp * 1.35).min(1.0).powf(0.5);
        peaks.push(boosted.clamp(0.04, 1.0));
    }
    let had_audio = global_max_amp >= 0.0005;
    (peaks, had_audio)
}

fn read_cached_audio_tracks(
    meta_cache_path: &Path,
    size_bytes: u64,
    modified_ms: u128,
) -> Option<Vec<ClipAudioTrack>> {
    let raw = fs::read(meta_cache_path).ok()?;
    let cached = serde_json::from_slice::<CachedClipAudioTracks>(&raw).ok()?;
    if cached.size_bytes != size_bytes || cached.modified_ms != modified_ms {
        return None;
    }
    let files_ready = cached.tracks.len() <= 1
        || cached.tracks.iter().all(|t| {
            !t.audio_path.is_empty()
                && fs::metadata(&t.audio_path)
                    .map(|m| m.len() > 0)
                    .unwrap_or(false)
        });
    if files_ready {
        Some(cached.tracks)
    } else {
        None
    }
}

fn probe_selected_audio_streams(
    ffprobe: &Path,
    target: &Path,
    cache: &Path,
    file_stem: &str,
) -> Result<Vec<(usize, String, PathBuf)>, String> {
    let mut probe_cmd = Command::new(ffprobe);
    probe_cmd
        .args([
            "-v",
            "error",
            "-select_streams",
            "a",
            "-show_entries",
            "stream=index:stream_tags",
            "-of",
            "json",
        ])
        .arg(target);
    #[cfg(target_os = "windows")]
    probe_cmd.creation_flags(CREATE_NO_WINDOW);

    let out = probe_cmd
        .output()
        .map_err(|e| format!("Failed to probe audio tracks: {e}"))?;
    if !out.status.success() {
        return Ok(Vec::new());
    }

    let val: serde_json::Value =
        serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
    let Some(streams) = val.get("streams").and_then(|s| s.as_array()) else {
        return Ok(Vec::new());
    };

    let mut selected: Vec<(usize, String, PathBuf)> = Vec::new();
    for (idx, st) in streams.iter().enumerate() {
        let tags = st.get("tags");
        let title_tag = tags
            .and_then(|t| t.get("title"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let handler_tag = tags
            .and_then(|t| t.get("handler_name"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "SoundHandler");

        let title = title_tag
            .or(handler_tag)
            .map(String::from)
            .unwrap_or_else(|| format!("Audio Track {}", idx + 1));

        // Skip the auto-mixed compatibility stream in the editor when separated tracks are present
        if streams.len() > 1 && idx == 0 && crate::desktop_audio::is_all_audio_mix_label(&title) {
            continue;
        }

        let out_m4a = cache.join(format!("{file_stem}_track_{idx}.m4a"));
        selected.push((idx, title, out_m4a));
    }

    Ok(selected)
}

/// Fast Stage-1 track probe (~2ms on disk cache hit, ~45-75ms on cache miss via ffprobe only).
/// Lets the editor timeline render all audio track lanes immediately while waveforms compute.
#[tauri::command]
pub async fn probe_clip_audio_tracks(path: String) -> Result<ClipAudioProbeResult, String> {
    tauri::async_runtime::spawn_blocking(move || probe_clip_audio_tracks_sync(path))
        .await
        .map_err(|e| format!("Audio track probe task failed: {e}"))?
}

fn probe_clip_audio_tracks_sync(path: String) -> Result<ClipAudioProbeResult, String> {
    let target = validate_clip_path(&path)?;
    let file_meta = fs::metadata(&target).map_err(|e| format!("Clip not found: {e}"))?;
    let size_bytes = file_meta.len();
    let modified_ms = file_meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);

    let file_stem = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "clip".to_string());
    let cache = audio_cache_dir();
    let meta_cache_path = cache.join(format!("{file_stem}_tracks_v2.json"));

    if let Some(tracks) = read_cached_audio_tracks(&meta_cache_path, size_bytes, modified_ms) {
        return Ok(ClipAudioProbeResult {
            tracks,
            ready: true,
        });
    }

    let cfg = load_config();
    let Some(ffprobe) = locate_binary("ffprobe", cfg.custom_ffmpeg_dir.as_deref()) else {
        return Ok(ClipAudioProbeResult {
            tracks: Vec::new(),
            ready: true,
        });
    };

    let selected = probe_selected_audio_streams(&ffprobe, &target, &cache, &file_stem)?;
    let need_separated_files = selected.len() > 1;
    let tracks: Vec<ClipAudioTrack> = selected
        .into_iter()
        .map(|(idx, title, out_m4a)| {
            let existing_path = if need_separated_files
                && out_m4a.is_file()
                && fs::metadata(&out_m4a).map(|m| m.len() > 0).unwrap_or(false)
            {
                out_m4a.to_string_lossy().to_string()
            } else {
                String::new()
            };
            ClipAudioTrack {
                index: idx,
                title,
                audio_path: existing_path,
                peaks: Vec::new(),
            }
        })
        .collect();

    Ok(ClipAudioProbeResult {
        ready: tracks.is_empty(),
        tracks,
    })
}

#[tauri::command]
pub async fn prepare_clip_audio_tracks(path: String) -> Result<Vec<ClipAudioTrack>, String> {
    tauri::async_runtime::spawn_blocking(move || prepare_clip_audio_tracks_sync(path))
        .await
        .map_err(|e| format!("Audio track task failed: {e}"))?
}

fn prepare_clip_audio_tracks_sync(path: String) -> Result<Vec<ClipAudioTrack>, String> {
    let target = validate_clip_path(&path)?;
    let file_meta = fs::metadata(&target).map_err(|e| format!("Clip not found: {e}"))?;
    let size_bytes = file_meta.len();
    let modified_ms = file_meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);

    let file_stem = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "clip".to_string());
    let cache = audio_cache_dir();
    let meta_cache_path = cache.join(format!("{file_stem}_tracks_v2.json"));

    // Fast path: return cached track metadata + waveform peaks in <2ms with zero FFmpeg spawns.
    if let Some(tracks) = read_cached_audio_tracks(&meta_cache_path, size_bytes, modified_ms) {
        return Ok(tracks);
    }

    let cfg = load_config();
    let Some(ffprobe) = locate_binary("ffprobe", cfg.custom_ffmpeg_dir.as_deref()) else {
        return Ok(Vec::new());
    };
    let Some(ffmpeg) = locate_binary("ffmpeg", cfg.custom_ffmpeg_dir.as_deref()) else {
        return Ok(Vec::new());
    };

    let selected = probe_selected_audio_streams(&ffprobe, &target, &cache, &file_stem)?;

    let need_separated_files = selected.len() > 1;
    if need_separated_files {
        // Extract ALL missing separated audio tracks in a SINGLE FFmpeg pass using `-discard:v all`
        // BEFORE `-i` so the MP4 demuxer seeks straight to audio chunks and skips 98%+ of the file.
        let missing: Vec<&(usize, String, PathBuf)> = selected
            .iter()
            .filter(|(_, _, out_m4a)| {
                !out_m4a.is_file() || fs::metadata(out_m4a).map(|m| m.len() == 0).unwrap_or(true)
            })
            .collect();

        if !missing.is_empty() {
            let mut ext_cmd = Command::new(&ffmpeg);
            ext_cmd
                .args(["-y", "-v", "error", "-discard:v", "all", "-i"])
                .arg(&target);
            for (idx, _, out_m4a) in &missing {
                ext_cmd
                    .args([
                        "-vn",
                        "-sn",
                        "-dn",
                        "-map",
                        &format!("0:a:{idx}"),
                        "-c:a",
                        "copy",
                    ])
                    .arg(out_m4a);
            }
            #[cfg(target_os = "windows")]
            ext_cmd.creation_flags(CREATE_NO_WINDOW);
            let _ = ext_cmd.output();

            // Fallback per-track if any stream failed in the combined pass
            for (idx, _, out_m4a) in &missing {
                if !out_m4a.is_file()
                    || fs::metadata(out_m4a).map(|m| m.len() == 0).unwrap_or(true)
                {
                    let mut single_cmd = Command::new(&ffmpeg);
                    single_cmd
                        .args(["-y", "-v", "error", "-discard:v", "all", "-i"])
                        .arg(&target)
                        .args([
                            "-vn",
                            "-sn",
                            "-dn",
                            "-map",
                            &format!("0:a:{idx}"),
                            "-c:a",
                            "copy",
                        ])
                        .arg(out_m4a);
                    #[cfg(target_os = "windows")]
                    single_cmd.creation_flags(CREATE_NO_WINDOW);
                    let _ = single_cmd.output();
                }
            }
        }
    }

    // Compute waveform peaks for all tracks IN PARALLEL, reading tiny extracted `.m4a` files
    // when available instead of re-demuxing the large `.mp4` video. Omit any track with 0 audio.
    let tracks: Vec<ClipAudioTrack> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(selected.len());
        for (idx, title, out_m4a) in &selected {
            let ff = ffmpeg.as_path();
            let tgt = target.as_path();
            handles.push(s.spawn(move || {
                if need_separated_files {
                    if !out_m4a.is_file() {
                        return None;
                    }
                    let (peaks, had_audio) =
                        compute_waveform_peaks_from_file(ff, out_m4a, None, 720);
                    if !had_audio {
                        let _ = fs::remove_file(out_m4a);
                        return None;
                    }
                    Some(ClipAudioTrack {
                        index: *idx,
                        title: title.clone(),
                        audio_path: out_m4a.to_string_lossy().to_string(),
                        peaks,
                    })
                } else {
                    let (peaks, had_audio) =
                        compute_waveform_peaks_from_file(ff, tgt, Some(*idx), 720);
                    if !had_audio {
                        return None;
                    }
                    Some(ClipAudioTrack {
                        index: *idx,
                        title: title.clone(),
                        audio_path: String::new(),
                        peaks,
                    })
                }
            }));
        }
        handles
            .into_iter()
            .filter_map(|h| h.join().ok().flatten())
            .collect()
    });

    // Persist metadata + peaks atomically so subsequent opens are instant
    let cache_payload = CachedClipAudioTracks {
        size_bytes,
        modified_ms,
        tracks: tracks.clone(),
    };
    if let Ok(bytes) = serde_json::to_vec(&cache_payload) {
        let tmp = cache.join(format!("{file_stem}_tracks_v2.json.tmp"));
        if fs::write(&tmp, &bytes).is_ok() {
            if fs::rename(&tmp, &meta_cache_path).is_err() {
                let _ = fs::write(&meta_cache_path, &bytes);
                let _ = fs::remove_file(&tmp);
            }
        }
    }

    Ok(tracks)
}

fn probe_audio_stream_titles(ffprobe: &Path, target: &Path) -> Vec<String> {
    let mut probe_cmd = Command::new(ffprobe);
    probe_cmd
        .args([
            "-v",
            "error",
            "-select_streams",
            "a",
            "-show_entries",
            "stream=index:stream_tags",
            "-of",
            "json",
        ])
        .arg(target);
    #[cfg(target_os = "windows")]
    probe_cmd.creation_flags(CREATE_NO_WINDOW);

    let Ok(out) = probe_cmd.output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }

    let val: serde_json::Value =
        serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
    let Some(streams) = val.get("streams").and_then(|s| s.as_array()) else {
        return Vec::new();
    };

    streams
        .iter()
        .enumerate()
        .map(|(idx, st)| {
            let tags = st.get("tags");
            let title_tag = tags
                .and_then(|t| t.get("title"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let handler_tag = tags
                .and_then(|t| t.get("handler_name"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "SoundHandler");

            title_tag
                .or(handler_tag)
                .map(String::from)
                .unwrap_or_else(|| format!("Audio Track {}", idx + 1))
        })
        .collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportClipResult {
    pub path: String,
    pub size_bytes: u64,
    pub copied_to_clipboard: bool,
}

fn validate_export_file_path(path: &str) -> Result<PathBuf, String> {
    let link_meta = fs::symlink_metadata(path).map_err(|e| format!("File not found: {e}"))?;
    if link_meta.file_type().is_symlink() {
        return Err("Refusing to access symbolic link.".into());
    }
    let clips_root = resolve_clips_dir();
    let canon_root = fs::canonicalize(&clips_root).unwrap_or(clips_root);
    let canon_target = fs::canonicalize(path).map_err(|e| format!("File not found: {e}"))?;
    if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
        return Err("Refusing to access file outside the clips directory.".into());
    }
    let ext = canon_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "mp4" | "mkv" | "mov" | "webm" | "gif") {
        return Err("Unsupported media file type.".into());
    }
    Ok(canon_target)
}

/// Put a clip or GIF file onto the Windows clipboard as CF_HDROP so pressing Ctrl+V
/// in Discord, Slack, or Explorer pastes/attaches the file directly.
pub fn copy_file_to_clipboard_sync(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::{GlobalFree, HANDLE};
        use windows::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        };
        use windows::Win32::System::Memory::{
            GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
        };

        const CF_HDROP: u32 = 15;
        #[repr(C)]
        struct DropFiles {
            p_files: u32,
            pt_x: i32,
            pt_y: i32,
            f_nc: i32,
            f_wide: i32,
        }

        // Strip extended-length verbatim prefix (`\\?\`) so apps like Discord accept the path.
        let raw_str = path.to_string_lossy();
        let clean_str = raw_str.strip_prefix(r"\\?\").unwrap_or(&raw_str);
        let mut utf16: Vec<u16> = clean_str.encode_utf16().collect();
        utf16.push(0); // end of first path
        utf16.push(0); // double-null list terminator

        let hdr_size = std::mem::size_of::<DropFiles>();
        let total_bytes = hdr_size + utf16.len() * 2;
        let header = DropFiles {
            p_files: hdr_size as u32,
            pt_x: 0,
            pt_y: 0,
            f_nc: 0,
            f_wide: 1,
        };

        unsafe {
            let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes)
                .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
            let ptr = GlobalLock(hmem) as *mut u8;
            if ptr.is_null() {
                let _ = GlobalFree(Some(hmem));
                return Err("GlobalLock failed".into());
            }
            std::ptr::copy_nonoverlapping(&header as *const DropFiles as *const u8, ptr, hdr_size);
            std::ptr::copy_nonoverlapping(
                utf16.as_ptr() as *const u8,
                ptr.add(hdr_size),
                utf16.len() * 2,
            );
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
                return Err("Failed to open Windows clipboard.".into());
            }
            let _ = EmptyClipboard();
            let res = SetClipboardData(CF_HDROP, Some(HANDLE(hmem.0)));
            let _ = CloseClipboard();
            if res.is_err() {
                let _ = GlobalFree(Some(hmem));
                return Err("SetClipboardData(CF_HDROP) failed.".into());
            }
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Err("Copying video files to clipboard is currently only supported on Windows.".into())
    }
}

#[tauri::command]
pub async fn copy_clip_to_clipboard(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let canon = validate_export_file_path(&path)?;
        copy_file_to_clipboard_sync(&canon)
    })
    .await
    .map_err(|e| format!("Clipboard task failed: {e}"))?
}

fn build_atempo_chain(speed: f64) -> String {
    let mut rem = speed.clamp(0.25, 4.0);
    let mut filters = Vec::new();
    while rem > 2.0 + 1e-4 {
        filters.push("atempo=2.0".to_string());
        rem /= 2.0;
    }
    while rem < 0.5 - 1e-4 {
        filters.push("atempo=0.5".to_string());
        rem /= 0.5;
    }
    filters.push(format!("atempo={rem:.4}"));
    filters.join(",")
}

fn escape_ffmpeg_filter_path(p: &Path) -> String {
    let raw = p.to_string_lossy();
    let clean = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    clean
        .replace('\\', "/")
        .replace(':', "\\:")
        .replace('\'', "\\'")
}

fn find_caption_fontfile() -> Option<String> {
    let candidates = [
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ];
    for c in candidates {
        let p = Path::new(c);
        if p.is_file() {
            return Some(escape_ffmpeg_filter_path(p));
        }
    }
    None
}

fn sanitize_hex_color(input: Option<&str>) -> String {
    let raw = input.unwrap_or("#FFFFFF").trim();
    let hex = raw.strip_prefix('#').unwrap_or(raw);
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        format!("0x{}", hex.to_ascii_uppercase())
    } else {
        "0xFFFFFF".to_string()
    }
}

struct CaptionFilterSpec {
    filter: String,
    temp_file: PathBuf,
}

fn build_caption_drawtext(
    text: Option<&str>,
    position: Option<&str>,
    color: Option<&str>,
    size: Option<u32>,
) -> Option<CaptionFilterSpec> {
    let clean = text?.trim();
    if clean.is_empty() {
        return None;
    }
    let sanitized: String = clean
        .chars()
        .filter(|&c| c == '\n' || !c.is_control())
        .take(240)
        .collect();
    if sanitized.trim().is_empty() {
        return None;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_file = std::env::temp_dir().join(format!("moment_caption_{stamp}.txt"));
    fs::write(&temp_file, sanitized.as_bytes()).ok()?;

    let escaped_txt = escape_ffmpeg_filter_path(&temp_file);
    let font_part = find_caption_fontfile()
        .map(|f| format!("fontfile='{f}':"))
        .unwrap_or_default();
    let font_size = size.unwrap_or(44).clamp(18, 96);
    let font_color = sanitize_hex_color(color);
    let y_expr = match position.unwrap_or("bottom") {
        "top" => "h*0.07",
        "center" => "(h-text_h)/2",
        _ => "h-text_h-h*0.07",
    };

    let filter = format!(
        "drawtext={font_part}textfile='{escaped_txt}':fontsize={font_size}:fontcolor={font_color}:borderw=3:bordercolor=black@0.85:shadowx=2:shadowy=2:shadowcolor=black@0.65:line_spacing=6:x=(w-text_w)/2:y={y_expr}"
    );
    Some(CaptionFilterSpec { filter, temp_file })
}

fn build_video_filter_complex(
    blur_filter: Option<&str>,
    aspect_mode: Option<&str>,
    speed: f64,
    fade_in: f64,
    fade_out: f64,
    out_duration: f64,
    caption_filter: Option<&str>,
    extra_scale: Option<&str>,
) -> Option<String> {
    let mut post_filters: Vec<String> = Vec::new();
    if let Some(sc) = extra_scale {
        post_filters.push(sc.to_string());
    }
    if let Some(cap) = caption_filter {
        post_filters.push(cap.to_string());
    }
    let has_speed = (speed - 1.0).abs() > 0.01;
    if has_speed {
        post_filters.push(format!("setpts=(PTS-STARTPTS)/{speed:.4}"));
    }
    if fade_in > 0.05 {
        let d = fade_in.min(out_duration * 0.45);
        post_filters.push(format!("fade=t=in:st=0:d={d:.3}"));
    }
    if fade_out > 0.05 {
        let d = fade_out.min(out_duration * 0.45);
        let st = (out_duration - d).max(0.0);
        post_filters.push(format!("fade=t=out:st={st:.3}:d={d:.3}"));
    }

    let post_suffix = if post_filters.is_empty() {
        String::new()
    } else {
        format!(",{}", post_filters.join(","))
    };

    let prefix = if has_speed {
        blur_filter.map(|bf| format!("{bf},")).unwrap_or_default()
    } else {
        match blur_filter {
            Some(bf) => format!("setpts=PTS-STARTPTS,{bf},"),
            None => "setpts=PTS-STARTPTS,".to_string(),
        }
    };
    match aspect_mode.unwrap_or("original") {
        "9:16_crop" => Some(format!(
            "[0:v]{prefix}crop=trunc(min(iw\\,ih*9/16)/2)*2:trunc(min(ih\\,iw*16/9)/2)*2,scale=1080:1920:flags=fast_bilinear,setsar=1{post_suffix}[vout]"
        )),
        "9:16_blur" => Some(format!(
            "[0:v]{prefix}split=2[vbg][vfg];[vbg]scale=270:480:force_original_aspect_ratio=increase:flags=fast_bilinear,crop=270:480,boxblur=6:2,scale=1080:1920:flags=fast_bilinear,setsar=1[vbgb];[vfg]scale=1080:1920:force_original_aspect_ratio=decrease:flags=fast_bilinear,setsar=1[vfgf];[vbgb][vfgf]overlay=(W-w)/2:(H-h)/2{post_suffix}[vout]"
        )),
        "9:16_stretch" => Some(format!(
            "[0:v]{prefix}scale=1080:1920:flags=fast_bilinear,setsar=1{post_suffix}[vout]"
        )),
        "1:1_crop" => Some(format!(
            "[0:v]{prefix}crop=trunc(min(iw\\,ih)/2)*2:trunc(min(iw\\,ih)/2)*2,scale=1080:1080:flags=fast_bilinear,setsar=1{post_suffix}[vout]"
        )),
        "1:1_blur" => Some(format!(
            "[0:v]{prefix}split=2[vbg][vfg];[vbg]scale=270:270:force_original_aspect_ratio=increase:flags=fast_bilinear,crop=270:270,boxblur=6:2,scale=1080:1080:flags=fast_bilinear,setsar=1[vbgb];[vfg]scale=1080:1080:force_original_aspect_ratio=decrease:flags=fast_bilinear,setsar=1[vfgf];[vbgb][vfgf]overlay=(W-w)/2:(H-h)/2{post_suffix}[vout]"
        )),
        "4:3_stretch" => Some(format!(
            "[0:v]{prefix}scale=1440:1080:flags=fast_bilinear,setsar=1{post_suffix}[vout]"
        )),
        "16:9_stretch" => Some(format!(
            "[0:v]{prefix}scale=1920:1080:flags=fast_bilinear,setsar=1{post_suffix}[vout]"
        )),
        "21:9_crop" => Some(format!(
            "[0:v]{prefix}crop=trunc(min(iw\\,ih*21/9)/2)*2:trunc(min(ih\\,iw*9/21)/2)*2,setsar=1{post_suffix}[vout]"
        )),
        _ => {
            let mut chain: Vec<String> = Vec::new();
            if let Some(bf) = blur_filter {
                chain.push(bf.to_string());
            }
            chain.extend(post_filters);
            if chain.is_empty() {
                None
            } else {
                if !has_speed {
                    chain.insert(0, "setpts=PTS-STARTPTS".to_string());
                }
                Some(format!("[0:v]{}[vout]", chain.join(",")))
            }
        }
    }
}

/// Detect and cache the fastest working GPU H.264 encoder available in FFmpeg so aspect crops
/// and motion-blur exports run on hardware (~5-15x faster than CPU libx264).
fn detect_fast_hw_h264_encoder(ffmpeg: &Path) -> Option<&'static str> {
    use std::sync::OnceLock;
    static CACHED: OnceLock<Option<&'static str>> = OnceLock::new();
    *CACHED.get_or_init(|| {
        const CANDIDATES: &[&str] = &["h264_nvenc", "h264_amf", "h264_qsv", "h264_mf"];
        let mut list_cmd = Command::new(ffmpeg);
        list_cmd.args(["-hide_banner", "-encoders"]);
        #[cfg(target_os = "windows")]
        list_cmd.creation_flags(CREATE_NO_WINDOW);
        let listed = list_cmd
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();

        for &enc in CANDIDATES {
            if !listed.contains(enc) {
                continue;
            }
            let mut probe = Command::new(ffmpeg);
            probe.args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=256x256:r=30:d=0.05",
                "-frames:v",
                "1",
                "-c:v",
                enc,
                "-f",
                "null",
                "-",
            ]);
            #[cfg(target_os = "windows")]
            probe.creation_flags(CREATE_NO_WINDOW);
            if probe.output().map(|o| o.status.success()).unwrap_or(false) {
                return Some(enc);
            }
        }
        None
    })
}

fn push_video_encode_args(args: &mut Vec<String>, hw_encoder: Option<&str>) {
    match hw_encoder {
        Some("h264_nvenc") => {
            args.extend([
                "-c:v".to_string(),
                "h264_nvenc".to_string(),
                "-preset".to_string(),
                "p2".to_string(),
                "-rc".to_string(),
                "vbr".to_string(),
                "-cq".to_string(),
                "19".to_string(),
                "-b:v".to_string(),
                "0".to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
        Some("h264_amf") => {
            args.extend([
                "-c:v".to_string(),
                "h264_amf".to_string(),
                "-quality".to_string(),
                "speed".to_string(),
                "-rc".to_string(),
                "cqp".to_string(),
                "-qp_i".to_string(),
                "19".to_string(),
                "-qp_p".to_string(),
                "19".to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
        Some("h264_qsv") => {
            args.extend([
                "-c:v".to_string(),
                "h264_qsv".to_string(),
                "-preset".to_string(),
                "veryfast".to_string(),
                "-global_quality".to_string(),
                "19".to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
        Some("h264_mf") => {
            args.extend([
                "-c:v".to_string(),
                "h264_mf".to_string(),
                "-rate_control".to_string(),
                "quality".to_string(),
                "-quality".to_string(),
                "85".to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
        _ => {
            args.extend([
                "-c:v".to_string(),
                "libx264".to_string(),
                "-preset".to_string(),
                "ultrafast".to_string(),
                "-crf".to_string(),
                "19".to_string(),
                "-threads".to_string(),
                "0".to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
    }
}

fn push_bitrate_video_encode_args(
    args: &mut Vec<String>,
    hw_encoder: Option<&str>,
    video_kbps: u32,
) {
    let max_kbps = ((video_kbps as f64) * 1.2).round() as u32;
    let buf_kbps = (video_kbps * 2).max(500);
    let bv = format!("{video_kbps}k");
    let mr = format!("{max_kbps}k");
    let bs = format!("{buf_kbps}k");
    match hw_encoder {
        Some("h264_nvenc") => {
            args.extend([
                "-c:v".to_string(),
                "h264_nvenc".to_string(),
                "-preset".to_string(),
                "p4".to_string(),
                "-rc".to_string(),
                "vbr".to_string(),
                "-b:v".to_string(),
                bv,
                "-maxrate".to_string(),
                mr,
                "-bufsize".to_string(),
                bs,
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
        Some("h264_amf") => {
            args.extend([
                "-c:v".to_string(),
                "h264_amf".to_string(),
                "-quality".to_string(),
                "balanced".to_string(),
                "-rc".to_string(),
                "vbr_peak".to_string(),
                "-b:v".to_string(),
                bv,
                "-maxrate".to_string(),
                mr,
                "-bufsize".to_string(),
                bs,
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
        Some("h264_qsv") => {
            args.extend([
                "-c:v".to_string(),
                "h264_qsv".to_string(),
                "-preset".to_string(),
                "veryfast".to_string(),
                "-b:v".to_string(),
                bv,
                "-maxrate".to_string(),
                mr,
                "-bufsize".to_string(),
                bs,
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
        Some("h264_mf") => {
            args.extend([
                "-c:v".to_string(),
                "h264_mf".to_string(),
                "-rate_control".to_string(),
                "cbr".to_string(),
                "-b:v".to_string(),
                bv,
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
        _ => {
            args.extend([
                "-c:v".to_string(),
                "libx264".to_string(),
                "-preset".to_string(),
                "veryfast".to_string(),
                "-b:v".to_string(),
                bv,
                "-maxrate".to_string(),
                mr,
                "-bufsize".to_string(),
                bs,
                "-threads".to_string(),
                "0".to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
    }
}

#[tauri::command]
pub async fn trim_clip(
    path: String,
    start_seconds: f64,
    end_seconds: f64,
    replace: bool,
    audio_mix: Option<Vec<AudioTrackEdit>>,
    motion_blur: Option<String>,
    aspect_mode: Option<String>,
    speed: Option<f64>,
    fade_in: Option<f64>,
    fade_out: Option<f64>,
    caption_text: Option<String>,
    caption_position: Option<String>,
    caption_color: Option<String>,
    caption_size: Option<u32>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        trim_clip_sync(
            path,
            start_seconds,
            end_seconds,
            replace,
            audio_mix,
            motion_blur,
            aspect_mode,
            speed,
            fade_in,
            fade_out,
            caption_text,
            caption_position,
            caption_color,
            caption_size,
        )
    })
    .await
    .map_err(|e| format!("Trim task failed: {e}"))?
}

#[allow(clippy::too_many_arguments)]
fn trim_clip_sync(
    path: String,
    start_seconds: f64,
    end_seconds: f64,
    replace: bool,
    audio_mix: Option<Vec<AudioTrackEdit>>,
    motion_blur: Option<String>,
    aspect_mode: Option<String>,
    speed: Option<f64>,
    fade_in: Option<f64>,
    fade_out: Option<f64>,
    caption_text: Option<String>,
    caption_position: Option<String>,
    caption_color: Option<String>,
    caption_size: Option<u32>,
) -> Result<String, String> {
    if !start_seconds.is_finite() || !end_seconds.is_finite() || end_seconds <= start_seconds + 0.1 {
        return Err("Invalid trim range.".into());
    }

    if !replace {
        crate::config::check_clips_storage_limit()?;
    }

    let clips_root = resolve_clips_dir();
    let canon_target = validate_clip_path(&path)?;

    let cfg = load_config();
    let ffmpeg = locate_binary("ffmpeg", cfg.custom_ffmpeg_dir.as_deref())
        .ok_or_else(|| "FFmpeg not found.".to_string())?;

    let stem = canon_target
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "clip".to_string());
    let ts = Local::now().format("%H-%M-%S").to_string();

    let (write_path, final_path) = if replace {
        let tmp = canon_target.with_file_name(format!(".tmp_snip_{ts}_{stem}.mp4"));
        (tmp, canon_target.clone())
    } else {
        let edits_dir = clips_root.join("Edits");
        fs::create_dir_all(&edits_dir)
            .map_err(|e| format!("Failed to create Edits subfolder: {e}"))?;
        let out = edits_dir.join(format!("{stem}_snip_{ts}.mp4"));
        (out.clone(), out)
    };

    let duration = (end_seconds - start_seconds).max(0.1);
    let speed_val = speed.unwrap_or(1.0).clamp(0.25, 4.0);
    let has_speed = (speed_val - 1.0).abs() > 0.01;
    let out_duration = (duration / speed_val).max(0.1);
    let fade_in_val = fade_in.unwrap_or(0.0).clamp(0.0, 5.0);
    let fade_out_val = fade_out.unwrap_or(0.0).clamp(0.0, 5.0);
    let has_fade = fade_in_val > 0.05 || fade_out_val > 0.05;

    let caption_spec = build_caption_drawtext(
        caption_text.as_deref(),
        caption_position.as_deref(),
        caption_color.as_deref(),
        caption_size,
    );

    let mix_list = audio_mix.unwrap_or_default();
    let has_audio_edits = mix_list
        .iter()
        .any(|m| (m.volume - 1.0).abs() > 0.01);
    let needs_audio_reencode = has_audio_edits || has_speed || has_fade;

    let blur_filter = match motion_blur.as_deref() {
        Some("light") => Some("tmix=frames=3:weights='1 2 1'"),
        Some("strong") => Some("tmix=frames=5:weights='1 2 4 2 1'"),
        _ => None,
    };
    let video_fc = build_video_filter_complex(
        blur_filter,
        aspect_mode.as_deref(),
        speed_val,
        fade_in_val,
        fade_out_val,
        out_duration,
        caption_spec.as_ref().map(|c| c.filter.as_str()),
        None,
    );

    let ffprobe = locate_binary("ffprobe", cfg.custom_ffmpeg_dir.as_deref());
    let source_duration = probe_duration(ffprobe.as_deref(), &canon_target);
    let trimmed_from_start = start_seconds > 0.05;
    let is_trimmed = match source_duration {
        Some(total) => trimmed_from_start || end_seconds < (total - 0.05),
        None => true,
    };

    // Always probe audio stream layout so multi-track clips (including manual recordings
    // without an "All Audio" default track) always export a playable combined stream 0.
    let audio_titles = ffprobe
        .as_deref()
        .map(|fp| probe_audio_stream_titles(fp, &canon_target))
        .unwrap_or_default();
    let has_all_audio_stream =
        audio_titles.len() > 1 && crate::desktop_audio::is_all_audio_mix_label(&audio_titles[0]);
    let source_audio_indices: Vec<usize> = if has_all_audio_stream {
        (1..audio_titles.len()).collect()
    } else {
        (0..audio_titles.len()).collect()
    };
    let build_all_audio_mix = source_audio_indices.len() > 1
        && (!has_all_audio_stream || has_audio_edits || has_speed || has_fade || is_trimmed);
    let needs_audio_reencode =
        needs_audio_reencode || is_trimmed || build_all_audio_mix;

    // Trimming from a non-zero start time with `-c:v copy` snaps video to an earlier keyframe,
    // creating negative-PTS MP4 edit lists that cause external players to stutter, repeat, or
    // blank the opening audio. Re-encoding on GPU (~0.5-1.5s) makes cuts frame-exact at 0.000s.
    let video_fc = if video_fc.is_some() {
        video_fc
    } else if trimmed_from_start {
        Some("[0:v]setpts=PTS-STARTPTS[vout]".to_string())
    } else {
        None
    };

    let build_audio_fx_chain = |vol: Option<f64>| -> String {
        // Normalize timestamps and AAC priming samples to exact 0.000s so audio never
        // repeats, stutters, or starts blank in Windows Media Player, Discord, or browsers.
        let mut parts: Vec<String> = vec![
            "aresample=async=1:first_pts=0".to_string(),
            "asetpts=PTS-STARTPTS".to_string(),
        ];
        if let Some(v) = vol {
            if (v - 1.0).abs() > 0.01 {
                parts.push(format!("volume={v:.3}"));
            }
        }
        if has_speed {
            parts.push(build_atempo_chain(speed_val));
        }
        if fade_in_val > 0.05 {
            let d = fade_in_val.min(out_duration * 0.45);
            parts.push(format!("afade=t=in:st=0:d={d:.3}"));
        }
        if fade_out_val > 0.05 {
            let d = fade_out_val.min(out_duration * 0.45);
            let st = (out_duration - d).max(0.0);
            parts.push(format!("afade=t=out:st={st:.3}:d={d:.3}"));
        }
        parts.join(",")
    };

    let needs_video_reencode = video_fc.is_some();
    let hw_encoder = if needs_video_reencode {
        detect_fast_hw_h264_encoder(&ffmpeg)
    } else {
        None
    };

    let build_args = |use_hw: bool| -> Vec<String> {
        let mut args = vec!["-y".to_string()];
        if use_hw && needs_video_reencode {
            args.extend(["-hwaccel".to_string(), "auto".to_string()]);
        }
        if is_trimmed {
            // Place both -ss and -t before -i so exact input bounds are sliced cleanly
            // before speed/fade/amix filters run.
            args.extend([
                "-ss".to_string(),
                format!("{start_seconds:.3}"),
                "-t".to_string(),
                format!("{duration:.3}"),
                "-i".to_string(),
                canon_target.to_string_lossy().to_string(),
            ]);
        } else {
            args.extend([
                "-i".to_string(),
                canon_target.to_string_lossy().to_string(),
            ]);
        }

        let mut out_audio_labels: Vec<String> = Vec::new();
        if video_fc.is_some() || build_all_audio_mix {
            let mut filter_parts: Vec<String> = Vec::new();
            let video_map = if let Some(ref vfc) = video_fc {
                filter_parts.push(vfc.clone());
                "[vout]".to_string()
            } else {
                "0:v?".to_string()
            };

            if build_all_audio_mix {
                let track_count = source_audio_indices.len();
                for (slot, &src_idx) in source_audio_indices.iter().enumerate() {
                    let vol = mix_list
                        .iter()
                        .find(|m| m.index == src_idx)
                        .map(|m| m.volume.clamp(0.0, 2.0))
                        .unwrap_or(1.0);
                    let fx = build_audio_fx_chain(Some(vol));
                    filter_parts.push(format!(
                        "[0:a:{src_idx}]{fx},asplit=2[a{slot}_mix][a{slot}_out]"
                    ));
                }
                let mix_inputs: String = (0..track_count)
                    .map(|slot| format!("[a{slot}_mix]"))
                    .collect();
                filter_parts.push(format!(
                    "{mix_inputs}amix=inputs={track_count}:duration=longest:dropout_transition=0:normalize=0,alimiter=limit=0.98[amix]"
                ));
                out_audio_labels.push("MomentAudio_All".to_string());
                for &src_idx in &source_audio_indices {
                    let raw = audio_titles
                        .get(src_idx)
                        .cloned()
                        .unwrap_or_else(|| format!("Track{}", src_idx + 1));
                    out_audio_labels.push(
                        crate::desktop_audio::format_moment_audio_track_name(&raw),
                    );
                }
            }

            args.extend(["-filter_complex".to_string(), filter_parts.join(";")]);
            args.extend(["-map".to_string(), video_map]);
            if build_all_audio_mix {
                args.extend(["-map".to_string(), "[amix]".to_string()]);
                for slot in 0..source_audio_indices.len() {
                    args.extend(["-map".to_string(), format!("[a{slot}_out]")]);
                }
            } else {
                args.extend(["-map".to_string(), "0:a?".to_string()]);
            }
        } else {
            args.extend(["-map".to_string(), "0".to_string()]);
        }

        if !needs_video_reencode {
            // Instant lossless stream copy for untrimmed or end-only trims with no video FX
            args.extend(["-c:v".to_string(), "copy".to_string()]);
        } else {
            push_video_encode_args(&mut args, if use_hw { hw_encoder } else { None });
        }

        if needs_audio_reencode && (!audio_titles.is_empty() || ffprobe.is_none()) {
            if !build_all_audio_mix {
                if !audio_titles.is_empty() {
                    for idx in 0..audio_titles.len() {
                        let vol = mix_list
                            .iter()
                            .find(|m| m.index == idx)
                            .map(|m| m.volume.clamp(0.0, 2.0));
                        let fx = build_audio_fx_chain(vol);
                        if !fx.is_empty() {
                            args.extend([format!("-filter:a:{idx}"), fx]);
                        }
                    }
                } else {
                    let fx = build_audio_fx_chain(None);
                    if !fx.is_empty() {
                        args.extend(["-af".to_string(), fx]);
                    }
                }
            }
            args.extend([
                "-c:a".to_string(),
                "aac".to_string(),
                "-ar".to_string(),
                "48000".to_string(),
                "-ac".to_string(),
                "2".to_string(),
                "-b:a".to_string(),
                "192k".to_string(),
            ]);
            let final_labels: Vec<String> = if build_all_audio_mix {
                out_audio_labels.clone()
            } else {
                audio_titles
                    .iter()
                    .map(|t| crate::desktop_audio::format_moment_audio_track_name(t))
                    .collect()
            };
            for (idx, label) in final_labels.iter().enumerate() {
                args.extend([
                    format!("-disposition:a:{idx}"),
                    "default".to_string(),
                    format!("-metadata:s:a:{idx}"),
                    format!("title={label}"),
                    format!("-metadata:s:a:{idx}"),
                    format!("handler_name={label}"),
                ]);
            }
        } else {
            args.extend(["-c:a".to_string(), "copy".to_string()]);
            for (idx, title) in audio_titles.iter().enumerate() {
                let label = crate::desktop_audio::format_moment_audio_track_name(title);
                args.extend([
                    format!("-disposition:a:{idx}"),
                    "default".to_string(),
                    format!("-metadata:s:a:{idx}"),
                    format!("title={label}"),
                    format!("-metadata:s:a:{idx}"),
                    format!("handler_name={label}"),
                ]);
            }
        }

        args.extend([
            "-movflags".to_string(),
            "+faststart+use_metadata_tags".to_string(),
            write_path.to_string_lossy().to_string(),
        ]);
        args
    };

    let run_ffmpeg = |args: &[String]| -> Result<std::process::Output, String> {
        let mut cmd = Command::new(&ffmpeg);
        cmd.args(args);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.output()
            .map_err(|e| format!("Failed to run FFmpeg trim: {e}"))
    };

    let mut out = run_ffmpeg(&build_args(hw_encoder.is_some()))?;
    // If GPU hwaccel/encoder rejects an unusual clip, transparently fall back to fast CPU libx264.
    if !out.status.success() && needs_video_reencode && hw_encoder.is_some() {
        let _ = fs::remove_file(&write_path);
        out = run_ffmpeg(&build_args(false))?;
    }
    if let Some(ref cap) = caption_spec {
        let _ = fs::remove_file(&cap.temp_file);
    }
    if !out.status.success() {
        let _ = fs::remove_file(&write_path);
        let err = String::from_utf8_lossy(&out.stderr);
        let msg = format!("Failed to snip clip: {}", err.trim());
        crate::telemetry::report_error("clips.trim", &msg);
        return Err(msg);
    }

    // Preserve & shift bookmarks that fall inside the trimmed range, and preserve detected game tag.
    let orig_bms = crate::library::get_clip_bookmarks(&canon_target.to_string_lossy());
    let orig_game = crate::library::get_clip_game(&canon_target.to_string_lossy()).or_else(|| {
        canon_target
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(crate::desktop_audio::detect_game_from_filename)
    });
    let shifted_bms: Vec<f64> = orig_bms
        .into_iter()
        .filter(|&t| t >= start_seconds && t <= end_seconds)
        .map(|t| ((t - start_seconds) / speed_val).max(0.0))
        .collect();

    if replace {
        if let Err(e) = fs::rename(&write_path, &final_path) {
            let _ = fs::copy(&write_path, &final_path)
                .map_err(|copy_err| format!("Failed to replace clip: {e} / {copy_err}"))?;
            let _ = fs::remove_file(&write_path);
        }
        // Invalidate cached thumbnail and audio tracks for the replaced file
        if let Some(file_name) = final_path.file_name().map(|n| n.to_string_lossy().to_string()) {
            let _ = fs::remove_file(thumbnails_dir().join(format!("{file_name}_960.jpg")));
            let _ = fs::remove_file(thumbnails_dir().join(format!("{file_name}.jpg")));
            if let Ok(entries) = fs::read_dir(audio_cache_dir()) {
                let prefix_track = format!("{file_name}_track_");
                let prefix_meta = format!("{file_name}_tracks_");
                for entry in entries.flatten() {
                    let fname = entry.file_name().to_string_lossy().to_string();
                    if fname.starts_with(&prefix_track) || fname.starts_with(&prefix_meta) {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
        }
        let _ = crate::library::set_clip_bookmarks_inner(&final_path.to_string_lossy(), shifted_bms);
    } else if !shifted_bms.is_empty() {
        let _ = crate::library::set_clip_bookmarks_inner(&final_path.to_string_lossy(), shifted_bms);
    }
    if let Some(game) = orig_game {
        let _ = crate::library::set_clip_game_inner(&final_path.to_string_lossy(), &game);
    }

    Ok(final_path.to_string_lossy().to_string())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn export_clip_for_discord(
    path: String,
    max_mb: u32,
    start_seconds: Option<f64>,
    end_seconds: Option<f64>,
    audio_mix: Option<Vec<AudioTrackEdit>>,
    motion_blur: Option<String>,
    aspect_mode: Option<String>,
    speed: Option<f64>,
    fade_in: Option<f64>,
    fade_out: Option<f64>,
    caption_text: Option<String>,
    caption_position: Option<String>,
    caption_color: Option<String>,
    caption_size: Option<u32>,
    copy_to_clipboard: Option<bool>,
) -> Result<ExportClipResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::config::check_clips_storage_limit()?;

        let clips_root = resolve_clips_dir();
        let canon_target = validate_clip_path(&path)?;
        let cfg = load_config();
        let ffmpeg = locate_binary("ffmpeg", cfg.custom_ffmpeg_dir.as_deref())
            .ok_or_else(|| "FFmpeg not found.".to_string())?;
        let ffprobe = locate_binary("ffprobe", cfg.custom_ffmpeg_dir.as_deref());

        let src_dur = probe_duration(ffprobe.as_deref(), &canon_target).unwrap_or(30.0);
        let start = start_seconds.unwrap_or(0.0).max(0.0);
        let end = end_seconds.unwrap_or(src_dur).min(src_dur.max(start + 0.2));
        let duration = (end - start).max(0.2);
        let is_trimmed = start > 0.05 || end < (src_dur - 0.05);

        let speed_val = speed.unwrap_or(1.0).clamp(0.25, 4.0);
        let has_speed = (speed_val - 1.0).abs() > 0.01;
        let out_duration = (duration / speed_val).max(0.2);
        let fade_in_val = fade_in.unwrap_or(0.0).clamp(0.0, 5.0);
        let fade_out_val = fade_out.unwrap_or(0.0).clamp(0.0, 5.0);

        let clamped_mb = max_mb.clamp(4, 500);
        // Reserve 8% headroom for MP4 muxer overhead & VBR peaks so Discord accepts the upload cleanly.
        let target_bytes = (clamped_mb as f64) * 1024.0 * 1024.0 * 0.92;
        let total_kbps = (target_bytes * 8.0 / 1000.0) / out_duration;
        let audio_kbps: u32 = if total_kbps < 1100.0 { 96 } else { 128 };
        let video_kbps = ((total_kbps - audio_kbps as f64).clamp(180.0, 24000.0)).round() as u32;

        // Auto-downscale if bitrate is tight and no explicit aspect crop was selected, keeping image sharp.
        let extra_scale = if aspect_mode.as_deref().unwrap_or("original") == "original" {
            if video_kbps < 650 {
                Some("scale=-2:'min(ih,480)':flags=fast_bilinear")
            } else if video_kbps < 1800 {
                Some("scale=-2:'min(ih,720)':flags=fast_bilinear")
            } else {
                None
            }
        } else {
            None
        };

        let caption_spec = build_caption_drawtext(
            caption_text.as_deref(),
            caption_position.as_deref(),
            caption_color.as_deref(),
            caption_size,
        );
        let blur_filter = match motion_blur.as_deref() {
            Some("light") => Some("tmix=frames=3:weights='1 2 1'"),
            Some("strong") => Some("tmix=frames=5:weights='1 2 4 2 1'"),
            _ => None,
        };
        let video_fc = build_video_filter_complex(
            blur_filter,
            aspect_mode.as_deref(),
            speed_val,
            fade_in_val,
            fade_out_val,
            out_duration,
            caption_spec.as_ref().map(|c| c.filter.as_str()),
            extra_scale,
        );

        let audio_titles = ffprobe
            .as_deref()
            .map(|fp| probe_audio_stream_titles(fp, &canon_target))
            .unwrap_or_default();
        let mix_list = audio_mix.unwrap_or_default();
        let has_all_audio_stream =
        audio_titles.len() > 1 && crate::desktop_audio::is_all_audio_mix_label(&audio_titles[0]);
        let source_audio_indices: Vec<usize> = if has_all_audio_stream {
            (1..audio_titles.len()).collect()
        } else {
            (0..audio_titles.len()).collect()
        };

        let edits_dir = clips_root.join("Edits");
        fs::create_dir_all(&edits_dir)
            .map_err(|e| format!("Failed to create Edits subfolder: {e}"))?;
        let stem = canon_target
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "clip".to_string());
        let ts = Local::now().format("%H-%M-%S").to_string();
        let out_path = edits_dir.join(format!("{stem}_discord_{clamped_mb}mb_{ts}.mp4"));

        let hw_encoder = detect_fast_hw_h264_encoder(&ffmpeg);
        let build_args = |use_hw: bool| -> Vec<String> {
            let mut args = vec!["-y".to_string()];
            if use_hw {
                args.extend(["-hwaccel".to_string(), "auto".to_string()]);
            }
            if is_trimmed {
                args.extend([
                    "-ss".to_string(),
                    format!("{start:.3}"),
                    "-t".to_string(),
                    format!("{duration:.3}"),
                    "-i".to_string(),
                    canon_target.to_string_lossy().to_string(),
                ]);
            } else {
                args.extend([
                    "-i".to_string(),
                    canon_target.to_string_lossy().to_string(),
                ]);
            }

            let mut filter_parts: Vec<String> = Vec::new();
            let video_map = if let Some(ref vfc) = video_fc {
                filter_parts.push(vfc.clone());
                "[vout]".to_string()
            } else if is_trimmed {
                filter_parts.push("[0:v]setpts=PTS-STARTPTS[vout]".to_string());
                "[vout]".to_string()
            } else {
                "0:v:0".to_string()
            };

            let mut audio_fx: Vec<String> = Vec::new();
            if has_speed {
                audio_fx.push(build_atempo_chain(speed_val));
            }
            if fade_in_val > 0.05 {
                let d = fade_in_val.min(out_duration * 0.45);
                audio_fx.push(format!("afade=t=in:st=0:d={d:.3}"));
            }
            if fade_out_val > 0.05 {
                let d = fade_out_val.min(out_duration * 0.45);
                let st = (out_duration - d).max(0.0);
                audio_fx.push(format!("afade=t=out:st={st:.3}:d={d:.3}"));
            }
            let audio_fx_str = audio_fx.join(",");

            // Always mix all source tracks into a single stereo track for Discord so every
            // app/mic track (e.g. Spotify + Discord + Mic) is heard together with clean 0.000s PTS.
            let audio_map = if source_audio_indices.len() > 1 {
                let track_count = source_audio_indices.len();
                for (slot, &src_idx) in source_audio_indices.iter().enumerate() {
                    let vol = mix_list
                        .iter()
                        .find(|m| m.index == src_idx)
                        .map(|m| m.volume.clamp(0.0, 2.0))
                        .unwrap_or(1.0);
                    let extra = if audio_fx_str.is_empty() {
                        String::new()
                    } else {
                        format!(",{audio_fx_str}")
                    };
                    filter_parts.push(format!(
                        "[0:a:{src_idx}]aresample=async=1:first_pts=0,asetpts=PTS-STARTPTS,volume={vol:.3}{extra}[ad{slot}]"
                    ));
                }
                let inputs: String = (0..track_count)
                    .map(|slot| format!("[ad{slot}]"))
                    .collect();
                filter_parts.push(format!(
                    "{inputs}amix=inputs={track_count}:duration=longest:dropout_transition=0:normalize=0,alimiter=limit=0.98[aout]"
                ));
                Some("[aout]".to_string())
            } else if let Some(&src_idx) = source_audio_indices.first() {
                let vol = mix_list
                    .iter()
                    .find(|m| m.index == src_idx)
                    .map(|m| m.volume.clamp(0.0, 2.0))
                    .unwrap_or(1.0);
                let mut parts: Vec<String> = vec![
                    "aresample=async=1:first_pts=0".to_string(),
                    "asetpts=PTS-STARTPTS".to_string(),
                ];
                if (vol - 1.0).abs() > 0.01 {
                    parts.push(format!("volume={vol:.3}"));
                }
                if !audio_fx_str.is_empty() {
                    parts.push(audio_fx_str.clone());
                }
                filter_parts.push(format!("[0:a:{src_idx}]{}[aout]", parts.join(",")));
                Some("[aout]".to_string())
            } else {
                None
            };

            if !filter_parts.is_empty() {
                args.extend(["-filter_complex".to_string(), filter_parts.join(";")]);
            }
            args.extend(["-map".to_string(), video_map]);
            if let Some(amap) = audio_map {
                args.extend(["-map".to_string(), amap]);
            }

            push_bitrate_video_encode_args(&mut args, if use_hw { hw_encoder } else { None }, video_kbps);
            args.extend([
                "-c:a".to_string(),
                "aac".to_string(),
                "-ar".to_string(),
                "48000".to_string(),
                "-ac".to_string(),
                "2".to_string(),
                "-b:a".to_string(),
                format!("{audio_kbps}k"),
                "-movflags".to_string(),
                "+faststart".to_string(),
                out_path.to_string_lossy().to_string(),
            ]);
            args
        };

        let run_ffmpeg = |args: &[String]| -> Result<std::process::Output, String> {
            let mut cmd = Command::new(&ffmpeg);
            cmd.args(args);
            #[cfg(target_os = "windows")]
            cmd.creation_flags(CREATE_NO_WINDOW);
            cmd.output()
                .map_err(|e| format!("Failed to run Discord export: {e}"))
        };

        let mut out = run_ffmpeg(&build_args(hw_encoder.is_some()))?;
        if !out.status.success() && hw_encoder.is_some() {
            let _ = fs::remove_file(&out_path);
            out = run_ffmpeg(&build_args(false))?;
        }
        if let Some(ref cap) = caption_spec {
            let _ = fs::remove_file(&cap.temp_file);
        }
        if !out.status.success() {
            let _ = fs::remove_file(&out_path);
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("Discord export failed: {}", err.trim()));
        }

        let size_bytes = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
        if let Some(game) = crate::library::get_clip_game(&canon_target.to_string_lossy()).or_else(
            || {
                canon_target
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(crate::desktop_audio::detect_game_from_filename)
            },
        ) {
            let _ = crate::library::set_clip_game_inner(&out_path.to_string_lossy(), &game);
        }
        let copied = if copy_to_clipboard.unwrap_or(true) {
            copy_file_to_clipboard_sync(&out_path).is_ok()
        } else {
            false
        };

        Ok(ExportClipResult {
            path: out_path.to_string_lossy().to_string(),
            size_bytes,
            copied_to_clipboard: copied,
        })
    })
    .await
    .map_err(|e| format!("Discord export task failed: {e}"))?
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn export_clip_as_gif(
    path: String,
    start_seconds: f64,
    end_seconds: f64,
    fps: Option<u32>,
    width: Option<u32>,
    speed: Option<f64>,
    aspect_mode: Option<String>,
    caption_text: Option<String>,
    caption_position: Option<String>,
    caption_color: Option<String>,
    caption_size: Option<u32>,
    copy_to_clipboard: Option<bool>,
) -> Result<ExportClipResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !start_seconds.is_finite() || !end_seconds.is_finite() || end_seconds <= start_seconds + 0.1 {
            return Err("Invalid GIF range.".into());
        }
        crate::config::check_clips_storage_limit()?;

        let clips_root = resolve_clips_dir();
        let canon_target = validate_clip_path(&path)?;
        let cfg = load_config();
        let ffmpeg = locate_binary("ffmpeg", cfg.custom_ffmpeg_dir.as_deref())
            .ok_or_else(|| "FFmpeg not found.".to_string())?;

        let speed_val = speed.unwrap_or(1.0).clamp(0.25, 4.0);
        let raw_duration = (end_seconds - start_seconds).max(0.2);
        // Cap GIF output length to 20s so files stay crisp and shareable.
        let duration = raw_duration.min(20.0 * speed_val);
        let gif_fps = fps.unwrap_or(15).clamp(8, 30);
        let gif_w = width.unwrap_or(480).clamp(240, 960);

        let caption_spec = build_caption_drawtext(
            caption_text.as_deref(),
            caption_position.as_deref(),
            caption_color.as_deref(),
            caption_size,
        );

        let mut base_fc = build_video_filter_complex(
            None,
            aspect_mode.as_deref(),
            speed_val,
            0.0,
            0.0,
            duration / speed_val,
            caption_spec.as_ref().map(|c| c.filter.as_str()),
            None,
        )
        .unwrap_or_else(|| "[0:v]null[vout]".to_string());

        base_fc.push_str(&format!(
            ";[vout]fps={gif_fps},scale={gif_w}:-1:flags=lanczos,split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=3[gifout]"
        ));

        let edits_dir = clips_root.join("Edits");
        fs::create_dir_all(&edits_dir)
            .map_err(|e| format!("Failed to create Edits subfolder: {e}"))?;
        let stem = canon_target
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "clip".to_string());
        let ts = Local::now().format("%H-%M-%S").to_string();
        let out_path = edits_dir.join(format!("{stem}_{ts}.gif"));

        let mut cmd = Command::new(&ffmpeg);
        cmd.args([
            "-y",
            "-ss",
            &format!("{start_seconds:.3}"),
            "-i",
            &canon_target.to_string_lossy(),
            "-t",
            &format!("{duration:.3}"),
            "-filter_complex",
            &base_fc,
            "-map",
            "[gifout]",
            "-loop",
            "0",
            &out_path.to_string_lossy(),
        ]);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let out = cmd
            .output()
            .map_err(|e| format!("Failed to run GIF export: {e}"))?;
        if let Some(ref cap) = caption_spec {
            let _ = fs::remove_file(&cap.temp_file);
        }
        if !out.status.success() {
            let _ = fs::remove_file(&out_path);
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("GIF export failed: {}", err.trim()));
        }

        let size_bytes = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
        if let Some(game) = crate::library::get_clip_game(&canon_target.to_string_lossy()).or_else(
            || {
                canon_target
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(crate::desktop_audio::detect_game_from_filename)
            },
        ) {
            let _ = crate::library::set_clip_game_inner(&out_path.to_string_lossy(), &game);
        }
        let copied = if copy_to_clipboard.unwrap_or(true) {
            copy_file_to_clipboard_sync(&out_path).is_ok()
        } else {
            false
        };

        Ok(ExportClipResult {
            path: out_path.to_string_lossy().to_string(),
            size_bytes,
            copied_to_clipboard: copied,
        })
    })
    .await
    .map_err(|e| format!("GIF export task failed: {e}"))?
}

#[derive(Debug, Clone, Serialize)]
pub struct PendingMigrationInfo {
    pub source_dir: String,
    pub target_dir: String,
    pub file_count: usize,
    pub folder_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct PendingMigrations {
    pub clips: Option<PendingMigrationInfo>,
    pub screenshots: Option<PendingMigrationInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MigrationResult {
    pub moved_files: usize,
    pub moved_folders: usize,
    pub failed_files: usize,
    pub source_dir: String,
    pub target_dir: String,
    pub error_sample: Option<String>,
}

const CLIP_MIGRATION_EXTS: &[&str] = &["mp4", "mkv", "mov", "webm"];
const SCREENSHOT_MIGRATION_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp"];

fn normalize_dir_key(p: &Path) -> String {
    let raw = fs::canonicalize(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .to_string();
    raw.trim()
        .trim_start_matches(r"\\?\")
        .trim_end_matches(|c| c == '\\' || c == '/')
        .to_ascii_lowercase()
}

pub fn same_dir_path(a: &Path, b: &Path) -> bool {
    normalize_dir_key(a) == normalize_dir_key(b)
}

fn is_path_inside_or_same(candidate: &Path, target: &Path) -> bool {
    let cand_key = normalize_dir_key(candidate);
    let tgt_key = normalize_dir_key(target);
    if cand_key == tgt_key {
        return true;
    }
    tgt_key.starts_with(&format!("{cand_key}\\")) || tgt_key.starts_with(&format!("{cand_key}/"))
}

fn has_matching_ext(path: &Path, exts: &[&str]) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if name.starts_with('.') {
        return false;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    exts.iter().any(|e| *e == ext)
}

fn collect_migratable_media(
    source_dir: &Path,
    target_dir: &Path,
    exts: &[&str],
    skip_screenshots_subdir: bool,
) -> (Vec<(PathBuf, Option<String>)>, usize) {
    let mut files: Vec<(PathBuf, Option<String>)> = Vec::new();
    let mut folder_count = 0usize;

    if !source_dir.is_dir() || same_dir_path(source_dir, target_dir) {
        return (files, 0);
    }

    let Ok(root_entries) = fs::read_dir(source_dir) else {
        return (files, 0);
    };

    for entry in root_entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_file() {
            if meta.len() > 0 && has_matching_ext(&path, exts) {
                files.push((path, None));
            }
        } else if ft.is_dir() {
            let sub_name = entry.file_name().to_string_lossy().to_string();
            if sub_name.starts_with('.') {
                continue;
            }
            if skip_screenshots_subdir && sub_name.eq_ignore_ascii_case("Screenshots") {
                continue;
            }
            // Never recurse into target_dir if user chose a subfolder inside source_dir.
            if is_path_inside_or_same(&path, target_dir) {
                continue;
            }
            let Ok(sub_entries) = fs::read_dir(&path) else {
                continue;
            };
            let mut sub_has_media = false;
            for sub_entry in sub_entries.flatten() {
                let sp = sub_entry.path();
                let Ok(smeta) = fs::symlink_metadata(&sp) else {
                    continue;
                };
                if smeta.file_type().is_file() && smeta.len() > 0 && has_matching_ext(&sp, exts) {
                    files.push((sp, Some(sub_name.clone())));
                    sub_has_media = true;
                }
            }
            if sub_has_media {
                folder_count += 1;
            }
        }
    }

    (files, folder_count)
}

pub fn has_migratable_clips(source_dir: &Path, target_dir: &Path) -> bool {
    let (files, _) = collect_migratable_media(source_dir, target_dir, CLIP_MIGRATION_EXTS, true);
    !files.is_empty()
}

pub fn has_migratable_screenshots(source_dir: &Path, target_dir: &Path) -> bool {
    let (files, _) =
        collect_migratable_media(source_dir, target_dir, SCREENSHOT_MIGRATION_EXTS, false);
    !files.is_empty()
}

fn unique_dest_path_reserved(
    dest_dir: &Path,
    file_name: &std::ffi::OsStr,
    reserved: &mut std::collections::HashSet<String>,
) -> PathBuf {
    let base = dest_dir.join(file_name);
    let base_key = base.to_string_lossy().to_ascii_lowercase();
    if !base.exists() && reserved.insert(base_key) {
        return base;
    }
    let p = Path::new(file_name);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for i in 1..10000 {
        let cand = dest_dir.join(format!("{stem}_{i}{ext}"));
        let key = cand.to_string_lossy().to_ascii_lowercase();
        if !cand.exists() && reserved.insert(key) {
            return cand;
        }
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let fallback = dest_dir.join(format!("{stem}_{ts}{ext}"));
    reserved.insert(fallback.to_string_lossy().to_ascii_lowercase());
    fallback
}

/// Fast non-blocking source removal after a verified cross-volume copy:
/// removes directly, or stages to a hidden temp name and cleans up in the background
/// so migration never stalls waiting on transient Explorer/Defender locks.
fn remove_migrated_source_fast(src: &Path) -> Result<(), String> {
    clear_readonly_flag(src);
    match fs::remove_file(src) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => {}
    }
    if let Some(parent) = src.parent() {
        static DEL_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = DEL_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let orig = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file");
        let hidden = parent.join(format!(".moment_del_{seq}_{orig}.tmp"));
        if fs::rename(src, &hidden).is_ok() {
            if fs::remove_file(&hidden).is_err() {
                std::thread::spawn(move || {
                    for _ in 0..60 {
                        std::thread::sleep(std::time::Duration::from_secs(2));
                        match fs::remove_file(&hidden) {
                            Ok(()) => break,
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                            Err(_) => {}
                        }
                    }
                });
            }
            return Ok(());
        }
    }
    Err("Original file is locked by another program.".into())
}

fn fast_copy_preserving_mtime(src: &Path, dst: &Path) -> Result<u64, String> {
    use std::io::{Read, Write};

    let meta = fs::metadata(src).map_err(|e| format!("Failed to read source metadata: {e}"))?;
    let expected_len = meta.len();
    let mtime = meta.modified().ok();

    let mut reader = fs::File::open(src).map_err(|e| format!("Failed to open source: {e}"))?;
    let mut writer =
        fs::File::create(dst).map_err(|e| format!("Failed to create destination: {e}"))?;

    // 2 MiB buffer saturates NVMe/SSD throughput on cross-drive moves.
    let mut buf = vec![0u8; 2 * 1024 * 1024];
    let mut copied = 0u64;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Failed reading source: {e}"))?;
        if n == 0 {
            break;
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| format!("Failed writing destination: {e}"))?;
        copied += n as u64;
    }
    if let Some(t) = mtime {
        let _ = writer.set_modified(t);
    }
    drop(writer);
    drop(reader);

    if copied != expected_len {
        return Err("Incomplete file copy during migration.".into());
    }
    Ok(copied)
}

fn move_media_file_to_target(src: &Path, final_dst: &Path) -> Result<PathBuf, String> {
    let dest_dir = final_dst
        .parent()
        .ok_or_else(|| "Invalid destination path.".to_string())?;

    // Fast path: atomic same-volume rename (instant & preserves timestamps)
    if fs::rename(src, final_dst).is_ok() {
        return Ok(final_dst.to_path_buf());
    }

    // Cross-volume fallback: fast buffered copy preserving mtime -> atomic rename -> fast source delete
    static MIG_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = MIG_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_dst = dest_dir.join(format!(".moment_mig_{seq}.tmp"));

    if let Err(e) = fast_copy_preserving_mtime(src, &tmp_dst) {
        let _ = fs::remove_file(&tmp_dst);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp_dst, final_dst) {
        let _ = fs::remove_file(&tmp_dst);
        return Err(format!("Failed to finalize migrated file: {e}"));
    }
    if let Err(e) = remove_migrated_source_fast(src) {
        return Err(format!("Copied file, but could not remove original: {e}"));
    }
    Ok(final_dst.to_path_buf())
}

fn execute_parallel_migration(
    jobs: Vec<(PathBuf, PathBuf, Option<String>)>,
    max_workers: usize,
) -> (Vec<(String, String)>, std::collections::HashSet<String>, usize, Option<String>) {
    let mut moved_pairs: Vec<(String, String)> = Vec::with_capacity(jobs.len());
    let mut touched_folders: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut failed_files = 0usize;
    let mut error_sample: Option<String> = None;

    if jobs.is_empty() {
        return (moved_pairs, touched_folders, failed_files, error_sample);
    }

    // Pre-create all unique destination directories once before spawning workers.
    let mut created_dirs = std::collections::HashSet::<PathBuf>::new();
    for (_, dst, _) in &jobs {
        if let Some(parent) = dst.parent() {
            if created_dirs.insert(parent.to_path_buf()) {
                let _ = fs::create_dir_all(parent);
            }
        }
    }

    let workers = jobs.len().min(max_workers.max(1));
    if workers <= 1 {
        for (src, dst, sub_opt) in jobs {
            match move_media_file_to_target(&src, &dst) {
                Ok(final_dst) => {
                    if let Some(sub) = sub_opt {
                        touched_folders.insert(sub);
                    }
                    moved_pairs.push((
                        src.to_string_lossy().to_string(),
                        final_dst.to_string_lossy().to_string(),
                    ));
                }
                Err(e) => {
                    failed_files += 1;
                    if error_sample.is_none() {
                        error_sample = Some(e);
                    }
                }
            }
        }
        return (moved_pairs, touched_folders, failed_files, error_sample);
    }

    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<Vec<Result<(String, String, Option<String>), String>>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            handles.push(s.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let i = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= jobs.len() {
                        break;
                    }
                    let (ref src, ref dst, ref sub_opt) = jobs[i];
                    match move_media_file_to_target(src, dst) {
                        Ok(final_dst) => local.push(Ok((
                            src.to_string_lossy().to_string(),
                            final_dst.to_string_lossy().to_string(),
                            sub_opt.clone(),
                        ))),
                        Err(e) => local.push(Err(e)),
                    }
                }
                local
            }));
        }
        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .collect()
    });

    for chunk in results {
        for item in chunk {
            match item {
                Ok((old_p, new_p, sub_opt)) => {
                    if let Some(sub) = sub_opt {
                        touched_folders.insert(sub);
                    }
                    moved_pairs.push((old_p, new_p));
                }
                Err(e) => {
                    failed_files += 1;
                    if error_sample.is_none() {
                        error_sample = Some(e);
                    }
                }
            }
        }
    }

    (moved_pairs, touched_folders, failed_files, error_sample)
}

#[tauri::command]
pub async fn get_pending_migrations() -> PendingMigrations {
    tauri::async_runtime::spawn_blocking(|| {
        let mut cfg = load_config();
        let mut cfg_dirty = false;

        let cur_clips_dir = cfg
            .clips_dir
            .as_ref()
            .map(PathBuf::from)
            .unwrap_or_else(default_clips_dir);
        let cur_shots_dir = crate::screenshots::screenshots_dir();

        let clips = match cfg.previous_clips_dir.clone() {
            Some(prev_str) => {
                let prev = PathBuf::from(&prev_str);
                let (files, folders) =
                    collect_migratable_media(&prev, &cur_clips_dir, CLIP_MIGRATION_EXTS, true);
                if files.is_empty() {
                    cfg.previous_clips_dir = None;
                    cfg_dirty = true;
                    None
                } else {
                    Some(PendingMigrationInfo {
                        source_dir: prev_str,
                        target_dir: cur_clips_dir.to_string_lossy().to_string(),
                        file_count: files.len(),
                        folder_count: folders,
                    })
                }
            }
            None => None,
        };

        let screenshots = match cfg.previous_screenshots_dir.clone() {
            Some(prev_str) => {
                let prev = PathBuf::from(&prev_str);
                let (files, folders) = collect_migratable_media(
                    &prev,
                    &cur_shots_dir,
                    SCREENSHOT_MIGRATION_EXTS,
                    false,
                );
                if files.is_empty() {
                    cfg.previous_screenshots_dir = None;
                    cfg_dirty = true;
                    None
                } else {
                    Some(PendingMigrationInfo {
                        source_dir: prev_str,
                        target_dir: cur_shots_dir.to_string_lossy().to_string(),
                        file_count: files.len(),
                        folder_count: folders,
                    })
                }
            }
            None => None,
        };

        if cfg_dirty {
            let _ = crate::config::save_config(&cfg);
        }

        PendingMigrations { clips, screenshots }
    })
    .await
    .unwrap_or(PendingMigrations {
        clips: None,
        screenshots: None,
    })
}

#[tauri::command]
pub async fn migrate_clips_storage(app: AppHandle) -> Result<MigrationResult, String> {
    let active_recording: Option<PathBuf> = app
        .try_state::<crate::recorder::RecorderState>()
        .and_then(|st| {
            st.inner.lock().ok().and_then(|g| {
                if g.mode == crate::recorder::RecorderMode::Recording {
                    g.current_output
                        .as_ref()
                        .and_then(|p| fs::canonicalize(p).ok().or_else(|| Some(p.clone())))
                } else {
                    None
                }
            })
        });

    tauri::async_runtime::spawn_blocking(move || -> Result<MigrationResult, String> {
        let mut cfg = load_config();
        let Some(prev_str) = cfg.previous_clips_dir.clone() else {
            return Err("No previous clips folder to migrate from.".into());
        };
        let source_dir = PathBuf::from(&prev_str);
        let target_dir = resolve_clips_dir();

        if same_dir_path(&source_dir, &target_dir) {
            cfg.previous_clips_dir = None;
            let _ = crate::config::save_config(&cfg);
            return Err("Clips are already in the current storage folder.".into());
        }

        let (files, _) =
            collect_migratable_media(&source_dir, &target_dir, CLIP_MIGRATION_EXTS, true);
        let mut reserved = std::collections::HashSet::<String>::new();
        let mut jobs: Vec<(PathBuf, PathBuf, Option<String>)> = Vec::with_capacity(files.len());
        let mut skipped_active = 0usize;
        let mut skipped_err: Option<String> = None;

        for (src, sub_opt) in files {
            if let Some(ref active) = active_recording {
                let canon_src = fs::canonicalize(&src).unwrap_or_else(|_| src.clone());
                if &canon_src == active {
                    skipped_active += 1;
                    if skipped_err.is_none() {
                        skipped_err = Some("Skipped a file that is actively being recorded.".into());
                    }
                    continue;
                }
            }
            let Some(fname) = src.file_name() else {
                continue;
            };
            let dest_dir = match &sub_opt {
                Some(sub) => target_dir.join(sub),
                None => target_dir.clone(),
            };
            let final_dst = unique_dest_path_reserved(&dest_dir, fname, &mut reserved);
            jobs.push((src, final_dst, sub_opt));
        }

        let (moved_pairs, touched_folders, worker_failed, worker_err) =
            execute_parallel_migration(jobs, 4);
        let failed_files = skipped_active + worker_failed;
        let error_sample = skipped_err.or(worker_err);

        // Remove source subfolders that are now completely empty after migration.
        for sub in &touched_folders {
            let old_sub = source_dir.join(sub);
            let _ = fs::remove_dir(&old_sub);
        }

        if !moved_pairs.is_empty() {
            let _ = crate::library::remap_paths(&moved_pairs);
        }

        if failed_files == 0 {
            cfg.previous_clips_dir = None;
            let _ = crate::config::save_config(&cfg);
        }

        Ok(MigrationResult {
            moved_files: moved_pairs.len(),
            moved_folders: touched_folders.len(),
            failed_files,
            source_dir: prev_str,
            target_dir: target_dir.to_string_lossy().to_string(),
            error_sample,
        })
    })
    .await
    .map_err(|e| format!("Clip migration task failed: {e}"))?
}

#[tauri::command]
pub async fn migrate_screenshots_storage() -> Result<MigrationResult, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<MigrationResult, String> {
        let mut cfg = load_config();
        let Some(prev_str) = cfg.previous_screenshots_dir.clone() else {
            return Err("No previous screenshots folder to migrate from.".into());
        };
        let source_dir = PathBuf::from(&prev_str);
        let target_dir = crate::screenshots::screenshots_dir();

        if same_dir_path(&source_dir, &target_dir) {
            cfg.previous_screenshots_dir = None;
            let _ = crate::config::save_config(&cfg);
            return Err("Screenshots are already in the current storage folder.".into());
        }

        let (files, _) = collect_migratable_media(
            &source_dir,
            &target_dir,
            SCREENSHOT_MIGRATION_EXTS,
            false,
        );
        let mut reserved = std::collections::HashSet::<String>::new();
        let mut jobs: Vec<(PathBuf, PathBuf, Option<String>)> = Vec::with_capacity(files.len());

        for (src, sub_opt) in files {
            let Some(fname) = src.file_name() else {
                continue;
            };
            let dest_dir = match &sub_opt {
                Some(sub) => target_dir.join(sub),
                None => target_dir.clone(),
            };
            let final_dst = unique_dest_path_reserved(&dest_dir, fname, &mut reserved);
            jobs.push((src, final_dst, sub_opt));
        }

        let (moved_pairs, touched_folders, failed_files, error_sample) =
            execute_parallel_migration(jobs, 8);

        for sub in &touched_folders {
            let old_sub = source_dir.join(sub);
            let _ = fs::remove_dir(&old_sub);
        }

        if !moved_pairs.is_empty() {
            let _ = crate::library::remap_paths(&moved_pairs);
        }

        if failed_files == 0 {
            cfg.previous_screenshots_dir = None;
            let _ = crate::config::save_config(&cfg);
        }

        Ok(MigrationResult {
            moved_files: moved_pairs.len(),
            moved_folders: touched_folders.len(),
            failed_files,
            source_dir: prev_str,
            target_dir: target_dir.to_string_lossy().to_string(),
            error_sample,
        })
    })
    .await
    .map_err(|e| format!("Screenshot migration task failed: {e}"))?
}
