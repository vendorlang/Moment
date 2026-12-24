import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  Film,
  Camera,
  Settings,
  RefreshCw,
  FolderOpen,
  ZoomIn,
  ZoomOut,
  RotateCcw,
  Copy,
  Minus,
  Square,
  X,
  AlertCircle,
  Download,
  Sparkles,
  Star,
  PanelLeft,
} from "lucide-react";
import {
  SetupScreen,
  type FfmpegDownloadProgress,
  type QuickSetupSelection,
} from "./components/SetupScreen";
import { useAnimatedMenu } from "./hooks/useAnimatedMenu";
import { useClampedMenuRef, useDismissContextMenu } from "./hooks/useViewportMenu";
import { ClipsView } from "./components/ClipsView";
import { clearClipTracksCache } from "./components/VideoPlayer";
import { ScreenshotsView } from "./components/ScreenshotsView";
import { SettingsView, type SettingsCategory } from "./components/SettingsView";
import { ToastContainer } from "./components/ToastContainer";
import { TooltipLayer } from "./components/TooltipLayer";
import { OverlayToastWindow } from "./components/OverlayToastWindow";
import { ScreenshotOverlay } from "./components/ScreenshotOverlay";
import { TrayMenuWindow } from "./components/TrayMenuWindow";
import type {
  AudioTrackInput,
  AvailableUpdateInfo,
  CaptureSettings,
  ClipItem,
  ClipPreview,
  DownloadProgressEvent,
  EnvironmentReport,
  LibraryMeta,
  MigrationResult,
  NotificationFilters,
  PendingMigrations,
  PendingWhatsNew,
  CaptureTotals,
  RecorderStatus,
  ScreenshotItem,
  ScreenshotPreview,
  ToastItem,
} from "./types";
import "./App.css";

type Tab = "clips" | "screenshots";

interface MainUiSnapshot {
  activeTab: Tab;
  settingsOpen: boolean;
  settingsCategory: SettingsCategory;
  clipsActiveView: string;
  playingClipPath: string | null;
  playingClipTime: number;
  screenshotsActiveView: string;
  viewingScreenshotPath: string | null;
  editingScreenshotPath: string | null;
  clipsScrollTop: number;
  screenshotsScrollTop: number;
}

const DEFAULT_UI_SNAPSHOT: MainUiSnapshot = {
  activeTab: "clips",
  settingsOpen: false,
  settingsCategory: "capture",
  clipsActiveView: "all",
  playingClipPath: null,
  playingClipTime: 0,
  screenshotsActiveView: "all",
  viewingScreenshotPath: null,
  editingScreenshotPath: null,
  clipsScrollTop: 0,
  screenshotsScrollTop: 0,
};

const DEFAULT_CAPTURE_TOTALS: CaptureTotals = {
  total_clips_captured: 0,
  total_screenshots_captured: 0,
};

interface CaptureFormState {
  encoder: string;
  fps: number;
  resolution: string;
  bufferSeconds: number;
  audioTracks: AudioTrackInput[];
  outputDevice: string;
  micDevice: string;
  gpuIndex: string;
  monitorIndex: string;
  videoQuality: string;
  customBitrateMbps: number;
  audioBitrateKbps: number;
  captureFraming: string;
}

const DEFAULT_UI_ZOOM = 1.2;
const GITHUB_REPO_URL = "https://github.com/vendorlang/Moment";

const DEFAULT_STATUS: RecorderStatus = {
  mode: "idle",
  elapsed_seconds: 0,
  buffer_seconds: 30,
  encoder: "h264_mf",
  fps: 60,
  current_output: null,
  last_error: null,
};

