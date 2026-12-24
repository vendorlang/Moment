export type CheckStatus = "ready" | "warning" | "missing";

export interface DependencyCheck {
  id: string;
  name: string;
  required: boolean;
  status: CheckStatus;
  summary: string;
  detail: string;
  path: string | null;
}

export interface EncoderInfo {
  id: string;
  label: string;
  hardware: boolean;
}

export interface EnvironmentReport {
  checks: DependencyCheck[];
  all_required_ready: boolean;
  setup_completed: boolean;
  ffmpeg_path: string | null;
  ffprobe_path: string | null;
  ffmpeg_managed?: boolean;
  ffmpeg_size_bytes?: number | null;
  encoders: EncoderInfo[];
  audio_devices: string[];
  gpus: string[];
  clips_dir: string;
  custom_ffmpeg_dir: string | null;
  app_bin_dir: string;
}

export type RecorderMode = "idle" | "recording" | "buffering";

export interface RecorderStatus {
  mode: RecorderMode;
  elapsed_seconds: number;
  buffer_seconds: number;
  encoder: string;
  fps: number;
  current_output: string | null;
  last_error: string | null;
  buffer_paused_for_recording?: boolean;
}

export interface ClipItem {
  name: string;
  path: string;
  size_bytes: number;
  created_at: string;
  duration_seconds: number | null;
  thumbnail_path: string | null;
  game_name?: string | null;
  game_icon_path?: string | null;
}

export interface ScreenshotItem {
  name: string;
  path: string;
  size_bytes: number;
  created_at: string;
  modified_epoch: number;
  width: number;
  height: number;
  thumbnail_path?: string | null;
}

export interface ClipPreview {
  path: string;
  duration_seconds: number | null;
  thumbnail_path: string | null;
}

export interface ScreenshotPreview {
  path: string;
  width: number;
  height: number;
  thumbnail_path: string | null;
}

export interface ClipDetails {
  name: string;
  path: string;
  size_bytes: number;
  created_at: string;
  duration_seconds: number | null;
  resolution: string | null;
  fps: string | null;
  video_codec: string | null;
  audio_codec: string | null;
}

export interface ClipAudioTrack {
  index: number;
  title: string;
  audio_path: string;
  peaks: number[];
}

export interface ClipAudioProbeResult {
  tracks: ClipAudioTrack[];
  ready: boolean;
}

export interface AudioAppInfo {
  id: string;
  name: string;
  process_name: string;
  pid: number;
}

export interface AudioTrackInput {
  id: string;
  label: string;
}

export interface CaptureSettings {
  encoder: string | null;
  fps: number;
  resolution: number | null;
  buffer_seconds: number;
  audio_tracks: AudioTrackInput[];
  output_device: string | null;
  mic_device: string | null;
  gpu_index: number | null;
  monitor_index: number | null;
  video_quality?: string;
  custom_bitrate_mbps?: number;
  audio_bitrate_kbps?: number;
  capture_framing?: string;
}

export interface HardwareDevicesInfo {
  outputs: string[];
  inputs: string[];
  gpus: { index: number; name: string; vram_mb?: number }[];
  monitors: {
    index: number;
    name: string;
    width: number;
    height: number;
    refresh_rate?: number;
  }[];
  cpu_threads?: number;
  ram_gb?: number;
}

export interface DownloadProgressEvent {
  id: string;
  title: string;
  stage: "downloading" | "extracting" | "done" | "error";
  percent: number | null;
  detail: string;
}

export type ToastIconKind =
  | "check"
  | "trash"
  | "film"
  | "record"
  | "folder"
  | "reset"
  | "info"
  | "alert"
  | "progress";

export interface ToastItem {
  id: string;
  title: string;
  description?: string;
  variant?: "default" | "progress" | "success" | "error";
  icon?: ToastIconKind;
  progress?: number | null;
  persistent?: boolean;
  durationMs?: number;
  exiting?: boolean;
}

export interface NotificationFilters {
  clip_saved: boolean;
  recording: boolean;
  clipping_status: boolean;
  screenshot: boolean;
  color_picker: boolean;
  startup: boolean;
  errors: boolean;
}

export interface LibraryFolder {
  id: string;
  name: string;
  kind: "clips" | "screenshots";
  created_at: number;
}

export interface LibraryMeta {
  favorites: string[];
  folders: LibraryFolder[];
  folder_items: Record<string, string>;
  bookmarks?: Record<string, number[]>;
  clip_games?: Record<string, string>;
}

export interface ExportClipResult {
  path: string;
  size_bytes: number;
  copied_to_clipboard: boolean;
}

export interface AvailableUpdateInfo {
  latestVersion: string;
  currentVersion: string;
  downloadUrl: string | null;
  notes: string | null;
}

export interface PendingWhatsNew {
  version: string;
  notes: string | null;
}

export interface CaptureTotals {
  total_clips_captured: number;
  total_screenshots_captured: number;
}

export interface PendingMigrationInfo {
  source_dir: string;
  target_dir: string;
  file_count: number;
  folder_count: number;
}

export interface PendingMigrations {
  clips: PendingMigrationInfo | null;
  screenshots: PendingMigrationInfo | null;
}

export interface MigrationResult {
  moved_files: number;
  moved_folders: number;
  failed_files: number;
  source_dir: string;
  target_dir: string;
  error_sample: string | null;
}
