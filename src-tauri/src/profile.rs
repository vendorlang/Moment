use crate::config::{app_data_dir, default_clips_dir, load_config};
use crate::screenshots::screenshots_dir;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CaptureTotals {
    #[serde(default)]
    pub total_clips_captured: u64,
    #[serde(default)]
    pub total_screenshots_captured: u64,
}

static TOTALS_LOCK: Mutex<()> = Mutex::new(());

fn totals_path() -> PathBuf {
    app_data_dir().join("profile.json")
}

fn count_media_files_in_dir(dir: &Path, exts: &[&str]) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut count = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if exts.iter().any(|allowed| *allowed == ext) {
            count += 1;
        }
    }
    count
}

fn current_clips_on_disk() -> u64 {
    let cfg = load_config();
    let clips_root = cfg
        .clips_dir
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(default_clips_dir);
    let video_exts = ["mp4", "mkv", "mov", "webm"];
    let mut total = count_media_files_in_dir(&clips_root, &video_exts);
    if let Ok(entries) = fs::read_dir(&clips_root) {
        for entry in entries.flatten() {
            let sub = entry.path();
            let Ok(meta) = fs::symlink_metadata(&sub) else {
                continue;
            };
            if !meta.file_type().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name.eq_ignore_ascii_case("Screenshots") {
                continue;
            }
            total += count_media_files_in_dir(&sub, &video_exts);
        }
    }
    total
}

fn current_screenshots_on_disk() -> u64 {
    let shots_root = screenshots_dir();
    count_media_files_in_dir(&shots_root, &["png", "jpg", "jpeg", "webp", "bmp"])
}

fn load_totals_unlocked() -> CaptureTotals {
    let path = totals_path();
    let mut totals = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<CaptureTotals>(&raw).ok())
        .unwrap_or_default();

    let mut dirty = !path.exists();

    let disk_clips = current_clips_on_disk();
    if disk_clips > totals.total_clips_captured {
        totals.total_clips_captured = disk_clips;
        dirty = true;
    }
    let disk_shots = current_screenshots_on_disk();
    if disk_shots > totals.total_screenshots_captured {
        totals.total_screenshots_captured = disk_shots;
        dirty = true;
    }

    if dirty {
        let _ = save_totals_unlocked(&totals);
    }
    totals
}

fn save_totals_unlocked(totals: &CaptureTotals) -> Result<(), String> {
    let path = totals_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create profile directory: {e}"))?;
    }
    let json = serde_json::to_string_pretty(totals)
        .map_err(|e| format!("Failed to serialize capture totals: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, &json).map_err(|e| format!("Failed to write capture totals: {e}"))?;
    if fs::rename(&tmp, &path).is_err() {
        fs::write(&path, &json).map_err(|e| format!("Failed to save capture totals: {e}"))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

/// Increment the lifetime captured clips/recordings counter.
pub fn record_clip_captured() {
    let Ok(_guard) = TOTALS_LOCK.lock() else {
        return;
    };
    let mut totals = load_totals_unlocked();
    totals.total_clips_captured = totals.total_clips_captured.saturating_add(1);
    let _ = save_totals_unlocked(&totals);
}

/// Increment the lifetime captured screenshots counter.
pub fn record_screenshot_captured() {
    let Ok(_guard) = TOTALS_LOCK.lock() else {
        return;
    };
    let mut totals = load_totals_unlocked();
    totals.total_screenshots_captured = totals.total_screenshots_captured.saturating_add(1);
    let _ = save_totals_unlocked(&totals);
}

#[tauri::command]
pub fn get_capture_totals() -> CaptureTotals {
    let _guard = TOTALS_LOCK.lock();
    load_totals_unlocked()
}