function renderInlineMarkdown(text: string): React.ReactNode[] {
  const parts: React.ReactNode[] = [];
  const tokenRe = /(\*\*[^*]+\*\*|`[^`]+`)/g;
  let lastIdx = 0;
  let match: RegExpExecArray | null;
  let key = 0;
  while ((match = tokenRe.exec(text)) !== null) {
    if (match.index > lastIdx) {
      parts.push(text.slice(lastIdx, match.index));
    }
    const tok = match[0];
    if (tok.startsWith("**") && tok.endsWith("**")) {
      parts.push(<strong key={`b-${key++}`}>{tok.slice(2, -2)}</strong>);
    } else if (tok.startsWith("`") && tok.endsWith("`")) {
      parts.push(<code key={`c-${key++}`}>{tok.slice(1, -1)}</code>);
    }
    lastIdx = match.index + tok.length;
  }
  if (lastIdx < text.length) {
    parts.push(text.slice(lastIdx));
  }
  return parts;
}

function renderReleaseNotes(notes: string): React.ReactNode {
  const lines = notes.replace(/\r\n/g, "\n").split("\n");
  const blocks: React.ReactNode[] = [];
  let listItems: React.ReactNode[] = [];
  let key = 0;

  const flushList = () => {
    if (listItems.length > 0) {
      blocks.push(
        <ul key={`ul-${key++}`} className="release-notes-list">
          {listItems}
        </ul>
      );
      listItems = [];
    }
  };

  for (const rawLine of lines) {
    const line = rawLine.trim();
    if (!line) {
      flushList();
      continue;
    }
    if (/^#{1,4}\s+/.test(line)) {
      flushList();
      const heading = line.replace(/^#{1,4}\s+/, "");
      blocks.push(
        <h4 key={`h-${key++}`} className="release-notes-heading">
          {renderInlineMarkdown(heading)}
        </h4>
      );
    } else if (/^[-*•]\s+/.test(line)) {
      const itemText = line.replace(/^[-*•]\s+/, "");
      listItems.push(<li key={`li-${key++}`}>{renderInlineMarkdown(itemText)}</li>);
    } else {
      flushList();
      blocks.push(
        <p key={`p-${key++}`} className="release-notes-para">
          {renderInlineMarkdown(line)}
        </p>
      );
    }
  }
  flushList();
  return blocks;
}

export function App() {
  if (window.location.search.includes("overlay=1")) {
    return <OverlayToastWindow />;
  }
  if (window.location.search.includes("screenshot=1")) {
    return <ScreenshotOverlay />;
  }
  if (window.location.search.includes("tray-menu=1")) {
    return <TrayMenuWindow />;
  }
  return <MainApp />;
}

function MainApp() {
  const [report, setReport] = useState<EnvironmentReport | null>(null);
  const [checking, setChecking] = useState(true);
  const [downloading, setDownloading] = useState(false);
  const [ffmpegProgress, setFfmpegProgress] = useState<FfmpegDownloadProgress | null>(null);
  const [installError, setInstallError] = useState<string | null>(null);
  const [enteredApp, setEnteredApp] = useState(true);
  const [activeTab, setActiveTab] = useState<Tab>("clips");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsClosing, setSettingsClosing] = useState(false);
  const [unsavedShakeKey, setUnsavedShakeKey] = useState(0);
  const settingsCloseTimerRef = useRef<number | null>(null);
  const [windowVisible, setWindowVisible] = useState<boolean>(() => !document.hidden);
  const windowVisibleRef = useRef<boolean>(windowVisible);
  windowVisibleRef.current = windowVisible;
  const activeTabRef = useRef<Tab>(activeTab);
  activeTabRef.current = activeTab;
  const mainContentRef = useRef<HTMLElement | null>(null);
  const uiSnapshotRef = useRef<MainUiSnapshot>({ ...DEFAULT_UI_SNAPSHOT });
  const [restoredSnapshot, setRestoredSnapshot] = useState<MainUiSnapshot>(() => ({
    ...DEFAULT_UI_SNAPSHOT,
  }));
  const pendingScrollRestoreRef = useRef<number | null>(null);
  const [clipsLoaded, setClipsLoaded] = useState(false);
  const [screenshotsLoaded, setScreenshotsLoaded] = useState(false);
  const [editorBusy, setEditorBusy] = useState(false);
  const [editingScreenshotActive, setEditingScreenshotActive] = useState(false);
  const [captureTotals, setCaptureTotals] = useState<CaptureTotals>(DEFAULT_CAPTURE_TOTALS);
  const [sidebarCollapsed, setSidebarCollapsed] = useState<boolean>(
    () => localStorage.getItem("moment_sidebar_collapsed") === "1"
  );

  const [status, setStatus] = useState<RecorderStatus>(DEFAULT_STATUS);
  const [clips, setClips] = useState<ClipItem[]>([]);
  const [screenshots, setScreenshots] = useState<ScreenshotItem[]>([]);
  const [libraryMeta, setLibraryMeta] = useState<LibraryMeta>({
    favorites: [],
    folders: [],
    folder_items: {},
    bookmarks: {},
  });
  const [actionError, setActionError] = useState<string | null>(null);

  // Shared capture settings (configured in Settings tab)
  const [selectedEncoder, setSelectedEncoder] = useState<string>("h264_mf");
  const [fps, setFps] = useState<number>(60);
  const [resolution, setResolution] = useState<string>("");
  const [bufferSeconds, setBufferSeconds] = useState<number>(30);
  const [audioTracks, setAudioTracks] = useState<AudioTrackInput[]>([
    { id: "__desktop__", label: "Desktop Audio" },
    { id: "__mic__", label: "Microphone" },
  ]);
  const [outputDevice, setOutputDevice] = useState<string>("");
  const [micDevice, setMicDevice] = useState<string>("");
  const [gpuIndex, setGpuIndex] = useState<string>("");
  const [monitorIndex, setMonitorIndex] = useState<string>("");
  const [videoQuality, setVideoQuality] = useState<string>("high");
  const [customBitrateMbps, setCustomBitrateMbps] = useState<number>(45);
  const [audioBitrateKbps, setAudioBitrateKbps] = useState<number>(192);
  const [captureFraming, setCaptureFraming] = useState<string>("original");
  const [clipShortcut, setClipShortcut] = useState<string>("F9");
  const [recordShortcut, setRecordShortcut] = useState<string>("F10");
  const [screenshotShortcut, setScreenshotShortcut] = useState<string>("F11");
  const [colorPickerShortcut, setColorPickerShortcut] = useState<string>("Alt+F12");
  const [bookmarkShortcut, setBookmarkShortcut] = useState<string>("F8");
  const [colorCopyFormat, setColorCopyFormat] = useState<string>("hex");
  const [notificationsEnabled, setNotificationsEnabled] = useState<boolean>(true);
  const [notificationDurationMs, setNotificationDurationMs] = useState<number>(3000);
  const [notificationFilters, setNotificationFilters] = useState<NotificationFilters>({
    clip_saved: true,
    recording: true,
    clipping_status: true,
    screenshot: true,
    color_picker: true,
    startup: true,
    errors: true,
  });
  const notificationFiltersRef = useRef<NotificationFilters>(notificationFilters);
  notificationFiltersRef.current = notificationFilters;
  const [startWithWindows, setStartWithWindows] = useState<boolean>(false);
  const [startMinimized, setStartMinimized] = useState<boolean>(false);
  const [minimizeToTrayOnExit, setMinimizeToTrayOnExit] = useState<boolean>(true);
  const [telemetryEnabled, setTelemetryEnabled] = useState<boolean>(true);
  const [autoCheckUpdates, setAutoCheckUpdates] = useState<boolean>(true);
  const [availableUpdate, setAvailableUpdate] = useState<AvailableUpdateInfo | null>(null);
  const [updateModalOpen, setUpdateModalOpen] = useState<boolean>(false);
  const [installingUpdate, setInstallingUpdate] = useState<boolean>(false);
  const [updateInstallError, setUpdateInstallError] = useState<string | null>(null);
  const [whatsNew, setWhatsNew] = useState<PendingWhatsNew | null>(null);
  const autoCheckedUpdatesRef = useRef<boolean>(false);
  const [confirmExitOpen, setConfirmExitOpen] = useState<boolean>(false);
  const [clipSound, setClipSound] = useState<string>("chime");
  const [clipSoundEnabled, setClipSoundEnabled] = useState<boolean>(true);
  const [screenshotCopyToClipboard, setScreenshotCopyToClipboard] = useState<boolean>(true);
  const [screenshotSaveToStorage, setScreenshotSaveToStorage] = useState<boolean>(true);
  const [screenshotShowPreview, setScreenshotShowPreview] = useState<boolean>(false);
  const [screenshotQuality, setScreenshotQuality] = useState<string>("png");
  const [screenshotHighlightStyle, setScreenshotHighlightStyle] = useState<string>("accent_rounded");
  const [screenshotsDir, setScreenshotsDir] = useState<string>("");
  const [clipNameFormat, setClipNameFormat] = useState<string>("Clip_{date}_{time}");
  const [recordingNameFormat, setRecordingNameFormat] = useState<string>(
    "Recording_{date}_{time}"
  );
  const [screenshotNameFormat, setScreenshotNameFormat] = useState<string>(
    "Screenshot_{date}_{time}"
  );
  const [theme, setTheme] = useState<string>(() => {
    return localStorage.getItem("moment_theme") || "default";
  });
  const [wallpaperPalette, setWallpaperPalette] = useState<{
    color_scheme: string;
    bg: string;
    surface: string;
    surface_2: string;
    border: string;
    border_strong: string;
    text: string;
    text_secondary: string;
    muted: string;
    accent: string;
    accent_hover: string;
    accent_fg: string;
  } | null>(() => {
    try {
      const raw = localStorage.getItem("moment_wallpaper_palette");
      return raw ? JSON.parse(raw) : null;
    } catch {
      return null;
    }
  });
  const [reducedMotion, setReducedMotion] = useState<boolean>(
    () => localStorage.getItem("moment_reduced_motion") === "1"
  );
  const [storageSenseClipsEnabled, setStorageSenseClipsEnabled] = useState(false);
  const [storageSenseClipsMaxGb, setStorageSenseClipsMaxGb] = useState(10);
  const [storageSenseClipsUsedBytes, setStorageSenseClipsUsedBytes] = useState(0);
  const [storageSenseScreenshotsEnabled, setStorageSenseScreenshotsEnabled] = useState(false);
  const [storageSenseScreenshotsMaxMb, setStorageSenseScreenshotsMaxMb] = useState(1000);
  const [storageSenseScreenshotsUsedBytes, setStorageSenseScreenshotsUsedBytes] = useState(0);
  const [organizeClipsByGame, setOrganizeClipsByGame] = useState(true);
  const [pendingMigrations, setPendingMigrations] = useState<PendingMigrations>({
    clips: null,
    screenshots: null,
  });
  const [migratingClips, setMigratingClips] = useState(false);
  const [migratingScreenshots, setMigratingScreenshots] = useState(false);
  const storageSenseSaveTimerRef = useRef<number | null>(null);

  const refreshPendingMigrations = useCallback(async () => {
    try {
      const m = await invoke<PendingMigrations>("get_pending_migrations");
      setPendingMigrations(m);
    } catch {
      // ignore
    }
  }, []);

  const refreshStorageSense = useCallback(async () => {
    try {
      const s = await invoke<{
        clips_enabled: boolean;
        clips_max_gb: number;
        clips_used_bytes: number;
        screenshots_enabled: boolean;
        screenshots_max_mb: number;
        screenshots_used_bytes: number;
      }>("get_storage_sense_settings");
      setStorageSenseClipsEnabled(s.clips_enabled);
      setStorageSenseClipsMaxGb(s.clips_max_gb);
      setStorageSenseClipsUsedBytes(s.clips_used_bytes);
      setStorageSenseScreenshotsEnabled(s.screenshots_enabled);
      setStorageSenseScreenshotsMaxMb(s.screenshots_max_mb);
      setStorageSenseScreenshotsUsedBytes(s.screenshots_used_bytes);
    } catch {
      // ignore
    }
  }, []);

  const refreshWallpaperTheme = useCallback(async () => {
    try {
      const palette = await invoke<{
        color_scheme: string;
        bg: string;
        surface: string;
        surface_2: string;
        border: string;
        border_strong: string;
        text: string;
        text_secondary: string;
        muted: string;
        accent: string;
        accent_hover: string;
        accent_fg: string;
      }>("extract_wallpaper_theme");
      setWallpaperPalette(palette);
      localStorage.setItem("moment_wallpaper_palette", JSON.stringify(palette));
      if (localStorage.getItem("moment_theme") === "wallpaper") {
        emit("theme-changed", "wallpaper").catch(() => {});
      }
    } catch {
      // ignore if wallpaper couldn't be read
    }
  }, []);

  useEffect(() => {
    refreshWallpaperTheme();
  }, [refreshWallpaperTheme]);

  useEffect(() => {
    const root = document.documentElement;
    const wpVars = [
      "--bg",
      "--surface",
      "--surface-2",
      "--border",
      "--border-strong",
      "--text",
      "--text-secondary",
      "--muted",
      "--accent",
      "--accent-hover",
      "--accent-fg",
    ] as const;

    if (theme === "wallpaper") {
      delete root.dataset.theme;
      if (wallpaperPalette) {
        root.style.colorScheme = wallpaperPalette.color_scheme === "light" ? "light" : "dark";
        root.style.setProperty("--bg", wallpaperPalette.bg);
        root.style.setProperty("--surface", wallpaperPalette.surface);
        root.style.setProperty("--surface-2", wallpaperPalette.surface_2);
        root.style.setProperty("--border", wallpaperPalette.border);
        root.style.setProperty("--border-strong", wallpaperPalette.border_strong);
        root.style.setProperty("--text", wallpaperPalette.text);
        root.style.setProperty("--text-secondary", wallpaperPalette.text_secondary);
        root.style.setProperty("--muted", wallpaperPalette.muted);
        root.style.setProperty("--accent", wallpaperPalette.accent);
        root.style.setProperty("--accent-hover", wallpaperPalette.accent_hover);
        root.style.setProperty("--accent-fg", wallpaperPalette.accent_fg);
      }
    } else {
      root.style.removeProperty("color-scheme");
      wpVars.forEach((v) => root.style.removeProperty(v));
      if (theme === "default") {
        delete root.dataset.theme;
      } else {
        root.dataset.theme = theme;
      }
    }
    localStorage.setItem("moment_theme", theme);
    emit("theme-changed", theme).catch(() => {});
  }, [theme, wallpaperPalette]);

  useEffect(() => {
    const root = document.documentElement;
    if (reducedMotion) {
      root.dataset.reducedMotion = "1";
    } else {
      delete root.dataset.reducedMotion;
    }
    localStorage.setItem("moment_reduced_motion", reducedMotion ? "1" : "0");
  }, [reducedMotion]);

  const [customSoundPath, setCustomSoundPath] = useState<string | null>(null);
  const [settingsLoaded, setSettingsLoaded] = useState<boolean>(false);
  const autoStartedBufferRef = useRef<boolean>(false);
  const [appliedCapture, setAppliedCapture] = useState<CaptureFormState | null>(null);
  const [savingCapture, setSavingCapture] = useState<boolean>(false);

  useEffect(() => {
    const encoders = report?.encoders ?? [];
    let resolvedEncoder = selectedEncoder;
    if (encoders.length > 0 && !encoders.some((e) => e.id === selectedEncoder)) {
      resolvedEncoder = encoders.find((e) => e.hardware)?.id ?? encoders[0].id;
      setSelectedEncoder(resolvedEncoder);
      setAppliedCapture((prev) =>
        prev && prev.encoder === selectedEncoder ? { ...prev, encoder: resolvedEncoder } : prev
      );
    }

    if (
      enteredApp &&
      settingsLoaded &&
      report?.all_required_ready &&
      !autoStartedBufferRef.current &&
      status.mode === "idle"
    ) {
      autoStartedBufferRef.current = true;
      invoke<RecorderStatus>("ensure_replay_buffer", {
        encoder: resolvedEncoder,
        fps,
        resolution: resolution ? Number(resolution) : null,
        bufferSeconds,
        audioTracks,
      })
        .then((st) => {
          setStatus(st);
          setActionError(null);
        })
        .catch((err) => {
          setActionError(String(err));
        });
    }
  }, [
    report,
    selectedEncoder,
    enteredApp,
    settingsLoaded,
    status.mode,
    fps,
    resolution,
    bufferSeconds,
    audioTracks,
  ]);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const timersRef = useRef<Map<string, number>>(new Map());

  useEffect(() => {
    const timers = timersRef.current;
    return () => {
      timers.forEach((id) => window.clearTimeout(id));
      timers.clear();
    };
  }, []);
  const {
    menu: globalMenuState,
    open: openGlobalMenu,
    close: closeGlobalMenu,
  } = useAnimatedMenu<{
    x: number;
    y: number;
    selectedText: string;
  }>();
  const globalMenuRef = useClampedMenuRef(globalMenuState?.value, globalMenuState?.key);
  useDismissContextMenu(Boolean(globalMenuState && !globalMenuState.closing), closeGlobalMenu);
  const [uiZoom, setUiZoom] = useState<number>(() => {
    const raw = localStorage.getItem("moment_ui_zoom");
    const saved = raw === null ? NaN : Number(raw);
    if (!localStorage.getItem("moment_ui_zoom_default_v2")) {
      localStorage.setItem("moment_ui_zoom_default_v2", "1");
      if (!Number.isFinite(saved) || Math.abs(saved - 1) < 0.001) {
        return DEFAULT_UI_ZOOM;
      }
    }
    return Number.isFinite(saved) && saved >= 0.6 && saved <= 1.75
      ? saved
      : DEFAULT_UI_ZOOM;
  });

  const applyZoom = useCallback((nextZoom: number) => {
    const clamped = Math.round(Math.min(1.75, Math.max(0.6, nextZoom)) * 100) / 100;
    setUiZoom(clamped);
    localStorage.setItem("moment_ui_zoom", String(clamped));
    invoke("set_ui_zoom", { zoom: clamped }).catch(() => {});
  }, []);

  const dismissToast = useCallback((id: string) => {
    const existing = timersRef.current.get(id);
    if (existing) {
      window.clearTimeout(existing);
      timersRef.current.delete(id);
    }
    setToasts((prev) => {
      const target = prev.find((t) => t.id === id);
      if (!target || target.exiting) return prev;
      return prev.map((t) => (t.id === id ? { ...t, exiting: true } : t));
    });
    const removeTimer = window.setTimeout(() => {
      timersRef.current.delete(id);
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 220);
    timersRef.current.set(id, removeTimer);
  }, []);

  const upsertToast = useCallback(
    (toast: ToastItem) => {
      const existing = timersRef.current.get(toast.id);
      if (existing) {
        window.clearTimeout(existing);
        timersRef.current.delete(toast.id);
      }

      const freshToast: ToastItem = { ...toast, exiting: false };
      setToasts((prev) => {
        const idx = prev.findIndex((t) => t.id === freshToast.id);
        if (idx === -1) return [...prev, freshToast];
        const next = [...prev];
        next[idx] = freshToast;
        return next;
      });

      if (!freshToast.persistent) {
        const ms = freshToast.durationMs ?? notificationDurationMs;
        const timer = window.setTimeout(() => {
          timersRef.current.delete(freshToast.id);
          dismissToast(freshToast.id);
        }, ms);
        timersRef.current.set(freshToast.id, timer);
      }
    },
    [dismissToast, notificationDurationMs]
  );

  useEffect(() => {
    const onWindowError = (e: ErrorEvent) => {
      const msg = e.error?.message || e.message || "Unhandled window error";
      invoke("report_telemetry_error", {
        origin: "frontend.window_error",
        error: String(msg),
      }).catch(() => {});
    };
    const onUnhandledRejection = (e: PromiseRejectionEvent) => {
      const msg =
        e.reason instanceof Error ? e.reason.message : String(e.reason ?? "Unhandled rejection");
      invoke("report_telemetry_error", {
        origin: "frontend.unhandled_rejection",
        error: msg,
      }).catch(() => {});
    };
    window.addEventListener("error", onWindowError);
    window.addEventListener("unhandledrejection", onUnhandledRejection);
    return () => {
      window.removeEventListener("error", onWindowError);
      window.removeEventListener("unhandledrejection", onUnhandledRejection);
    };
  }, []);

  const pushToast = useCallback(
    (
      title: string,
      description?: string,
      variant: ToastItem["variant"] = "default",
      durationMs?: number,
      icon?: ToastItem["icon"]
    ) => {
      if (variant === "error") {
        const originSlug =
          title
            .toLowerCase()
            .replace(/[^a-z0-9]+/g, "_")
            .replace(/^_|_$/g, "") || "error";
        invoke("report_telemetry_error", {
          origin: `ui.${originSlug}`,
          error: description || title,
        }).catch(() => {});
      }

      if (!windowVisibleRef.current) return;

      const f = notificationFiltersRef.current;
      const lower = title.toLowerCase();
      if ((variant === "error" || lower.includes("failed")) && !f.errors) return;
      if (lower.includes("screenshot") && !f.screenshot) return;
      if (lower.startsWith("copied ") && !f.color_picker) return;
      if ((lower.includes("recording") || lower.includes("capture stopped")) && !f.recording) return;
      if (lower.includes("replay clip saved") && !f.clip_saved) return;
      if (lower.includes("clipping") && !f.clipping_status) return;

      const id = `toast-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
      upsertToast({ id, title, description, variant, durationMs, icon });
    },
    [upsertToast]
  );

  const runCheck = useCallback(async (autoEnterIfReady = false) => {
    setChecking(true);
    setInstallError(null);
    try {
      const res = await invoke<EnvironmentReport>("check_environment");
      setReport(res);
      if (autoEnterIfReady) {
        setEnteredApp(res.all_required_ready);
      }
    } catch (err) {
      setInstallError(String(err));
    } finally {
      setChecking(false);
    }
  }, []);

  const clipPreviewStateRef = useRef<{
    queue: string[];
    queuedSet: Set<string>;
    inFlight: Set<string>;
    done: Set<string>;
    active: number;
    pendingUpdates: Map<string, ClipPreview>;
    flushTimer: number | null;
  }>({
    queue: [],
    queuedSet: new Set(),
    inFlight: new Set(),
    done: new Set(),
    active: 0,
    pendingUpdates: new Map(),
    flushTimer: null,
  });

  const shotPreviewStateRef = useRef<{
    queue: string[];
    queuedSet: Set<string>;
    inFlight: Set<string>;
    done: Set<string>;
    active: number;
    pendingUpdates: Map<string, ScreenshotPreview>;
    flushTimer: number | null;
  }>({
    queue: [],
    queuedSet: new Set(),
    inFlight: new Set(),
    done: new Set(),
    active: 0,
    pendingUpdates: new Map(),
    flushTimer: null,
  });

  const flushClipPreviewUpdates = useCallback(() => {
    const st = clipPreviewStateRef.current;
    st.flushTimer = null;
    if (!windowVisibleRef.current) {
      st.pendingUpdates.clear();
      return;
    }
    if (st.pendingUpdates.size === 0) return;
    const batch = new Map(st.pendingUpdates);
    st.pendingUpdates.clear();
    setClips((prev) =>
      prev.map((c) => {
        const preview = batch.get(c.path);
        if (!preview) return c;
        return {
          ...c,
          duration_seconds: preview.duration_seconds ?? c.duration_seconds,
          thumbnail_path: preview.thumbnail_path ?? c.thumbnail_path,
        };
      })
    );
  }, []);

  const flushShotPreviewUpdates = useCallback(() => {
    const st = shotPreviewStateRef.current;
    st.flushTimer = null;
    if (!windowVisibleRef.current) {
      st.pendingUpdates.clear();
      return;
    }
    if (st.pendingUpdates.size === 0) return;
    const batch = new Map(st.pendingUpdates);
    st.pendingUpdates.clear();
    setScreenshots((prev) =>
      prev.map((s) => {
        const preview = batch.get(s.path);
        if (!preview) return s;
        return {
          ...s,
          width: preview.width > 0 ? preview.width : s.width,
          height: preview.height > 0 ? preview.height : s.height,
          thumbnail_path: preview.thumbnail_path ?? s.thumbnail_path,
        };
      })
    );
  }, []);

  const pumpClipPreviewQueue = useCallback(() => {
    if (!windowVisibleRef.current) return;
    const st = clipPreviewStateRef.current;
    const MAX_CONCURRENCY = 3;
    while (st.active < MAX_CONCURRENCY && st.queue.length > 0 && windowVisibleRef.current) {
      const path = st.queue.shift()!;
      st.queuedSet.delete(path);
      if (st.inFlight.has(path) || st.done.has(path)) continue;
      st.inFlight.add(path);
      st.active += 1;
      invoke<ClipPreview>("prepare_clip_preview", { path })
        .then((preview) => {
          if (preview.path && windowVisibleRef.current) {
            st.pendingUpdates.set(preview.path, preview);
            if (st.flushTimer === null) {
              st.flushTimer = window.setTimeout(flushClipPreviewUpdates, 45);
            }
          }
        })
        .catch(() => {
          // Ignore per-clip preview error
        })
        .finally(() => {
          st.inFlight.delete(path);
          if (windowVisibleRef.current) {
            st.done.add(path);
          }
          st.active -= 1;
          pumpClipPreviewQueue();
        });
    }
  }, [flushClipPreviewUpdates]);

  const pumpShotPreviewQueue = useCallback(() => {
    if (!windowVisibleRef.current) return;
    const st = shotPreviewStateRef.current;
    const MAX_CONCURRENCY = 4;
    while (st.active < MAX_CONCURRENCY && st.queue.length > 0 && windowVisibleRef.current) {
      const path = st.queue.shift()!;
      st.queuedSet.delete(path);
      if (st.inFlight.has(path) || st.done.has(path)) continue;
      st.inFlight.add(path);
      st.active += 1;
      invoke<ScreenshotPreview>("prepare_screenshot_preview", { path })
        .then((preview) => {
          if (preview.path && windowVisibleRef.current) {
            st.pendingUpdates.set(preview.path, preview);
            if (st.flushTimer === null) {
              st.flushTimer = window.setTimeout(flushShotPreviewUpdates, 45);
            }
          }
        })
        .catch(() => {
          // Ignore per-screenshot preview error
        })
        .finally(() => {
          st.inFlight.delete(path);
          if (windowVisibleRef.current) {
            st.done.add(path);
          }
          st.active -= 1;
          pumpShotPreviewQueue();
        });
    }
  }, [flushShotPreviewUpdates]);

  const requestClipPreviews = useCallback(
    (paths: string[]) => {
      if (!windowVisibleRef.current) return;
      const st = clipPreviewStateRef.current;
      let added = false;
      for (const path of paths) {
        if (!path || st.done.has(path) || st.inFlight.has(path) || st.queuedSet.has(path)) {
          continue;
        }
        st.queuedSet.add(path);
        st.queue.push(path);
        added = true;
      }
      if (added) {
        pumpClipPreviewQueue();
      }
    },
    [pumpClipPreviewQueue]
  );

  const requestScreenshotPreviews = useCallback(
    (paths: string[]) => {
      if (!windowVisibleRef.current) return;
      const st = shotPreviewStateRef.current;
      let added = false;
      for (const path of paths) {
        if (!path || st.done.has(path) || st.inFlight.has(path) || st.queuedSet.has(path)) {
          continue;
        }
        st.queuedSet.add(path);
        st.queue.push(path);
        added = true;
      }
      if (added) {
        pumpShotPreviewQueue();
      }
    },
    [pumpShotPreviewQueue]
  );

  const refreshScreenshots = useCallback(async () => {
    if (!windowVisibleRef.current) return;
    try {
      const list = await invoke<ScreenshotItem[]>("list_screenshots");
      if (!windowVisibleRef.current) return;
      const validPaths = new Set(list.map((s) => s.path));
      const st = shotPreviewStateRef.current;
      for (const p of [...st.done]) {
        if (!validPaths.has(p)) st.done.delete(p);
      }
      st.queue = st.queue.filter((p) => {
        const keep = validPaths.has(p);
        if (!keep) st.queuedSet.delete(p);
        return keep;
      });
      setScreenshots((prev) => {
        const prevMap = new Map(prev.map((s) => [s.path, s]));
        return list.map((item) => {
          const old = prevMap.get(item.path);
          const sameFile =
            old &&
            old.modified_epoch === item.modified_epoch &&
            old.size_bytes === item.size_bytes;
          if (!sameFile) {
            st.done.delete(item.path);
            return item;
          }
          return {
            ...item,
            width: item.width > 0 ? item.width : old.width,
            height: item.height > 0 ? item.height : old.height,
            thumbnail_path: item.thumbnail_path ?? old.thumbnail_path,
          };
        });
      });
      setScreenshotsLoaded(true);
    } catch {
      // ignore
    }
  }, []);

  const refreshClips = useCallback(async () => {
    if (!windowVisibleRef.current) return;
    try {
      const list = await invoke<ClipItem[]>("list_clips");
      if (!windowVisibleRef.current) return;
      const validPaths = new Set(list.map((c) => c.path));
      const st = clipPreviewStateRef.current;
      for (const p of [...st.done]) {
        if (!validPaths.has(p)) st.done.delete(p);
      }
      st.queue = st.queue.filter((p) => {
        const keep = validPaths.has(p);
        if (!keep) st.queuedSet.delete(p);
        return keep;
      });
      setClips((prev) => {
        const prevMap = new Map(prev.map((c) => [c.path, c]));
        return list.map((item) => {
          const old = prevMap.get(item.path);
          if (!old || old.size_bytes !== item.size_bytes) {
            st.done.delete(item.path);
            return item;
          }
          return {
            ...item,
            duration_seconds: item.duration_seconds ?? old.duration_seconds,
            thumbnail_path: item.thumbnail_path ?? old.thumbnail_path,
          };
        });
      });
      setClipsLoaded(true);
    } catch {
      // Ignore if clips folder isn't ready yet
    }
  }, []);

  const refreshStatus = useCallback(async () => {
    try {
      const st = await invoke<RecorderStatus>("get_recorder_status");
      setStatus((prev) => {
        const sameElapsed =
          st.mode !== "recording" || prev.elapsed_seconds === st.elapsed_seconds;
        if (
          prev.mode === st.mode &&
          sameElapsed &&
          prev.buffer_seconds === st.buffer_seconds &&
          prev.last_error === st.last_error
        ) {
          return prev;
        }
        return st;
      });
    } catch {
      // Ignore transient errors
    }
  }, []);

  useEffect(() => {
    applyZoom(uiZoom);
  }, []); // Apply saved zoom once on mount

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        closeGlobalMenu();
        return;
      }
      if (!(e.ctrlKey || e.metaKey)) return;
      if (e.key === "=" || e.key === "+" || e.code === "NumpadAdd") {
        e.preventDefault();
        applyZoom(uiZoom + 0.1);
      } else if (e.key === "-" || e.key === "_" || e.code === "NumpadSubtract") {
        e.preventDefault();
        applyZoom(uiZoom - 0.1);
      } else if (e.key === "0" || e.code === "Numpad0") {
        e.preventDefault();
        applyZoom(DEFAULT_UI_ZOOM);
      }
    };

    const onWheel = (e: WheelEvent) => {
      if (!(e.ctrlKey || e.metaKey)) return;
      e.preventDefault();
      applyZoom(uiZoom + (e.deltaY < 0 ? 0.1 : -0.1));
    };

    const onContextMenu = (e: MouseEvent) => {
      e.preventDefault();
      if ((e.target as HTMLElement | null)?.closest(".context-menu")) {
        return;
      }
      const selectedText = window.getSelection()?.toString().trim() ?? "";
      openGlobalMenu({ x: e.clientX, y: e.clientY, selectedText });
    };

    const onDragStart = (e: DragEvent) => {
      if ((e.target as HTMLElement | null)?.closest("[draggable='true']")) return;
      e.preventDefault();
    };
    const onSelectStart = (e: Event) => {
      const el = e.target as HTMLElement | null;
      if (
        el?.tagName === "INPUT" ||
        el?.tagName === "TEXTAREA" ||
        el?.isContentEditable
      ) {
        return;
      }
      e.preventDefault();
      window.getSelection()?.removeAllRanges();
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("wheel", onWheel, { passive: false });
    window.addEventListener("contextmenu", onContextMenu);
    window.addEventListener("dragstart", onDragStart);
    window.addEventListener("selectstart", onSelectStart);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("wheel", onWheel);
      window.removeEventListener("contextmenu", onContextMenu);
      window.removeEventListener("dragstart", onDragStart);
      window.removeEventListener("selectstart", onSelectStart);
    };
  }, [uiZoom, applyZoom]);

  useEffect(() => {
    runCheck(true);
    refreshClips();
    refreshScreenshots();
    refreshStatus();
    invoke<{
      clip_shortcut: string;
      record_shortcut: string;
      screenshot_shortcut: string;
      color_picker_shortcut: string;
      bookmark_shortcut?: string;
    }>("get_keybinds")
      .then((kb) => {
        setClipShortcut(kb.clip_shortcut);
        setRecordShortcut(kb.record_shortcut);
        setScreenshotShortcut(kb.screenshot_shortcut);
        if (kb.color_picker_shortcut) setColorPickerShortcut(kb.color_picker_shortcut);
        if (kb.bookmark_shortcut) setBookmarkShortcut(kb.bookmark_shortcut);
      })
      .catch(() => {});
    invoke<string>("get_color_copy_format")
      .then((fmt) => {
        if (fmt) setColorCopyFormat(fmt);
      })
      .catch(() => {});
    invoke<boolean>("get_notifications_enabled")
      .then(setNotificationsEnabled)
      .catch(() => {});
    invoke<number>("get_notification_duration")
      .then((dur) => {
        if (dur) setNotificationDurationMs(dur);
      })
      .catch(() => {});
    invoke<NotificationFilters>("get_notification_filters")
      .then((nf) => {
        if (nf) setNotificationFilters(nf);
      })
      .catch(() => {});
    invoke<{
      start_with_windows: boolean;
      start_minimized: boolean;
      minimize_to_tray_on_exit: boolean;
    }>("get_startup_settings")
      .then((st) => {
        setStartWithWindows(st.start_with_windows);
        setStartMinimized(st.start_minimized);
        setMinimizeToTrayOnExit(st.minimize_to_tray_on_exit);
      })
      .catch(() => {});
    invoke<{
      clip_sound: string;
      clip_sound_enabled: boolean;
      custom_sound_path: string | null;
    }>("get_clip_sound_settings")
      .then((cs) => {
        setClipSound(cs.clip_sound);
        setClipSoundEnabled(cs.clip_sound_enabled);
        setCustomSoundPath(cs.custom_sound_path);
      })
      .catch(() => {});
    invoke<boolean>("get_telemetry_enabled")
      .then((enabled) => setTelemetryEnabled(Boolean(enabled)))
      .catch(() => {});
    invoke<boolean>("get_auto_check_updates")
      .then((enabled) => setAutoCheckUpdates(Boolean(enabled)))
      .catch(() => {});
    invoke<PendingWhatsNew | null>("get_pending_whats_new")
      .then((pending) => {
        if (pending && pending.version) {
          setWhatsNew(pending);
        }
      })
      .catch(() => {});
    invoke<{
      copy_to_clipboard: boolean;
      save_to_storage: boolean;
      show_preview: boolean;
      quality: string;
      highlight_style: string;
      screenshots_dir: string;
    }>("get_screenshot_settings")
      .then((ss) => {
        setScreenshotCopyToClipboard(ss.copy_to_clipboard);
        setScreenshotSaveToStorage(ss.save_to_storage);
        setScreenshotShowPreview(Boolean(ss.show_preview));
        if (ss.quality) setScreenshotQuality(ss.quality);
        if (ss.highlight_style) setScreenshotHighlightStyle(ss.highlight_style);
        setScreenshotsDir(ss.screenshots_dir);
      })
      .catch(() => {});
    invoke<{
      clip_name_format: string;
      recording_name_format: string;
      screenshot_name_format: string;
    }>("get_name_formats")
      .then((nf) => {
        setClipNameFormat(nf.clip_name_format);
        if (nf.recording_name_format) setRecordingNameFormat(nf.recording_name_format);
        setScreenshotNameFormat(nf.screenshot_name_format);
      })
      .catch(() => {});
    invoke<boolean>("get_organize_clips_by_game")
      .then((enabled) => setOrganizeClipsByGame(Boolean(enabled)))
      .catch(() => {});
    refreshStorageSense();
    refreshPendingMigrations();
    invoke<LibraryMeta>("get_library_meta")
      .then((m) => setLibraryMeta(m))
      .catch(() => {});
    invoke<CaptureSettings>("get_capture_settings")
      .then((s) => {
        const loadedEncoder = s.encoder || "h264_mf";
        const loadedFps = s.fps || 60;
        const loadedRes = s.resolution ? String(s.resolution) : "";
        const loadedBuf = s.buffer_seconds || 30;
        const loadedTracks = Array.isArray(s.audio_tracks)
          ? s.audio_tracks
          : [
              { id: "__desktop__", label: "Desktop Audio" },
              { id: "__mic__", label: "Microphone" },
            ];
        const loadedOutDev = s.output_device ?? "";
        const loadedMicDev = s.mic_device ?? "";
        const loadedGpu =
          s.gpu_index !== null && s.gpu_index !== undefined ? String(s.gpu_index) : "";
        const loadedMon =
          s.monitor_index !== null && s.monitor_index !== undefined
            ? String(s.monitor_index)
            : "";
        const loadedQuality = s.video_quality || "high";
        const loadedBitrate = s.custom_bitrate_mbps ?? 45;
        const loadedAudioBitrate = s.audio_bitrate_kbps ?? 192;
        const loadedFraming = s.capture_framing || "original";

        setSelectedEncoder(loadedEncoder);
        setFps(loadedFps);
        setResolution(loadedRes);
        setBufferSeconds(loadedBuf);
        setAudioTracks(loadedTracks);
        setOutputDevice(loadedOutDev);
        setMicDevice(loadedMicDev);
        setGpuIndex(loadedGpu);
        setMonitorIndex(loadedMon);
        setVideoQuality(loadedQuality);
        setCustomBitrateMbps(loadedBitrate);
        setAudioBitrateKbps(loadedAudioBitrate);
        setCaptureFraming(loadedFraming);

        setAppliedCapture({
          encoder: loadedEncoder,
          fps: loadedFps,
          resolution: loadedRes,
          bufferSeconds: loadedBuf,
          audioTracks: loadedTracks,
          outputDevice: loadedOutDev,
          micDevice: loadedMicDev,
          gpuIndex: loadedGpu,
          monitorIndex: loadedMon,
          videoQuality: loadedQuality,
          customBitrateMbps: loadedBitrate,
          audioBitrateKbps: loadedAudioBitrate,
          captureFraming: loadedFraming,
        });
      })
      .catch(() => {})
      .finally(() => setSettingsLoaded(true));
  }, [runCheck, refreshClips, refreshStatus]);

  const currentCaptureState: CaptureFormState = {
    encoder: selectedEncoder,
    fps,
    resolution,
    bufferSeconds,
    audioTracks,
    outputDevice,
    micDevice,
    gpuIndex,
    monitorIndex,
    videoQuality,
    customBitrateMbps,
    audioBitrateKbps,
    captureFraming,
  };

  const hasUnsavedCaptureChanges =
    settingsLoaded &&
    appliedCapture !== null &&
    JSON.stringify(currentCaptureState) !== JSON.stringify(appliedCapture);

  const handleSaveCaptureSettings = async () => {
    if (savingCapture) return;
    const nextApplied: CaptureFormState = {
      encoder: selectedEncoder,
      fps,
      resolution,
      bufferSeconds,
      audioTracks: audioTracks.map((t) => ({ ...t })),
      outputDevice,
      micDevice,
      gpuIndex,
      monitorIndex,
      videoQuality,
      customBitrateMbps,
      audioBitrateKbps,
      captureFraming,
    };
    setSavingCapture(true);
    try {
      const res = await invoke<{
        status: RecorderStatus;
        restarted: boolean;
        deferred_for_recording: boolean;
      }>("save_capture_settings", {
        settings: {
          encoder: selectedEncoder,
          fps,
          resolution: resolution ? Number(resolution) : null,
          buffer_seconds: bufferSeconds,
          audio_tracks: audioTracks,
          output_device: outputDevice || null,
          mic_device: micDevice || null,
          gpu_index: gpuIndex ? Number(gpuIndex) : null,
          monitor_index: monitorIndex ? Number(monitorIndex) : null,
          video_quality: videoQuality,
          custom_bitrate_mbps: customBitrateMbps,
          audio_bitrate_kbps: audioBitrateKbps,
          capture_framing: captureFraming,
        },
      });
      setAppliedCapture(nextApplied);
      setStatus(res.status);
      setActionError(null);
      if (res.restarted) {
        pushToast(
          "Settings saved",
          "Recorder restarted with your new video & audio settings.",
          "success",
          2800,
          "check"
        );
      } else if (res.deferred_for_recording) {
        pushToast(
          "Settings saved",
          "New video & audio settings will apply once recording stops.",
          "success",
          3200,
          "check"
        );
      } else {
        pushToast("Settings saved", "Video & audio settings updated.", "success", 2400, "check");
      }
    } catch (err) {
      setActionError(String(err));
      pushToast("Failed to save settings", String(err), "error");
    } finally {
      setSavingCapture(false);
    }
  };

  const handleCancelCaptureSettings = () => {
    if (!appliedCapture || savingCapture) return;
    setSelectedEncoder(appliedCapture.encoder);
    setFps(appliedCapture.fps);
    setResolution(appliedCapture.resolution);
    setBufferSeconds(appliedCapture.bufferSeconds);
    setAudioTracks(appliedCapture.audioTracks.map((t) => ({ ...t })));
    setOutputDevice(appliedCapture.outputDevice);
    setMicDevice(appliedCapture.micDevice);
    setGpuIndex(appliedCapture.gpuIndex);
    setMonitorIndex(appliedCapture.monitorIndex);
    setVideoQuality(appliedCapture.videoQuality);
    setCustomBitrateMbps(appliedCapture.customBitrateMbps);
    setAudioBitrateKbps(appliedCapture.audioBitrateKbps);
    setCaptureFraming(appliedCapture.captureFraming);
  };

  const openSettings = useCallback(() => {
    if (settingsCloseTimerRef.current !== null) {
      window.clearTimeout(settingsCloseTimerRef.current);
      settingsCloseTimerRef.current = null;
    }
    setSettingsClosing(false);
    setSettingsOpen(true);
  }, []);

  const requestCloseSettings = useCallback(
    (force = false) => {
      if (!settingsOpen || settingsClosing) return;
      if (!force && (hasUnsavedCaptureChanges || savingCapture)) {
        setUnsavedShakeKey((k) => k + 1);
        return;
      }
      if (settingsCloseTimerRef.current !== null) {
        window.clearTimeout(settingsCloseTimerRef.current);
        settingsCloseTimerRef.current = null;
      }
      if (reducedMotion) {
        setSettingsClosing(false);
        setSettingsOpen(false);
        return;
      }
      setSettingsClosing(true);
      settingsCloseTimerRef.current = window.setTimeout(() => {
        settingsCloseTimerRef.current = null;
        setSettingsOpen(false);
        setSettingsClosing(false);
      }, 150);
    },
    [settingsOpen, settingsClosing, hasUnsavedCaptureChanges, savingCapture, reducedMotion]
  );

  useEffect(() => {
    return () => {
      if (settingsCloseTimerRef.current !== null) {
        window.clearTimeout(settingsCloseTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    const root = document.documentElement;
    if (settingsOpen && enteredApp && windowVisible) {
      root.dataset.settingsOpen = "1";
    } else {
      delete root.dataset.settingsOpen;
    }
    return () => {
      delete root.dataset.settingsOpen;
    };
  }, [settingsOpen, enteredApp, windowVisible]);

  useEffect(() => {
    const onSettingsKeyDown = (e: KeyboardEvent) => {
      if (!enteredApp || !windowVisible) return;
      if (confirmExitOpen || updateModalOpen || Boolean(whatsNew)) return;
      if (e.key === "Escape") {
        if (globalMenuState && !globalMenuState.closing) return;
        if (settingsOpen && !settingsClosing) {
          e.preventDefault();
          requestCloseSettings();
        }
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key === ",") {
        e.preventDefault();
        if (settingsOpen && !settingsClosing) {
          requestCloseSettings();
        } else {
          openSettings();
        }
      }
    };
    window.addEventListener("keydown", onSettingsKeyDown);
    return () => window.removeEventListener("keydown", onSettingsKeyDown);
  }, [
    enteredApp,
    windowVisible,
    confirmExitOpen,
    updateModalOpen,
    whatsNew,
    globalMenuState,
    settingsOpen,
    settingsClosing,
    openSettings,
    requestCloseSettings,
  ]);

  useEffect(() => {
    const onVisibilityChange = () => {
      if (!document.hidden) {
        refreshStatus();
      }
    };
    document.addEventListener("visibilitychange", onVisibilityChange);

    if (status.mode !== "recording") {
      return () => document.removeEventListener("visibilitychange", onVisibilityChange);
    }

    const id = setInterval(() => {
      if (!document.hidden) {
        refreshStatus();
      }
    }, 1000);

    return () => {
      clearInterval(id);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [status.mode, refreshStatus]);

  useEffect(() => {
    uiSnapshotRef.current.activeTab = activeTab;
  }, [activeTab]);

  useEffect(() => {
    uiSnapshotRef.current.settingsOpen = settingsOpen && !settingsClosing;
  }, [settingsOpen, settingsClosing]);

  useEffect(() => {
    const keepAlive =
      downloading ||
      installingUpdate ||
      hasUnsavedCaptureChanges ||
      savingCapture ||
      editorBusy ||
      editingScreenshotActive;
    invoke("set_main_ui_keep_alive", { keepAlive }).catch(() => {});
  }, [
    downloading,
    installingUpdate,
    hasUnsavedCaptureChanges,
    savingCapture,
    editorBusy,
    editingScreenshotActive,
  ]);

  const handleClipsActiveViewChange = useCallback((view: string) => {
    uiSnapshotRef.current.clipsActiveView = view;
  }, []);

  const handlePlayingClipChange = useCallback((path: string | null) => {
    uiSnapshotRef.current.playingClipPath = path;
  }, []);

  const handlePlayingClipTimeChange = useCallback((secs: number) => {
    if (Number.isFinite(secs) && secs >= 0) {
      uiSnapshotRef.current.playingClipTime = secs;
    }
  }, []);

  const handleScreenshotsActiveViewChange = useCallback((view: string) => {
    uiSnapshotRef.current.screenshotsActiveView = view;
  }, []);

  const handleViewingShotChange = useCallback((path: string | null) => {
    uiSnapshotRef.current.viewingScreenshotPath = path;
  }, []);

  const handleEditingShotChange = useCallback((path: string | null) => {
    uiSnapshotRef.current.editingScreenshotPath = path;
    setEditingScreenshotActive(Boolean(path));
  }, []);

  const handleSettingsCategoryChange = useCallback((category: SettingsCategory) => {
    uiSnapshotRef.current.settingsCategory = category;
  }, []);

  const unloadMainUiForTray = useCallback(() => {
    // Capture live scroll position and active video playback position BEFORE clearing DOM/media.
    const scrollEl = mainContentRef.current;
    if (scrollEl) {
      if (activeTabRef.current === "clips") {
        uiSnapshotRef.current.clipsScrollTop = scrollEl.scrollTop;
      } else {
        uiSnapshotRef.current.screenshotsScrollTop = scrollEl.scrollTop;
      }
    }
    const activeVideo = document.querySelector<HTMLVideoElement>("video.clip-video");
    if (activeVideo && Number.isFinite(activeVideo.currentTime)) {
      uiSnapshotRef.current.playingClipTime = activeVideo.currentTime;
    }
    const snapCopy: MainUiSnapshot = { ...uiSnapshotRef.current };
    setRestoredSnapshot(snapCopy);
    invoke("save_main_ui_snapshot", { snapshot: JSON.stringify(snapCopy) }).catch(() => {});

    windowVisibleRef.current = false;
    setWindowVisible(false);
    setClipsLoaded(false);
    setScreenshotsLoaded(false);
    closeGlobalMenu();

    timersRef.current.forEach((id) => window.clearTimeout(id));
    timersRef.current.clear();
    setToasts([]);

    const clipSt = clipPreviewStateRef.current;
    if (clipSt.flushTimer !== null) {
      window.clearTimeout(clipSt.flushTimer);
      clipSt.flushTimer = null;
    }
    clipSt.queue.length = 0;
    clipSt.queuedSet.clear();
    clipSt.pendingUpdates.clear();
    clipSt.done.clear();

    const shotSt = shotPreviewStateRef.current;
    if (shotSt.flushTimer !== null) {
      window.clearTimeout(shotSt.flushTimer);
      shotSt.flushTimer = null;
    }
    shotSt.queue.length = 0;
    shotSt.queuedSet.clear();
    shotSt.pendingUpdates.clear();
    shotSt.done.clear();

    clearClipTracksCache();

    // Release all media elements & decoded images immediately before unmounting the UI tree.
    document.querySelectorAll<HTMLMediaElement>("video, audio").forEach((el) => {
      try {
        el.pause();
        el.removeAttribute("src");
        el.load();
      } catch {
        // ignore
      }
    });
    document.querySelectorAll<HTMLImageElement>("img").forEach((img) => {
      try {
        img.removeAttribute("src");
      } catch {
        // ignore
      }
    });

    setClips([]);
    setScreenshots([]);
    setLibraryMeta({
      favorites: [],
      folders: [],
      folder_items: {},
      bookmarks: {},
    });
  }, [closeGlobalMenu]);

  const reloadMainUiOnShow = useCallback(
    (force = false) => {
      if (!force && windowVisibleRef.current) return;
      const snapCopy: MainUiSnapshot = { ...uiSnapshotRef.current };
      setRestoredSnapshot(snapCopy);
      pendingScrollRestoreRef.current =
        snapCopy.activeTab === "clips" ? snapCopy.clipsScrollTop : snapCopy.screenshotsScrollTop;
      windowVisibleRef.current = true;
      setWindowVisible(true);
      refreshStatus();
      refreshClips();
      refreshScreenshots();
      invoke<LibraryMeta>("get_library_meta")
        .then((m) => {
          if (windowVisibleRef.current) setLibraryMeta(m);
        })
        .catch(() => {});
      invoke<CaptureTotals>("get_capture_totals")
        .then((t) => {
          if (windowVisibleRef.current) setCaptureTotals(t);
        })
        .catch(() => {});
    },
    [refreshStatus, refreshClips, refreshScreenshots]
  );

  // Restore saved scroll offset cleanly once the active library list has hydrated.
  useEffect(() => {
    if (!windowVisible) return;
    const targetScroll = pendingScrollRestoreRef.current;
    if (targetScroll === null) return;
    const ready = activeTab === "clips" ? clipsLoaded : screenshotsLoaded;
    if (!ready) return;
    pendingScrollRestoreRef.current = null;
    if (targetScroll > 0) {
      requestAnimationFrame(() => {
        if (mainContentRef.current) {
          mainContentRef.current.scrollTop = targetScroll;
        }
      });
    }
  }, [windowVisible, activeTab, clipsLoaded, screenshotsLoaded]);

  useEffect(() => {
    const unlistenPromise = listen<DownloadProgressEvent>(
      "download-progress",
      (event) => {
        const p = event.payload;
        if (p.id === "ffmpeg-download") {
          if (p.stage === "downloading" || p.stage === "extracting") {
            setFfmpegProgress({
              stage: p.stage,
              percent: typeof p.percent === "number" ? p.percent : null,
              detail: p.detail,
            });
          } else {
            setFfmpegProgress(null);
          }
        }
        if (p.stage === "downloading" || p.stage === "extracting") {
          upsertToast({
            id: p.id,
            title: p.title,
            description: p.detail,
            variant: "progress",
            progress: p.percent,
            persistent: true,
          });
        } else if (p.stage === "done") {
          upsertToast({
            id: p.id,
            title: p.title,
            description: p.detail,
            variant: "success",
            persistent: false,
            durationMs: 15000,
          });
        } else if (p.stage === "error") {
          upsertToast({
            id: p.id,
            title: `${p.title} failed`,
            description: p.detail,
            variant: "error",
            persistent: false,
            durationMs: 15000,
          });
        }
      }
    );

    const unlistenShortcut = listen<{
      action: string;
      detail: string | null;
      error: string | null;
    }>("shortcut-action", (event) => {
      const p = event.payload;
      if (windowVisibleRef.current) {
        refreshStatus();
      }
      if (p.action === "replay_saved") {
        if (windowVisibleRef.current) {
          refreshClips();
          invoke<CaptureTotals>("get_capture_totals").then(setCaptureTotals).catch(() => {});
          invoke<LibraryMeta>("get_library_meta").then(setLibraryMeta).catch(() => {});
        }
        const fileName = p.detail?.split(/[\\/]/).pop() ?? "Replay saved";
        pushToast(`Replay clip saved (${clipShortcut})`, fileName, "success", undefined, "film");
      } else if (p.action === "recording_started") {
        pushToast(
          `Recording started (${recordShortcut})`,
          p.detail ?? "Capturing primary monitor.",
          "default",
          undefined,
          "record"
        );
      } else if (p.action === "recording_stopped") {
        if (windowVisibleRef.current) {
          refreshClips();
          invoke<CaptureTotals>("get_capture_totals").then(setCaptureTotals).catch(() => {});
          invoke<LibraryMeta>("get_library_meta").then(setLibraryMeta).catch(() => {});
        }
        pushToast(
          `Recording stopped (${recordShortcut})`,
          p.detail ?? "Saved to your clips library.",
          "success",
          undefined,
          "film"
        );
      } else if (p.action === "bookmark_added") {
        pushToast("Bookmark added", p.detail ?? "Marker dropped on timeline.", "success", 2500, "check");
      } else if (p.action === "buffer_started") {
        pushToast("Clipping started", "Listening in the background.", "default", undefined, "record");
      } else if (p.action === "buffer_stopped") {
        pushToast("Clipping stopped", undefined, "default");
      } else if (p.error) {
        pushToast("Shortcut action failed", p.error, "error");
      }
    });

    const unlistenRecorderStatus = listen<RecorderStatus>("recorder-status-changed", (event) => {
      if (event.payload) {
        setStatus(event.payload);
        if (!event.payload.last_error) {
          setActionError(null);
        }
      }
    });

    const unlistenTrayNav = listen<Tab | "settings">("tray-navigate", (event) => {
      setEnteredApp(true);
      if (event.payload === "settings") {
        openSettings();
      } else {
        if (settingsCloseTimerRef.current !== null) {
          window.clearTimeout(settingsCloseTimerRef.current);
          settingsCloseTimerRef.current = null;
        }
        setSettingsClosing(false);
        setSettingsOpen(false);
        setActiveTab(event.payload);
      }
    });

    const unlistenShotSaved = listen<string>("screenshot-saved", () => {
      if (!windowVisibleRef.current) return;
      refreshScreenshots();
      refreshStorageSense();
      invoke<CaptureTotals>("get_capture_totals").then(setCaptureTotals).catch(() => {});
    });

    const unlistenShotBlocked = listen<string>("screenshot-storage-blocked", (event) => {
      pushToast(
        "Storage limit reached",
        event.payload || "Screenshots storage limit reached.",
        "error",
        5000,
        "alert"
      );
      if (windowVisibleRef.current) {
        refreshStorageSense();
      }
    });

    const unlistenColorPicked = listen<{
      hex: string;
      formatted: string;
      r: number;
      g: number;
      b: number;
    }>("color-picked", (event) => {
      const { hex, formatted, r, g, b } = event.payload;
      pushToast(`Copied ${formatted || hex}`, `${hex} • RGB(${r}, ${g}, ${b})`, "success", undefined, "check");
    });

    const unlistenConfirmExit = listen("confirm-exit-requested", () => {
      windowVisibleRef.current = true;
      setWindowVisible(true);
      setConfirmExitOpen(true);
    });
    const unlistenWinVis = listen<boolean>("main-window-visibility", (event) => {
      const visible = Boolean(event.payload);
      if (visible) {
        reloadMainUiOnShow();
      } else {
        unloadMainUiForTray();
      }
    });

    // Safety net: if WebView2 resumes from suspension and becomes visible before/without
    // receiving the visibility event, restore the main UI immediately on any visibility,
    // focus, or input event.
    const recoverIfVisible = () => {
      if (!windowVisibleRef.current) {
        const win = getCurrentWindow();
        Promise.all([win.isVisible(), win.isMinimized()])
          .then(([visible, minimized]) => {
            if (visible && !minimized && !windowVisibleRef.current) {
              reloadMainUiOnShow();
            }
          })
          .catch(() => {});
      }
    };
    document.addEventListener("visibilitychange", recoverIfVisible);
    window.addEventListener("focus", recoverIfVisible);
    window.addEventListener("pointermove", recoverIfVisible);
    window.addEventListener("keydown", recoverIfVisible);

    return () => {
      document.removeEventListener("visibilitychange", recoverIfVisible);
      window.removeEventListener("focus", recoverIfVisible);
      window.removeEventListener("pointermove", recoverIfVisible);
      window.removeEventListener("keydown", recoverIfVisible);
      unlistenPromise.then((unlisten) => unlisten());
      unlistenShortcut.then((unlisten) => unlisten());
      unlistenRecorderStatus.then((unlisten) => unlisten());
      unlistenTrayNav.then((unlisten) => unlisten());
      unlistenShotSaved.then((unlisten) => unlisten());
      unlistenShotBlocked.then((unlisten) => unlisten());
      unlistenColorPicked.then((unlisten) => unlisten());
      unlistenConfirmExit.then((unlisten) => unlisten());
      unlistenWinVis.then((unlisten) => unlisten());
    };
  }, [upsertToast, refreshStatus, refreshClips, refreshScreenshots, refreshStorageSense, pushToast, clipShortcut, recordShortcut, reloadMainUiOnShow, unloadMainUiForTray, openSettings]);

  useEffect(() => {
    try {
      localStorage.removeItem("moment_home_cache_v1");
    } catch {
      // ignore
    }
    const win = getCurrentWindow();
    Promise.all([
      invoke<{
        snapshot: string | null;
        pending_nav: string | null;
        already_booted: boolean;
        show_on_ready: boolean;
        should_be_visible: boolean;
      }>("get_main_ui_bootstrap").catch(() => ({
        snapshot: null,
        pending_nav: null,
        already_booted: false,
        show_on_ready: false,
        should_be_visible: true,
      })),
      win.isVisible().catch(() => true),
      win.isMinimized().catch(() => false),
    ]).then(([boot, visible, minimized]) => {
      if (boot.already_booted) {
        // Window was recreated after full tray WebView2 teardown: don't auto-restart a manually
        // stopped replay buffer or re-run the startup auto-update check.
        autoStartedBufferRef.current = true;
        autoCheckedUpdatesRef.current = true;
      }

      if (boot.snapshot) {
        try {
          const parsed = JSON.parse(boot.snapshot) as Partial<MainUiSnapshot>;
          const merged: MainUiSnapshot = {
            ...DEFAULT_UI_SNAPSHOT,
            ...parsed,
            activeTab: parsed.activeTab === "screenshots" ? "screenshots" : "clips",
          };
          uiSnapshotRef.current = merged;
          setRestoredSnapshot(merged);
          setActiveTab(merged.activeTab);
          if (merged.settingsOpen) {
            setSettingsOpen(true);
          }
        } catch {
          // ignore corrupt snapshot
        }
      }

      if (boot.pending_nav) {
        setEnteredApp(true);
        if (boot.pending_nav === "settings") {
          uiSnapshotRef.current.settingsOpen = true;
          setSettingsOpen(true);
        } else if (boot.pending_nav === "clips" || boot.pending_nav === "screenshots") {
          uiSnapshotRef.current.settingsOpen = false;
          uiSnapshotRef.current.activeTab = boot.pending_nav;
          setSettingsOpen(false);
          setActiveTab(boot.pending_nav);
        }
      }

      // Trust Rust's authoritative `should_be_visible` flag (plus `show_on_ready`) so cold start
      // never races against `tauri.conf.json`'s initial `visible: false` and renders blank.
      if (boot.show_on_ready || boot.should_be_visible || (visible && !minimized)) {
        reloadMainUiOnShow(true);
        if (boot.show_on_ready) {
          invoke("show_main_window_ready").catch(() => {});
        }
      } else {
        unloadMainUiForTray();
      }
    });
  }, [reloadMainUiOnShow, unloadMainUiForTray]);

  useEffect(() => {
    if (settingsOpen) {
      refreshStorageSense();
      refreshPendingMigrations();
    }
  }, [settingsOpen, clips.length, screenshots.length, refreshStorageSense, refreshPendingMigrations]);

  const handleDownloadFfmpeg = async () => {
    setDownloading(true);
    setFfmpegProgress({
      stage: "downloading",
      percent: 0,
      detail: "Connecting to gyan.dev...",
    });
    setInstallError(null);
    try {
      const res = await invoke<EnvironmentReport>("download_ffmpeg");
      setReport(res);
    } catch (err) {
      setInstallError(String(err));
    } finally {
      setDownloading(false);
      setFfmpegProgress(null);
    }
  };

  const handleUninstallDependencies = async () => {
    setChecking(true);
    setInstallError(null);
    try {
      const res = await invoke<EnvironmentReport>("uninstall_dependencies");
      setReport(res);
      pushToast(
        "Dependencies uninstalled",
        "Removed local clip processing tools.",
        "default",
        undefined,
        "trash"
      );
    } catch (err) {
      setInstallError(String(err));
    } finally {
      setChecking(false);
    }
  };

  const handleSetCustomDir = async (dir: string) => {
    setChecking(true);
    setInstallError(null);
    try {
      const res = await invoke<EnvironmentReport>("set_custom_ffmpeg_dir", {
        dir,
      });
      setReport(res);
    } catch (err) {
      setInstallError(String(err));
    } finally {
      setChecking(false);
    }
  };

  const handleChangeClipsDir = async () => {
    setInstallError(null);
    try {
      const res = await invoke<EnvironmentReport | null>("pick_clips_dir");
      if (res) {
        setReport(res);
        await refreshClips();
        refreshStorageSense();
        refreshPendingMigrations();
        pushToast("Clips folder updated", res.clips_dir, "success", undefined, "folder");
      }
    } catch (err) {
      setInstallError(String(err));
    }
  };

  const handleMigrateClips = async () => {
    if (migratingClips) return;
    setMigratingClips(true);
    try {
      const res = await invoke<MigrationResult>("migrate_clips_storage");
      if (res.failed_files === 0) {
        setPendingMigrations((prev) => ({ ...prev, clips: null }));
      } else {
        void refreshPendingMigrations();
      }
      const folderPart =
        res.moved_folders > 0
          ? ` across ${res.moved_folders} ${res.moved_folders === 1 ? "folder" : "folders"}`
          : "";
      if (res.failed_files > 0) {
        pushToast(
          "Clips partially migrated",
          `Moved ${res.moved_files} ${res.moved_files === 1 ? "clip" : "clips"}${folderPart}. ${res.failed_files} skipped${res.error_sample ? `: ${res.error_sample}` : "."}`,
          "default",
          5000,
          "folder"
        );
      } else {
        pushToast(
          "Clips migrated",
          `Moved ${res.moved_files} ${res.moved_files === 1 ? "clip" : "clips"}${folderPart} to the new storage folder.`,
          "success",
          4000,
          "folder"
        );
      }
      // Refresh library & metadata in the background so the button clears immediately
      void refreshClips();
      invoke<LibraryMeta>("get_library_meta")
        .then((m) => setLibraryMeta(m))
        .catch(() => {});
      void refreshStorageSense();
    } catch (err) {
      pushToast("Clip migration failed", String(err), "error");
    } finally {
      setMigratingClips(false);
    }
  };

  const handleContinue = async (quickSetup?: QuickSetupSelection) => {
    if (quickSetup) {
      setFps(quickSetup.fps);
      setResolution(quickSetup.resolution);
      setBufferSeconds(quickSetup.bufferSeconds);
      try {
        await invoke("save_capture_settings", {
          settings: {
            encoder: selectedEncoder,
            fps: quickSetup.fps,
            resolution: quickSetup.resolution ? Number(quickSetup.resolution) : null,
            buffer_seconds: quickSetup.bufferSeconds,
            audio_tracks: audioTracks,
            output_device: outputDevice || null,
            mic_device: micDevice || null,
            gpu_index: gpuIndex === "" ? null : Number(gpuIndex),
            monitor_index: monitorIndex === "" ? null : Number(monitorIndex),
            video_quality: videoQuality,
            custom_bitrate_mbps: customBitrateMbps,
            audio_bitrate_kbps: audioBitrateKbps,
            capture_framing: captureFraming,
          },
        });
        setAppliedCapture((prev) =>
          prev
            ? {
                ...prev,
                fps: quickSetup.fps,
                resolution: quickSetup.resolution,
                bufferSeconds: quickSetup.bufferSeconds,
              }
            : prev
        );
      } catch {
        // Non-fatal
      }
      try {
        const st = await invoke<{
          start_with_windows: boolean;
          start_minimized: boolean;
          minimize_to_tray_on_exit: boolean;
        }>("set_startup_settings", {
          startWithWindows: quickSetup.startWithWindows,
          startMinimized: quickSetup.startWithWindows ? true : startMinimized,
          minimizeToTrayOnExit,
        });
        setStartWithWindows(st.start_with_windows);
        setStartMinimized(st.start_minimized);
        setMinimizeToTrayOnExit(st.minimize_to_tray_on_exit);
      } catch {
        // Non-fatal
      }
    }
    try {
      await invoke("complete_setup");
    } catch {
      // Non-fatal
    }
    setEnteredApp(true);
    setActiveTab("clips");
    refreshClips();
  };

  const handleStartRecording = async () => {
    setActionError(null);
    try {
      const st = await invoke<RecorderStatus>("start_recording", {
        encoder: selectedEncoder,
        fps,
        resolution: resolution ? Number(resolution) : null,
        audioTracks,
      });
      setStatus(st);
      const detail = st.buffer_paused_for_recording
        ? "Clipping disabled while recording"
        : "Capturing primary monitor";
      invoke("notify_screen", {
        title: "Recording started",
        detail,
        variant: "default",
      }).catch(() => {});
    } catch (err) {
      const msg = String(err);
      if (msg.startsWith("Storage limit reached: ")) {
        const detail = msg.slice("Storage limit reached: ".length);
        setActionError(detail);
        pushToast("Storage limit reached", detail, "error", 5000, "alert");
      } else {
        setActionError(msg);
      }
    }
  };

  const handleStopRecording = async () => {
    setActionError(null);
    try {
      const wasRecording = status.mode === "recording";
      const st = await invoke<RecorderStatus>("stop_recording");
      setStatus(st);
      await refreshClips();
      if (wasRecording) {
        const detail =
          st.mode === "buffering"
            ? "Saved to your clips library • Clipping restarted"
            : "Saved to your clips library";
        pushToast("Capture stopped", detail, "success", undefined, "film");
        invoke("notify_screen", {
          title: "Recording stopped",
          detail,
          variant: "success",
        }).catch(() => {});
      }
    } catch (err) {
      setActionError(String(err));
    }
  };

  const handleRestartRecorder = async () => {
    setActionError(null);
    try {
      const st = await invoke<RecorderStatus>("restart_recorder");
      setStatus(st);
      pushToast(
        "Recorder restarted",
        st.mode === "recording"
          ? "Recording restarted with current settings."
          : "Clipping restarted and listening.",
        "success",
        undefined,
        "record"
      );
    } catch (err) {
      pushToast("Restart recorder failed", String(err), "error");
    }
  };

  const handleStartBuffer = async () => {
    setActionError(null);
    try {
      const st = await invoke<RecorderStatus>("start_replay_buffer", {
        encoder: selectedEncoder,
        fps,
        resolution: resolution ? Number(resolution) : null,
        bufferSeconds,
        audioTracks,
      });
      setStatus(st);
    } catch (err) {
      setActionError(String(err));
    }
  };

  const handleSaveReplay = async () => {
    setActionError(null);
    try {
      const savedPath = await invoke<string>("save_replay_clip");
      await refreshClips();
      const fileName = savedPath.split(/[\\/]/).pop() ?? savedPath;
      pushToast("Replay clip saved", fileName, "success", undefined, "film");
      invoke("notify_screen", {
        title: "Replay clip saved",
        detail: fileName,
        variant: "success",
      }).catch(() => {});
    } catch (err) {
      const msg = String(err);
      if (msg.startsWith("Storage limit reached: ")) {
        const detail = msg.slice("Storage limit reached: ".length);
        setActionError(detail);
        pushToast("Storage limit reached", detail, "error", 5000, "alert");
      } else {
        setActionError(msg);
      }
    }
  };

  const handleDeleteClips = async (paths: string[], useRecycleBin = true) => {
    setActionError(null);
    // Release any active <video>/<audio> elements in WebView2 that hold a file handle
    let releasedAny = false;
    document.querySelectorAll<HTMLMediaElement>("video, audio").forEach((el) => {
      if (el.getAttribute("src") || el.currentSrc) {
        releasedAny = true;
        try {
          el.pause();
          el.removeAttribute("src");
          el.load();
        } catch {
          // ignore
        }
      }
    });
    if (releasedAny) {
      await new Promise((r) => window.setTimeout(r, 25));
    }
    try {
      const res = await invoke<{
        deleted: string[];
        failed: { path: string; error: string }[];
      }>("delete_clips", { paths, useRecycleBin });

      if (res.deleted.length > 0) {
        const deletedSet = new Set(res.deleted);
        setClips((prev) => prev.filter((c) => !deletedSet.has(c.path)));
        pushToast(
          res.deleted.length === 1
            ? useRecycleBin
              ? "Clip moved to Recycle Bin"
              : "Clip deleted"
            : useRecycleBin
            ? `${res.deleted.length} clips moved to Recycle Bin`
            : `${res.deleted.length} clips deleted`,
          undefined,
          "default",
          undefined,
          "trash"
        );
      }
      if (res.failed.length > 0) {
        const firstErr = res.failed[0].error;
        const msg =
          res.failed.length === 1
            ? firstErr
            : `${res.failed.length} clips could not be deleted (${firstErr})`;
        setActionError(msg);
        pushToast("Some clips couldn't be deleted", msg, "error");
      }
      refreshClips();
      invoke<LibraryMeta>("get_library_meta")
        .then(setLibraryMeta)
        .catch(() => {});
    } catch (err) {
      setActionError(String(err));
    }
  };

  const handleChangeScreenshotsDir = async () => {
    setInstallError(null);
    try {
      const res = await invoke<string | null>("pick_screenshots_dir");
      if (res) {
        setScreenshotsDir(res);
        await refreshScreenshots();
        refreshStorageSense();
        refreshPendingMigrations();
        pushToast("Screenshots folder updated", res, "success", undefined, "folder");
      }
    } catch (err) {
      setInstallError(String(err));
    }
  };

  const handleMigrateScreenshots = async () => {
    if (migratingScreenshots) return;
    setMigratingScreenshots(true);
    try {
      const res = await invoke<MigrationResult>("migrate_screenshots_storage");
      if (res.failed_files === 0) {
        setPendingMigrations((prev) => ({ ...prev, screenshots: null }));
      } else {
        void refreshPendingMigrations();
      }
      if (res.failed_files > 0) {
        pushToast(
          "Screenshots partially migrated",
          `Moved ${res.moved_files} ${res.moved_files === 1 ? "screenshot" : "screenshots"}. ${res.failed_files} skipped${res.error_sample ? `: ${res.error_sample}` : "."}`,
          "default",
          5000,
          "folder"
        );
      } else {
        pushToast(
          "Screenshots migrated",
          `Moved ${res.moved_files} ${res.moved_files === 1 ? "screenshot" : "screenshots"} to the new storage folder.`,
          "success",
          4000,
          "folder"
        );
      }
      // Refresh library & metadata in the background so the button clears immediately
      void refreshScreenshots();
      invoke<LibraryMeta>("get_library_meta")
        .then((m) => setLibraryMeta(m))
        .catch(() => {});
      void refreshStorageSense();
    } catch (err) {
      pushToast("Screenshot migration failed", String(err), "error");
    } finally {
      setMigratingScreenshots(false);
    }
  };

  const handleToggleFavorite = useCallback(
    async (paths: string[], favorite: boolean) => {
      try {
        const updated = await invoke<LibraryMeta>("toggle_favorite", { paths, favorite });
        setLibraryMeta(updated);
      } catch (err) {
        pushToast("Favorite failed", String(err), "error");
      }
    },
    [pushToast]
  );

  const handleCreateFolder = useCallback(
    async (kind: "clips" | "screenshots", name: string) => {
      const updated = await invoke<LibraryMeta>("create_library_folder", { kind, name });
      setLibraryMeta(updated);
      pushToast("Folder created", name.trim(), "success", undefined, "folder");
    },
    [pushToast]
  );

  const handleRenameFolder = useCallback(
    async (folderId: string, name: string) => {
      const updated = await invoke<LibraryMeta>("rename_library_folder", { folderId, name });
      setLibraryMeta(updated);
      pushToast("Folder renamed", name.trim(), "success", undefined, "folder");
    },
    [pushToast]
  );

  const handleDeleteFolder = useCallback(
    async (folderId: string, folderName: string, filesDeleted = false) => {
      try {
        const updated = await invoke<LibraryMeta>("delete_library_folder", { folderId });
        setLibraryMeta(updated);
        pushToast(
          "Folder deleted",
          filesDeleted ? `${folderName} removed` : `${folderName} removed (files kept)`,
          "default",
          undefined,
          "folder"
        );
      } catch (err) {
        pushToast("Delete folder failed", String(err), "error");
      }
    },
    [pushToast]
  );

  const handleSetClipBookmarks = useCallback(
    async (path: string, timestamps: number[]) => {
      try {
        const updated = await invoke<LibraryMeta>("set_clip_bookmarks", { path, timestamps });
        setLibraryMeta(updated);
      } catch (err) {
        pushToast("Bookmark update failed", String(err), "error");
      }
    },
    [pushToast]
  );

  const handleCopyClipToClipboard = useCallback(
    async (path: string, name: string) => {
      try {
        await invoke("copy_clip_to_clipboard", { path });
        pushToast(
          "Video copied to clipboard",
          `${name} — press Ctrl+V in Discord to share`,
          "success",
          3600,
          "check"
        );
      } catch (err) {
        pushToast("Copy failed", String(err), "error");
      }
    },
    [pushToast]
  );

  const handleExportClipForDiscord = useCallback(
    async (path: string, maxMb: number, clipName?: string) => {
      const toastId = `discord_export_${Date.now()}`;
      upsertToast({
        id: toastId,
        title: `Compressing for Discord (${maxMb} MB)...`,
        description: clipName || path.split(/[\\/]/).pop() || "Encoding clip",
        variant: "progress",
        icon: "progress",
        persistent: true,
      });
      try {
        const res = await invoke<{
          path: string;
          size_bytes: number;
          copied_to_clipboard: boolean;
        }>("export_clip_for_discord", {
          path,
          maxMb,
          copyToClipboard: true,
        });
        await refreshClips();
        const mb = (res.size_bytes / (1024 * 1024)).toFixed(1);
        const fileName = res.path.split(/[\\/]/).pop() ?? res.path;
        upsertToast({
          id: toastId,
          title: res.copied_to_clipboard ? `Ready for Discord (${mb} MB)` : `Exported (${mb} MB)`,
          description: res.copied_to_clipboard
            ? `${fileName} — copied to clipboard, press Ctrl+V in Discord`
            : fileName,
          variant: "success",
          icon: "check",
          persistent: false,
          durationMs: 5000,
        });
      } catch (err) {
        const msg = String(err);
        upsertToast({
          id: toastId,
          title: msg.startsWith("Storage limit reached: ")
            ? "Storage limit reached"
            : "Discord export failed",
          description: msg.replace(/^Storage limit reached:\s*/, ""),
          variant: "error",
          icon: "alert",
          persistent: false,
          durationMs: 5000,
        });
      }
    },
    [upsertToast, refreshClips]
  );

  const handleAssignToFolder = useCallback(
    async (paths: string[], folderId: string | null, folderName?: string) => {
      try {
        const updated = await invoke<LibraryMeta>("assign_items_to_folder", { paths, folderId });
        setLibraryMeta(updated);
        const label = paths.length === 1 ? "1 item" : `${paths.length} items`;
        pushToast(
          folderId ? "Added to folder" : "Removed from folder",
          folderId && folderName ? `${label} → ${folderName}` : label,
          "success",
          undefined,
          "folder"
        );
      } catch (err) {
        pushToast("Move failed", String(err), "error");
      }
    },
    [pushToast]
  );

  const handleChangeScreenshotSettings = async (
    copyToClipboard: boolean,
    saveToStorage: boolean,
    showPreview: boolean,
    quality: string,
    highlightStyle: string
  ) => {
    setScreenshotCopyToClipboard(copyToClipboard);
    setScreenshotSaveToStorage(saveToStorage);
    setScreenshotShowPreview(showPreview);
    setScreenshotQuality(quality);
    setScreenshotHighlightStyle(highlightStyle);
    try {
      const res = await invoke<{
        copy_to_clipboard: boolean;
        save_to_storage: boolean;
        show_preview: boolean;
        quality: string;
        highlight_style: string;
        screenshots_dir: string;
      }>("set_screenshot_settings", {
        copyToClipboard,
        saveToStorage,
        showPreview,
        quality,
        highlightStyle,
      });
      setScreenshotCopyToClipboard(res.copy_to_clipboard);
      setScreenshotSaveToStorage(res.save_to_storage);
      setScreenshotShowPreview(Boolean(res.show_preview));
      if (res.quality) setScreenshotQuality(res.quality);
      if (res.highlight_style) setScreenshotHighlightStyle(res.highlight_style);
      setScreenshotsDir(res.screenshots_dir);
    } catch (err) {
      pushToast("Screenshot setting failed", String(err), "error");
    }
  };

  const handleChangeNameFormats = async (
    nextClipFormat: string,
    nextRecordingFormat: string,
    nextScreenshotFormat: string
  ) => {
    setClipNameFormat(nextClipFormat);
    setRecordingNameFormat(nextRecordingFormat);
    setScreenshotNameFormat(nextScreenshotFormat);
    try {
      await invoke("set_name_formats", {
        clipNameFormat: nextClipFormat,
        recordingNameFormat: nextRecordingFormat,
        screenshotNameFormat: nextScreenshotFormat,
      });
    } catch {
      // ignore
    }
  };

  const handleChangeOrganizeClipsByGame = async (enabled: boolean) => {
    setOrganizeClipsByGame(enabled);
    try {
      const saved = await invoke<boolean>("set_organize_clips_by_game", { enabled });
      setOrganizeClipsByGame(Boolean(saved));
    } catch (err) {
      setOrganizeClipsByGame(!enabled);
      pushToast("Storage setting failed", String(err), "error");
    }
  };

  const handleChangeStorageSense = (
    clipsEnabled: boolean,
    clipsMaxGb: number,
    screenshotsEnabled: boolean,
    screenshotsMaxMb: number
  ) => {
    setStorageSenseClipsEnabled(clipsEnabled);
    setStorageSenseClipsMaxGb(clipsMaxGb);
    setStorageSenseScreenshotsEnabled(screenshotsEnabled);
    setStorageSenseScreenshotsMaxMb(screenshotsMaxMb);
    if (storageSenseSaveTimerRef.current !== null) {
      window.clearTimeout(storageSenseSaveTimerRef.current);
    }
    storageSenseSaveTimerRef.current = window.setTimeout(() => {
      storageSenseSaveTimerRef.current = null;
      invoke<{
        clips_enabled: boolean;
        clips_max_gb: number;
        clips_used_bytes: number;
        screenshots_enabled: boolean;
        screenshots_max_mb: number;
        screenshots_used_bytes: number;
      }>("set_storage_sense_settings", {
        clipsEnabled,
        clipsMaxGb,
        screenshotsEnabled,
        screenshotsMaxMb,
      })
        .then((s) => {
          setStorageSenseClipsUsedBytes(s.clips_used_bytes);
          setStorageSenseScreenshotsUsedBytes(s.screenshots_used_bytes);
        })
        .catch(() => {});
    }, 120);
  };

  const handleOpenFolder = async () => {
    try {
      await invoke("open_clips_folder");
    } catch (err) {
      setActionError(String(err));
    }
  };

  const handleTakeScreenshot = async () => {
    setActionError(null);
    try {
      await invoke("trigger_screenshot");
    } catch (err) {
      setActionError(String(err));
    }
  };

  const handlePickColor = async () => {
    setActionError(null);
    try {
      await invoke("trigger_color_picker");
    } catch (err) {
      setActionError(String(err));
    }
  };

  const handleDeleteScreenshots = async (paths: string[], useRecycleBin = true) => {
    setActionError(null);
    try {
      const res = await invoke<{
        deleted: string[];
        failed: { path: string; error: string }[];
      }>("delete_screenshots", { paths, useRecycleBin });

      if (res.deleted.length > 0) {
        const deletedSet = new Set(res.deleted);
        setScreenshots((prev) => prev.filter((s) => !deletedSet.has(s.path)));
        pushToast(
          res.deleted.length === 1
            ? useRecycleBin
              ? "Screenshot moved to Recycle Bin"
              : "Screenshot deleted"
            : useRecycleBin
            ? `${res.deleted.length} screenshots moved to Recycle Bin`
            : `${res.deleted.length} screenshots deleted`,
          undefined,
          "default",
          undefined,
          "trash"
        );
      }
      if (res.failed.length > 0) {
        const firstErr = res.failed[0].error;
        const msg =
          res.failed.length === 1
            ? firstErr
            : `${res.failed.length} screenshots could not be deleted (${firstErr})`;
        setActionError(msg);
        pushToast("Some screenshots couldn't be deleted", msg, "error");
      }
      refreshScreenshots();
      invoke<LibraryMeta>("get_library_meta")
        .then(setLibraryMeta)
        .catch(() => {});
    } catch (err) {
      setActionError(String(err));
    }
  };

  const handleOpenScreenshotsFolder = async () => {
    try {
      await invoke("open_screenshots_folder");
    } catch (err) {
      setActionError(String(err));
    }
  };

  const renderGlobalMenu = () =>
    globalMenuState && (
      <div
        ref={globalMenuRef}
        key={globalMenuState.key}
        className={`context-menu context-menu-wide ${globalMenuState.closing ? "is-closing" : ""}`}
        style={{ left: globalMenuState.value.x, top: globalMenuState.value.y }}
        onClick={(e) => e.stopPropagation()}
        onContextMenu={(e) => e.preventDefault()}
      >
        {globalMenuState.value.selectedText && (
          <>
            <button
              type="button"
              className="context-item"
              onClick={() => {
                navigator.clipboard.writeText(globalMenuState.value.selectedText).catch(() => {});
                closeGlobalMenu();
              }}
            >
              <Copy size={14} />
              <span>Copy</span>
            </button>
            <div className="context-divider" />
          </>
        )}
        <button
          type="button"
          className="context-item"
          onClick={() => {
            refreshClips();
            runCheck(false);
            closeGlobalMenu();
          }}
        >
          <RefreshCw size={14} />
          <span>Refresh</span>
        </button>
        <button
          type="button"
          className="context-item"
          onClick={() => {
            handleOpenFolder();
            closeGlobalMenu();
          }}
        >
          <FolderOpen size={14} />
          <span>Open Clips Folder</span>
        </button>
        <div className="context-divider" />
        <button
          type="button"
          className="context-item"
          onClick={() => {
            applyZoom(uiZoom + 0.1);
            closeGlobalMenu();
          }}
        >
          <ZoomIn size={14} />
          <span>Zoom In</span>
          <kbd className="menu-kbd">Ctrl+</kbd>
        </button>
        <button
          type="button"
          className="context-item"
          onClick={() => {
            applyZoom(uiZoom - 0.1);
            closeGlobalMenu();
          }}
        >
          <ZoomOut size={14} />
          <span>Zoom Out</span>
          <kbd className="menu-kbd">Ctrl-</kbd>
        </button>
        <button
          type="button"
          className="context-item"
          onClick={() => {
            applyZoom(DEFAULT_UI_ZOOM);
            closeGlobalMenu();
          }}
        >
          <RotateCcw size={14} />
          <span>Reset Zoom</span>
          <kbd className="menu-kbd">Ctrl+0</kbd>
        </button>
      </div>
    );

  const renderConfirmExitModal = () =>
    confirmExitOpen && (
      <div
        className="modal-backdrop"
        role="dialog"
        aria-modal="true"
        aria-label="Confirm exit"
        onMouseDown={(e) => {
          if (e.target === e.currentTarget) {
            e.stopPropagation();
            setConfirmExitOpen(false);
          }
        }}
      >
        <div className="modal-card modal-card-wide" onMouseDown={(e) => e.stopPropagation()}>
          <div className="modal-header">
            <div className="modal-title-group">
              <span className="modal-icon-badge is-danger">
                <AlertCircle size={15} />
              </span>
              <h3>Exit Moment?</h3>
            </div>
            <button
              type="button"
              className="modal-close-btn"
              aria-label="Close"
              onClick={() => setConfirmExitOpen(false)}
            >
              <X size={15} />
            </button>
          </div>
          <div className="modal-body">
            <p className="modal-warn-text">
              Closing Moment completely will stop background clipping and recording, so you won&apos;t be able to clip or use global shortcuts until you reopen it.
            </p>
          </div>
          <div className="modal-actions">
            <button
              type="button"
              className="btn btn-ghost modal-action-left"
              onClick={async () => {
                await handleChangeStartup(startWithWindows, startMinimized, true);
                setConfirmExitOpen(false);
                appWindow.close();
              }}
            >
              Minimize to Tray Instead
            </button>
            <button
              type="button"
              className="btn btn-secondary"
              onClick={() => setConfirmExitOpen(false)}
            >
              Cancel
            </button>
            <button
              type="button"
              className="btn btn-danger"
              onClick={() => {
                invoke("exit_app").catch(() => {});
              }}
            >
              Exit
            </button>
          </div>
        </div>
      </div>
    );

  const handleToggleTelemetry = async (enabled: boolean) => {
    setTelemetryEnabled(enabled);
    try {
      const saved = await invoke<boolean>("set_telemetry_enabled", { enabled });
      setTelemetryEnabled(saved);
    } catch (err) {
      setTelemetryEnabled(!enabled);
      pushToast("Privacy setting failed", String(err), "error");
    }
  };

  const handleToggleAutoCheckUpdates = async (enabled: boolean) => {
    setAutoCheckUpdates(enabled);
    try {
      const saved = await invoke<boolean>("set_auto_check_updates", { enabled });
      setAutoCheckUpdates(saved);
    } catch (err) {
      setAutoCheckUpdates(!enabled);
      pushToast("Update setting failed", String(err), "error");
    }
  };

  const handleUpdateFound = useCallback((info: AvailableUpdateInfo) => {
    setAvailableUpdate(info);
    setUpdateInstallError(null);
    setUpdateModalOpen(true);
  }, []);

  const handleInstallUpdate = useCallback(async (info: AvailableUpdateInfo) => {
    if (!info.downloadUrl) {
      setUpdateInstallError("No downloadable Windows installer was found on this release.");
      return;
    }
    setInstallingUpdate(true);
    setUpdateInstallError(null);
    try {
      if (info.downloadUrl === "__simulate_update__") {
        await invoke("simulate_update");
        setInstallingUpdate(false);
        setUpdateModalOpen(false);
        setAvailableUpdate(null);
        setWhatsNew({
          version: info.latestVersion,
          notes: info.notes,
        });
        return;
      }
      await invoke("install_update", {
        downloadUrl: info.downloadUrl,
        version: info.latestVersion,
        notes: info.notes,
      });
    } catch (err) {
      setUpdateInstallError(String(err));
      setInstallingUpdate(false);
    }
  }, []);

  const renderUpdateAvailableModal = () =>
    updateModalOpen &&
    availableUpdate && (
      <div
        className="modal-backdrop"
        role="dialog"
        aria-modal="true"
        aria-label="Update available"
        onMouseDown={(e) => {
          if (e.target === e.currentTarget) {
            e.stopPropagation();
            if (!installingUpdate) setUpdateModalOpen(false);
          }
        }}
      >
        <div
          className="modal-card update-modal-card"
          onMouseDown={(e) => e.stopPropagation()}
        >
          <div className="modal-header">
            <div className="modal-title-group">
              <span className="modal-icon-badge">
                <Download size={15} />
              </span>
              <div className="modal-title-update">
                <h3>Update Available</h3>
                <span className="update-version-badge">
                  v{availableUpdate.currentVersion} → {availableUpdate.latestVersion}
                </span>
              </div>
            </div>
            <button
              type="button"
              className="modal-close-btn"
              aria-label="Close"
              disabled={installingUpdate}
              onClick={() => setUpdateModalOpen(false)}
            >
              <X size={15} />
            </button>
          </div>
          <div className="modal-body">
            <p className="modal-warn-text">
              A new version of Moment is ready to download and install silently.
            </p>
            {availableUpdate.notes && (
              <div className="release-notes-box">
                {renderReleaseNotes(availableUpdate.notes)}
              </div>
            )}
            {updateInstallError && (
              <div className="error-inline">
                <span>{updateInstallError}</span>
              </div>
            )}
          </div>
          <div className="modal-actions">
            <button
              type="button"
              className="btn btn-secondary"
              disabled={installingUpdate}
              onClick={() => setUpdateModalOpen(false)}
            >
              Later
            </button>
            <button
              type="button"
              className="btn btn-accent"
              disabled={installingUpdate || !availableUpdate.downloadUrl}
              onClick={() => handleInstallUpdate(availableUpdate)}
            >
              <Download size={14} />{" "}
              {installingUpdate ? "Updating..." : "Update Now"}
            </button>
          </div>
        </div>
      </div>
    );

  const renderWhatsNewModal = () =>
    whatsNew && (
      <div
        className="modal-backdrop"
        role="dialog"
        aria-modal="true"
        aria-label="What's new"
        onMouseDown={(e) => e.stopPropagation()}
      >
        <div
          className="modal-card update-modal-card"
          onMouseDown={(e) => e.stopPropagation()}
        >
          <div className="modal-header">
            <div className="modal-title-group">
              <span className="modal-icon-badge">
                <Sparkles size={15} />
              </span>
              <div className="modal-title-update">
                <h3>Updated to Moment</h3>
                <span className="update-version-badge">{whatsNew.version}</span>
              </div>
            </div>
          </div>
          <div className="modal-body">
            <p className="modal-warn-text">
              Moment has been updated. Here&apos;s what&apos;s new in {whatsNew.version}:
            </p>
            <div className="release-notes-box">
              {whatsNew.notes ? (
                renderReleaseNotes(whatsNew.notes)
              ) : (
                <p className="release-notes-para">
                  Bug fixes, stability improvements, and performance optimizations.
                </p>
              )}
            </div>
          </div>
          <div className="modal-actions">
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => {
                setWhatsNew(null);
                invoke("dismiss_whats_new").catch(() => {});
              }}
            >
              Continue
            </button>
          </div>
        </div>
      </div>
    );

  useEffect(() => {
    if (!settingsLoaded || !autoCheckUpdates || autoCheckedUpdatesRef.current) return;
    autoCheckedUpdatesRef.current = true;
    const timer = window.setTimeout(async () => {
      try {
        const res = await invoke<{
          status: string;
          current_version: string;
          latest_version: string | null;
          release_url: string | null;
          download_url: string | null;
          notes: string | null;
        }>("check_for_updates");
        if (res.status === "update_available" && res.latest_version) {
          handleUpdateFound({
            latestVersion: res.latest_version,
            currentVersion: res.current_version,
            downloadUrl: res.download_url,
            notes: res.notes ?? null,
          });
        }
      } catch {
        // Silent fail on background update check
      }
    }, 3000);
    return () => window.clearTimeout(timer);
  }, [settingsLoaded, autoCheckUpdates, handleUpdateFound]);

  const handleToggleNotifications = async (enabled: boolean) => {
    setNotificationsEnabled(enabled);
    try {
      const res = await invoke<boolean>("set_notifications_enabled", { enabled });
      setNotificationsEnabled(res);
    } catch (err) {
      setNotificationsEnabled(!enabled);
      pushToast("Notification setting failed", String(err), "error");
    }
  };

  const handleChangeNotificationDuration = async (durationMs: number) => {
    setNotificationDurationMs(durationMs);
    try {
      const res = await invoke<number>("set_notification_duration", { durationMs });
      setNotificationDurationMs(res);
    } catch (err) {
      pushToast("Notification duration failed", String(err), "error");
    }
  };

  const handleChangeNotificationFilters = async (next: NotificationFilters) => {
    setNotificationFilters(next);
    try {
      const saved = await invoke<NotificationFilters>("set_notification_filters", {
        filters: next,
      });
      setNotificationFilters(saved);
    } catch (err) {
      pushToast("Notification filter failed", String(err), "error");
    }
  };

  const handleChangeStartup = async (
    nextStartWithWindows: boolean,
    nextStartMinimized: boolean,
    nextMinimizeToTrayOnExit: boolean
  ) => {
    try {
      const res = await invoke<{
        start_with_windows: boolean;
        start_minimized: boolean;
        minimize_to_tray_on_exit: boolean;
      }>("set_startup_settings", {
        startWithWindows: nextStartWithWindows,
        startMinimized: nextStartMinimized,
        minimizeToTrayOnExit: nextMinimizeToTrayOnExit,
      });
      setStartWithWindows(res.start_with_windows);
      setStartMinimized(res.start_minimized);
      setMinimizeToTrayOnExit(res.minimize_to_tray_on_exit);
    } catch (err) {
      pushToast("Startup setting failed", String(err), "error");
    }
  };

  const handleToggleClipSound = async (enabled: boolean) => {
    setClipSoundEnabled(enabled);
    try {
      const res = await invoke<boolean>("set_clip_sound_enabled", { enabled });
      setClipSoundEnabled(res);
    } catch (err) {
      setClipSoundEnabled(!enabled);
      pushToast("Clip sound toggle failed", String(err), "error");
    }
  };

  const handleChangeClipSound = async (nextSound: string) => {
    setClipSound(nextSound);
    try {
      const res = await invoke<{
        clip_sound: string;
        clip_sound_enabled: boolean;
        custom_sound_path: string | null;
      }>("set_clip_sound", { clipSound: nextSound });
      setClipSound(res.clip_sound);
      setClipSoundEnabled(res.clip_sound_enabled);
      setCustomSoundPath(res.custom_sound_path);
      if (res.clip_sound_enabled && nextSound !== "off") {
        invoke("preview_clip_sound", { clipSound: nextSound }).catch(() => {});
      }
    } catch (err) {
      pushToast("Clip sound failed", String(err), "error");
    }
  };

  const handlePreviewClipSound = () => {
    invoke("preview_clip_sound", { clipSound }).catch(() => {});
  };

  const handlePickCustomSound = async () => {
    try {
      const res = await invoke<{
        clip_sound: string;
        custom_sound_path: string | null;
      } | null>("pick_custom_sound_file");
      if (res) {
        setClipSound(res.clip_sound);
        setCustomSoundPath(res.custom_sound_path);
      }
    } catch (err) {
      pushToast("Custom sound failed", String(err), "error");
    }
  };

  const handleResetSettings = async () => {
    try {
      const res = await invoke<{
        clip_shortcut: string;
        record_shortcut: string;
        screenshot_shortcut: string;
        color_picker_shortcut: string;
        bookmark_shortcut?: string;
        color_copy_format: string;
        notifications_enabled: boolean;
        notification_duration_ms: number;
        notification_filters: NotificationFilters;
        start_with_windows: boolean;
        start_minimized: boolean;
        minimize_to_tray_on_exit: boolean;
        clip_sound: string;
        clip_sound_enabled: boolean;
        custom_sound_path: string | null;
        screenshot_copy_to_clipboard: boolean;
        screenshot_save_to_storage: boolean;
        screenshot_show_preview: boolean;
        screenshot_quality: string;
        screenshot_highlight_style: string;
        clip_name_format: string;
        recording_name_format: string;
        screenshot_name_format: string;
        telemetry_enabled: boolean;
        auto_check_updates: boolean;
        storage_sense_clips_enabled: boolean;
        storage_sense_clips_max_gb: number;
        storage_sense_screenshots_enabled: boolean;
        storage_sense_screenshots_max_mb: number;
        organize_clips_by_game?: boolean;
        capture: {
          encoder: string | null;
          fps: number;
          resolution: number | null;
          buffer_seconds: number;
          audio_tracks: AudioTrackInput[];
          video_quality?: string;
          custom_bitrate_mbps?: number;
          audio_bitrate_kbps?: number;
          capture_framing?: string;
        };
      }>("reset_factory_settings");

      setClipShortcut(res.clip_shortcut);
      setRecordShortcut(res.record_shortcut);
      setScreenshotShortcut(res.screenshot_shortcut);
      setColorPickerShortcut(res.color_picker_shortcut);
      setBookmarkShortcut(res.bookmark_shortcut || "F8");
      setColorCopyFormat(res.color_copy_format);
      setNotificationsEnabled(res.notifications_enabled);
      setNotificationDurationMs(res.notification_duration_ms);
      if (res.notification_filters) setNotificationFilters(res.notification_filters);
      setStartWithWindows(res.start_with_windows);
      setStartMinimized(res.start_minimized);
      setMinimizeToTrayOnExit(res.minimize_to_tray_on_exit);
      setClipSound(res.clip_sound);
      setClipSoundEnabled(res.clip_sound_enabled);
      setCustomSoundPath(res.custom_sound_path);
      setScreenshotCopyToClipboard(res.screenshot_copy_to_clipboard);
      setScreenshotSaveToStorage(res.screenshot_save_to_storage);
      setScreenshotShowPreview(Boolean(res.screenshot_show_preview));
      setScreenshotQuality(res.screenshot_quality || "png");
      setScreenshotHighlightStyle(res.screenshot_highlight_style || "accent_rounded");
      setClipNameFormat(res.clip_name_format);
      setRecordingNameFormat(res.recording_name_format || "Recording_{date}_{time}");
      setScreenshotNameFormat(res.screenshot_name_format);
      setTelemetryEnabled(res.telemetry_enabled ?? true);
      setAutoCheckUpdates(res.auto_check_updates ?? true);
      setStorageSenseClipsEnabled(Boolean(res.storage_sense_clips_enabled));
      setStorageSenseClipsMaxGb(res.storage_sense_clips_max_gb ?? 10);
      setStorageSenseScreenshotsEnabled(Boolean(res.storage_sense_screenshots_enabled));
      setStorageSenseScreenshotsMaxMb(res.storage_sense_screenshots_max_mb ?? 1000);
      setOrganizeClipsByGame(res.organize_clips_by_game ?? true);
      refreshStorageSense();
      const resetEncoder = res.capture.encoder ?? "h264_mf";
      const resetRes = res.capture.resolution ? String(res.capture.resolution) : "";
      const resetQuality = res.capture.video_quality || "high";
      const resetBitrate = res.capture.custom_bitrate_mbps ?? 45;
      const resetAudioBitrate = res.capture.audio_bitrate_kbps ?? 192;
      const resetFraming = res.capture.capture_framing || "original";
      setSelectedEncoder(resetEncoder);
      setFps(res.capture.fps);
      setResolution(resetRes);
      setBufferSeconds(res.capture.buffer_seconds);
      setAudioTracks(res.capture.audio_tracks);
      setOutputDevice("");
      setMicDevice("");
      setGpuIndex("");
      setMonitorIndex("");
      setVideoQuality(resetQuality);
      setCustomBitrateMbps(resetBitrate);
      setAudioBitrateKbps(resetAudioBitrate);
      setCaptureFraming(resetFraming);
      setAppliedCapture({
        encoder: resetEncoder,
        fps: res.capture.fps,
        resolution: resetRes,
        bufferSeconds: res.capture.buffer_seconds,
        audioTracks: res.capture.audio_tracks,
        outputDevice: "",
        micDevice: "",
        gpuIndex: "",
        monitorIndex: "",
        videoQuality: resetQuality,
        customBitrateMbps: resetBitrate,
        audioBitrateKbps: resetAudioBitrate,
        captureFraming: resetFraming,
      });
      setSidebarCollapsed(false);
      localStorage.removeItem("moment_sidebar_collapsed");
      setTheme("default");
      localStorage.removeItem("moment_theme");
      setReducedMotion(false);
      localStorage.removeItem("moment_reduced_motion");
      applyZoom(DEFAULT_UI_ZOOM);
      pushToast("Settings reset", "All settings restored to factory defaults.", "success", undefined, "reset");
    } catch (err) {
      pushToast("Reset failed", String(err), "error");
    }
  };

  const handleUpdateKeybinds = async (
    nextClip: string,
    nextRecord: string,
    nextScreenshot: string,
    nextColorPicker: string,
    nextBookmark: string
  ): Promise<void> => {
    const res = await invoke<{
      clip_shortcut: string;
      record_shortcut: string;
      screenshot_shortcut: string;
      color_picker_shortcut: string;
      bookmark_shortcut: string;
    }>("set_keybinds", {
      clipShortcut: nextClip,
      recordShortcut: nextRecord,
      screenshotShortcut: nextScreenshot,
      colorPickerShortcut: nextColorPicker,
      bookmarkShortcut: nextBookmark,
    });
    setClipShortcut(res.clip_shortcut);
    setRecordShortcut(res.record_shortcut);
    setScreenshotShortcut(res.screenshot_shortcut);
    setColorPickerShortcut(res.color_picker_shortcut);
    setBookmarkShortcut(res.bookmark_shortcut);
    pushToast(
      "Keybinds updated",
      `Clip: ${res.clip_shortcut} • Record: ${res.record_shortcut} • Bookmark: ${res.bookmark_shortcut} • Screenshot: ${res.screenshot_shortcut}`,
      "success"
    );
  };

  const handleChangeColorCopyFormat = async (nextFormat: string) => {
    setColorCopyFormat(nextFormat);
    try {
      const saved = await invoke<string>("set_color_copy_format", { format: nextFormat });
      setColorCopyFormat(saved);
    } catch (err) {
      pushToast("Color format failed", String(err), "error");
    }
  };

  const appWindow = getCurrentWindow();

  const toggleSidebar = useCallback(() => {
    setSidebarCollapsed((prev) => {
      const next = !prev;
      localStorage.setItem("moment_sidebar_collapsed", next ? "1" : "0");
      return next;
    });
  }, []);

  const formatElapsed = (secs: number) => {
    const total = Math.max(0, Math.floor(secs));
    const m = Math.floor(total / 60);
    const s = total % 60;
    return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  };

  const renderTitleBar = () => (
    <header className="titlebar" data-tauri-drag-region>
      <div className="titlebar-left" data-tauri-drag-region>
        {enteredApp && (
          <button
            type="button"
            className="titlebar-sidebar-btn"
            onClick={toggleSidebar}
            aria-label={sidebarCollapsed ? "Expand sidebar" : "Collapse sidebar"}
            data-tooltip={sidebarCollapsed ? "Expand sidebar" : "Collapse sidebar"}
            data-tooltip-pos="bottom"
            data-tooltip-variant="compact"
          >
            <PanelLeft size={14} />
          </button>
        )}
        <img
          src="/app-icon.png"
          alt="Moment"
          className="titlebar-app-icon"
          draggable={false}
          data-tauri-drag-region
        />
        <span className="titlebar-title" data-tauri-drag-region>
          Moment
        </span>
        {enteredApp && (
          <span
            className={`titlebar-status-pill is-${status.mode}`}
            data-tauri-drag-region
          >
            <span className="titlebar-status-dot" />
            <span data-tauri-drag-region>
              {status.mode === "recording"
                ? `REC ${formatElapsed(status.elapsed_seconds)}`
                : status.mode === "buffering"
                ? `Replay · ${status.buffer_seconds}s`
                : "Idle"}
            </span>
          </span>
        )}
      </div>
      <div className="titlebar-actions">
        <button
          type="button"
          className="titlebar-btn"
          onClick={() => appWindow.minimize()}
          aria-label="Minimize"
        >
          <Minus size={14} />
        </button>
        <button
          type="button"
          className="titlebar-btn"
          onClick={() => appWindow.toggleMaximize()}
          aria-label="Maximize"
        >
          <Square size={11} />
        </button>
        <button
          type="button"
          className="titlebar-btn titlebar-close"
          onClick={() => appWindow.close()}
          aria-label="Close"
        >
          <X size={14} />
        </button>
      </div>
    </header>
  );

  // When the main window is closed/hidden to the system tray, unmount the entire UI tree
  // so WebView2 can reclaim DOM, CSS, SVG, and image memory. Secondary overlay/screenshot/tray
  // windows run in separate windows and remain completely unaffected.
  if (!windowVisible && !confirmExitOpen) {
    return null;
  }

  if (!enteredApp) {
    return (
      <div className="window-frame">
        {renderTitleBar()}
        <div className="window-body">
          <ToastContainer toasts={toasts} onDismiss={dismissToast} />
          <TooltipLayer />
          {renderGlobalMenu()}
          {renderConfirmExitModal()}
          {renderUpdateAvailableModal()}
          {renderWhatsNewModal()}
          <SetupScreen
            report={report}
            checking={checking}
            downloading={downloading}
            downloadProgress={ffmpegProgress}
            installError={installError}
            onRecheck={() => runCheck(false)}
            onDownloadFfmpeg={handleDownloadFfmpeg}
            onUninstallDependencies={handleUninstallDependencies}
            onSetCustomDir={handleSetCustomDir}
            onChangeClipsDir={handleChangeClipsDir}
            onContinue={handleContinue}
            initialFps={fps}
            initialResolution={resolution}
            initialBufferSeconds={bufferSeconds}
            initialStartWithWindows={startWithWindows}
            clipShortcut={clipShortcut}
          />
        </div>
      </div>
    );
  }

  return (
    <div className="window-frame">
      {renderTitleBar()}
      <div className="app-shell window-body">
        <ToastContainer toasts={toasts} onDismiss={dismissToast} />
        <TooltipLayer />
        {renderGlobalMenu()}
        {renderConfirmExitModal()}
        {renderUpdateAvailableModal()}
        {renderWhatsNewModal()}
      <aside
        className={`sidebar ${sidebarCollapsed ? "is-collapsed" : ""}`}
        onDoubleClick={(e) => {
          if ((e.target as HTMLElement).closest("button, a, input")) return;
          toggleSidebar();
        }}
      >
        <nav className="nav-list">
          {!sidebarCollapsed && <div className="sidebar-section-label">Library</div>}
          <button
            className={`nav-item ${activeTab === "clips" ? "active" : ""}`}
            onClick={() => setActiveTab("clips")}
            aria-label="Clips"
            data-tooltip={sidebarCollapsed ? "Clips" : undefined}
            data-tooltip-pos="right"
          >
            <Film size={15} />
            {!sidebarCollapsed && <span>Clips</span>}
            {!sidebarCollapsed && clips.length > 0 && (
              <span className="nav-count">{clips.length}</span>
            )}
          </button>
          <button
            className={`nav-item ${activeTab === "screenshots" ? "active" : ""}`}
            onClick={() => setActiveTab("screenshots")}
            aria-label="Screenshots"
            data-tooltip={sidebarCollapsed ? "Screenshots" : undefined}
            data-tooltip-pos="right"
          >
            <Camera size={15} />
            {!sidebarCollapsed && <span>Screenshots</span>}
            {!sidebarCollapsed && screenshots.length > 0 && (
              <span className="nav-count">{screenshots.length}</span>
            )}
          </button>
        </nav>

        <div className="sidebar-footer">
          <button
            type="button"
            className="nav-item nav-item-star"
            onClick={() => {
              invoke("open_external_url", { url: GITHUB_REPO_URL }).catch((err) =>
                pushToast("Could not open link", String(err), "error")
              );
            }}
            aria-label="Star on GitHub"
            data-tooltip={sidebarCollapsed ? "Star on GitHub" : undefined}
            data-tooltip-pos="right"
          >
            <Star size={15} />
            {!sidebarCollapsed && <span>Star on GitHub</span>}
          </button>
          <button
            className={`nav-item ${settingsOpen && !settingsClosing ? "active" : ""}`}
            onClick={() =>
              settingsOpen && !settingsClosing ? requestCloseSettings() : openSettings()
            }
            aria-label="Settings"
            aria-haspopup="dialog"
            aria-expanded={settingsOpen && !settingsClosing}
            data-tooltip={availableUpdate ? "Settings • Update available" : "Settings"}
            data-tooltip-kbd="Ctrl+,"
            data-tooltip-pos="right"
          >
            <Settings size={15} />
            {!sidebarCollapsed && <span>Settings</span>}
            {((report && !report.all_required_ready) || availableUpdate) && (
              <span className="nav-dot" />
            )}
          </button>
          {!sidebarCollapsed && uiZoom !== DEFAULT_UI_ZOOM && (
            <div className="env-mini">
              <button
                type="button"
                className="zoom-reset-pill"
                onClick={() => applyZoom(DEFAULT_UI_ZOOM)}
                data-tooltip="Reset UI scale"
                data-tooltip-kbd="Ctrl+0"
                data-tooltip-pos="right"
                data-tooltip-variant="compact"
              >
                {Math.round(uiZoom * 100)}%
              </button>
            </div>
          )}
        </div>
      </aside>

      <div className="main-stage has-bottom-fade">
        <main className="main-content" ref={mainContentRef}>
        {windowVisible && activeTab === "clips" && (
          <div className="tab-pane">
            <ClipsView
              report={report}
              status={status}
              clips={clips}
              clipsLoaded={clipsLoaded}
              initialActiveView={restoredSnapshot.clipsActiveView}
              onActiveViewChange={handleClipsActiveViewChange}
              restorePlayingClipPath={restoredSnapshot.playingClipPath}
              restorePlayingClipTime={restoredSnapshot.playingClipTime}
              onPlayingClipChange={handlePlayingClipChange}
              onPlayingClipTimeChange={handlePlayingClipTimeChange}
              onEditorBusyChange={setEditorBusy}
              totalClipsCaptured={captureTotals.total_clips_captured}
              libraryMeta={libraryMeta}
              onToggleFavorite={handleToggleFavorite}
              onCreateFolder={(name) => handleCreateFolder("clips", name)}
              onRenameFolder={handleRenameFolder}
              onDeleteFolder={handleDeleteFolder}
              onAssignToFolder={handleAssignToFolder}
              onSetClipBookmarks={handleSetClipBookmarks}
              onCopyClipToClipboard={handleCopyClipToClipboard}
              onExportClipForDiscord={handleExportClipForDiscord}
              onClipExported={(res, kind) => {
                refreshClips();
                const mb = (res.size_bytes / (1024 * 1024)).toFixed(1);
                const fileName = res.path.split(/[\\/]/).pop() ?? res.path;
                pushToast(
                  kind === "gif"
                    ? `GIF exported (${mb} MB)`
                    : `Ready for Discord (${mb} MB)`,
                  res.copied_to_clipboard
                    ? `${fileName} — copied to clipboard, press Ctrl+V to paste`
                    : fileName,
                  "success",
                  5000,
                  "check"
                );
              }}
              clipShortcut={clipShortcut}
              recordShortcut={recordShortcut}
              bookmarkShortcut={bookmarkShortcut}
              onRefreshClips={refreshClips}
              onRequestClipPreviews={requestClipPreviews}
              onStartRecording={handleStartRecording}
              onStopRecording={handleStopRecording}
              onStartBuffer={handleStartBuffer}
              onSaveReplay={handleSaveReplay}
              onRestartRecorder={handleRestartRecorder}
              onDeleteClips={handleDeleteClips}
              onOpenFolder={handleOpenFolder}
              onClipTrimmed={(newPath, replaced) => {
                if (replaced) {
                  clipPreviewStateRef.current.done.delete(newPath);
                }
                refreshClips();
                invoke<LibraryMeta>("get_library_meta").then(setLibraryMeta).catch(() => {});
                const fileName = newPath.split(/[\\/]/).pop() ?? newPath;
                pushToast(
                  replaced ? "Clip replaced" : "Saved new clip",
                  fileName,
                  "success",
                  undefined,
                  "film"
                );
              }}
              actionError={actionError}
            />
          </div>
        )}

        {windowVisible && activeTab === "screenshots" && (
          <div className="tab-pane">
            <ScreenshotsView
              report={report}
              screenshots={screenshots}
              screenshotsLoaded={screenshotsLoaded}
              initialActiveView={restoredSnapshot.screenshotsActiveView}
              onActiveViewChange={handleScreenshotsActiveViewChange}
              restoreViewingPath={restoredSnapshot.viewingScreenshotPath}
              restoreEditingPath={restoredSnapshot.editingScreenshotPath}
              onViewingChange={handleViewingShotChange}
              onEditingChange={handleEditingShotChange}
              totalScreenshotsCaptured={captureTotals.total_screenshots_captured}
              libraryMeta={libraryMeta}
              onToggleFavorite={handleToggleFavorite}
              onCreateFolder={(name) => handleCreateFolder("screenshots", name)}
              onRenameFolder={handleRenameFolder}
              onDeleteFolder={handleDeleteFolder}
              onAssignToFolder={handleAssignToFolder}
              screenshotsDir={screenshotsDir}
              screenshotShortcut={screenshotShortcut}
              colorPickerShortcut={colorPickerShortcut}
              onRefreshScreenshots={refreshScreenshots}
              onRequestScreenshotPreviews={requestScreenshotPreviews}
              onTakeScreenshot={handleTakeScreenshot}
              onPickColor={handlePickColor}
              onDeleteScreenshots={handleDeleteScreenshots}
              onOpenScreenshotsFolder={handleOpenScreenshotsFolder}
              onCopyScreenshot={(name) => {
                pushToast("Copied to clipboard", name, "success", undefined, "check");
              }}
              onScreenshotEdited={(newPath, replaced) => {
                if (replaced) {
                  shotPreviewStateRef.current.done.delete(newPath);
                }
                refreshScreenshots();
                const fileName = newPath.split(/[\\/]/).pop() ?? newPath;
                pushToast(
                  replaced ? "Screenshot replaced" : "Saved edited screenshot",
                  fileName,
                  "success",
                  undefined,
                  "check"
                );
              }}
              actionError={actionError}
            />
          </div>
        )}

        </main>
        <div className="page-bottom-fade" aria-hidden="true" />
      </div>

      {windowVisible && settingsOpen && (
        <div
          className={`settings-modal-backdrop ${settingsClosing ? "is-closing" : ""}`}
          role="dialog"
          aria-modal="true"
          aria-label="Settings"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) {
              requestCloseSettings();
            }
          }}
        >
          <div
            className={`settings-modal-window ${settingsClosing ? "is-closing" : ""}`}
            onMouseDown={(e) => e.stopPropagation()}
          >
            <SettingsView
              report={report}
              checking={checking}
              downloading={downloading}
              downloadProgress={ffmpegProgress}
              installError={installError}
              onRecheck={() => runCheck(false)}
              onDownloadFfmpeg={handleDownloadFfmpeg}
              onUninstallDependencies={handleUninstallDependencies}
              onSetCustomDir={handleSetCustomDir}
              onChangeClipsDir={handleChangeClipsDir}
              screenshotsDir={screenshotsDir}
              onChangeScreenshotsDir={handleChangeScreenshotsDir}
              screenshotCopyToClipboard={screenshotCopyToClipboard}
              screenshotSaveToStorage={screenshotSaveToStorage}
              screenshotShowPreview={screenshotShowPreview}
              screenshotQuality={screenshotQuality}
              screenshotHighlightStyle={screenshotHighlightStyle}
              onChangeScreenshotSettings={handleChangeScreenshotSettings}
              clipNameFormat={clipNameFormat}
              recordingNameFormat={recordingNameFormat}
              screenshotNameFormat={screenshotNameFormat}
              onChangeNameFormats={handleChangeNameFormats}
              storageSenseClipsEnabled={storageSenseClipsEnabled}
              storageSenseClipsMaxGb={storageSenseClipsMaxGb}
              storageSenseClipsUsedBytes={storageSenseClipsUsedBytes}
              storageSenseScreenshotsEnabled={storageSenseScreenshotsEnabled}
              storageSenseScreenshotsMaxMb={storageSenseScreenshotsMaxMb}
              storageSenseScreenshotsUsedBytes={storageSenseScreenshotsUsedBytes}
              onChangeStorageSense={handleChangeStorageSense}
              organizeClipsByGame={organizeClipsByGame}
              onChangeOrganizeClipsByGame={handleChangeOrganizeClipsByGame}
              pendingMigrations={pendingMigrations}
              migratingClips={migratingClips}
              migratingScreenshots={migratingScreenshots}
              onMigrateClips={handleMigrateClips}
              onMigrateScreenshots={handleMigrateScreenshots}
              onContinue={() => {
                requestCloseSettings(true);
                handleContinue();
              }}
              isRecording={status.mode === "recording"}
              selectedEncoder={selectedEncoder}
              onChangeEncoder={setSelectedEncoder}
              resolution={resolution}
              onChangeResolution={setResolution}
              fps={fps}
              onChangeFps={setFps}
              bufferSeconds={bufferSeconds}
              onChangeBufferSeconds={setBufferSeconds}
              audioTracks={audioTracks}
              onChangeAudioTracks={setAudioTracks}
              outputDevice={outputDevice}
              onChangeOutputDevice={setOutputDevice}
              micDevice={micDevice}
              onChangeMicDevice={setMicDevice}
              gpuIndex={gpuIndex}
              onChangeGpuIndex={setGpuIndex}
              monitorIndex={monitorIndex}
              onChangeMonitorIndex={setMonitorIndex}
              videoQuality={videoQuality}
              onChangeVideoQuality={setVideoQuality}
              customBitrateMbps={customBitrateMbps}
              onChangeCustomBitrateMbps={setCustomBitrateMbps}
              audioBitrateKbps={audioBitrateKbps}
              onChangeAudioBitrateKbps={setAudioBitrateKbps}
              captureFraming={captureFraming}
              onChangeCaptureFraming={setCaptureFraming}
              clipShortcut={clipShortcut}
              recordShortcut={recordShortcut}
              screenshotShortcut={screenshotShortcut}
              colorPickerShortcut={colorPickerShortcut}
              bookmarkShortcut={bookmarkShortcut}
              colorCopyFormat={colorCopyFormat}
              onChangeColorCopyFormat={handleChangeColorCopyFormat}
              onChangeKeybinds={handleUpdateKeybinds}
              notificationsEnabled={notificationsEnabled}
              onToggleNotifications={handleToggleNotifications}
              telemetryEnabled={telemetryEnabled}
              onToggleTelemetry={handleToggleTelemetry}
              autoCheckUpdates={autoCheckUpdates}
              onToggleAutoCheckUpdates={handleToggleAutoCheckUpdates}
              availableUpdate={availableUpdate}
              installingUpdate={installingUpdate}
              onUpdateFound={handleUpdateFound}
              onInstallUpdate={handleInstallUpdate}
              notificationDurationMs={notificationDurationMs}
              onChangeNotificationDuration={handleChangeNotificationDuration}
              notificationFilters={notificationFilters}
              onChangeNotificationFilters={handleChangeNotificationFilters}
              startWithWindows={startWithWindows}
              startMinimized={startMinimized}
              minimizeToTrayOnExit={minimizeToTrayOnExit}
              onChangeStartup={handleChangeStartup}
              clipSound={clipSound}
              clipSoundEnabled={clipSoundEnabled}
              customSoundPath={customSoundPath}
              onToggleClipSound={handleToggleClipSound}
              onChangeClipSound={handleChangeClipSound}
              onPreviewClipSound={handlePreviewClipSound}
              onPickCustomSound={handlePickCustomSound}
              theme={theme}
              onChangeTheme={(next) => {
                if (next === "wallpaper") {
                  refreshWallpaperTheme();
                }
                setTheme(next);
              }}
              wallpaperSwatch={
                wallpaperPalette
                  ? { bg: wallpaperPalette.surface, accent: wallpaperPalette.accent }
                  : null
              }
              onRescanWallpaper={refreshWallpaperTheme}
              reducedMotion={reducedMotion}
              onToggleReducedMotion={setReducedMotion}
              sidebarCollapsed={sidebarCollapsed}
              onToggleSidebarCollapsed={(next) => {
                setSidebarCollapsed(next);
                localStorage.setItem("moment_sidebar_collapsed", next ? "1" : "0");
              }}
              uiZoom={uiZoom}
              onChangeUiZoom={applyZoom}
              onShowSetup={() => {
                requestCloseSettings(true);
                setEnteredApp(false);
              }}
              onRestartRecorder={handleRestartRecorder}
              onResetSettings={handleResetSettings}
              hasUnsavedCaptureChanges={hasUnsavedCaptureChanges}
              savingCaptureChanges={savingCapture}
              onSaveCaptureChanges={handleSaveCaptureSettings}
              onCancelCaptureChanges={handleCancelCaptureSettings}
              onClose={() => requestCloseSettings()}
              unsavedShakeKey={unsavedShakeKey}
              initialCategory={restoredSnapshot.settingsCategory}
              onCategoryChange={handleSettingsCategoryChange}
            />
          </div>
        </div>
      )}
      </div>
    </div>
  );
}

export default App;
