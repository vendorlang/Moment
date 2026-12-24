import { memo, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  AudioLines,
  Bell,
  Bug,
  Camera,
  Check,
  ChevronDown,
  Cpu,
  Download,
  ExternalLink,
  FolderInput,
  FolderOpen,
  HardDrive,
  Info,
  Keyboard,
  Lightbulb,
  Palette,
  Power,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Sliders,
  Sparkles,
  Star,
  Tag,
  Trash2,
  Volume2,
  Wrench,
  X,
} from "lucide-react";
import type {
  AudioAppInfo,
  AudioTrackInput,
  AvailableUpdateInfo,
  EnvironmentReport,
  HardwareDevicesInfo,
  NotificationFilters,
  PendingMigrations,
} from "../types";
import { CustomSelect, type SelectOption } from "./CustomSelect";
import { useAnimatedMenu } from "../hooks/useAnimatedMenu";
import { useClampedMenuRef, useDismissContextMenu } from "../hooks/useViewportMenu";
import { SetupScreen, type FfmpegDownloadProgress } from "./SetupScreen";

export type SettingsCategory =
  | "capture"
  | "devices"
  | "storage"
  | "screenshots"
  | "keybinds"
  | "appearance"
  | "notifications"
  | "startup"
  | "advanced"
  | "privacy"
  | "about";

interface SettingsViewProps {
  report: EnvironmentReport | null;
  checking: boolean;
  downloading: boolean;
  downloadProgress?: FfmpegDownloadProgress | null;
  installError: string | null;
  onRecheck: () => void;
  onDownloadFfmpeg: () => void;
  onUninstallDependencies: () => Promise<void>;
  onSetCustomDir: (dir: string) => Promise<void>;
  onChangeClipsDir: () => Promise<void>;
  screenshotsDir: string;
  onChangeScreenshotsDir: () => Promise<void>;
  screenshotCopyToClipboard: boolean;
  screenshotSaveToStorage: boolean;
  screenshotShowPreview: boolean;
  screenshotQuality: string;
  screenshotHighlightStyle: string;
  onChangeScreenshotSettings: (
    copyToClipboard: boolean,
    saveToStorage: boolean,
    showPreview: boolean,
    quality: string,
    highlightStyle: string
  ) => void;
  clipNameFormat: string;
  recordingNameFormat: string;
  screenshotNameFormat: string;
  onChangeNameFormats: (
    clipFormat: string,
    recordingFormat: string,
    screenshotFormat: string
  ) => void;
  storageSenseClipsEnabled: boolean;
  storageSenseClipsMaxGb: number;
  storageSenseClipsUsedBytes: number;
  storageSenseScreenshotsEnabled: boolean;
  storageSenseScreenshotsMaxMb: number;
  storageSenseScreenshotsUsedBytes: number;
  onChangeStorageSense: (
    clipsEnabled: boolean,
    clipsMaxGb: number,
    screenshotsEnabled: boolean,
    screenshotsMaxMb: number
  ) => void;
  organizeClipsByGame: boolean;
  onChangeOrganizeClipsByGame: (enabled: boolean) => void;
  pendingMigrations: PendingMigrations;
  migratingClips: boolean;
  migratingScreenshots: boolean;
  onMigrateClips: () => Promise<void>;
  onMigrateScreenshots: () => Promise<void>;
  onContinue: () => void;
  isRecording: boolean;
  selectedEncoder: string;
  onChangeEncoder: (val: string) => void;
  resolution: string;
  onChangeResolution: (val: string) => void;
  fps: number;
  onChangeFps: (val: number) => void;
  bufferSeconds: number;
  onChangeBufferSeconds: (val: number) => void;
  audioTracks: AudioTrackInput[];
  onChangeAudioTracks: (tracks: AudioTrackInput[]) => void;
  outputDevice: string;
  onChangeOutputDevice: (val: string) => void;
  micDevice: string;
  onChangeMicDevice: (val: string) => void;
  gpuIndex: string;
  onChangeGpuIndex: (val: string) => void;
  monitorIndex: string;
  onChangeMonitorIndex: (val: string) => void;
  videoQuality: string;
  onChangeVideoQuality: (val: string) => void;
  customBitrateMbps: number;
  onChangeCustomBitrateMbps: (val: number) => void;
  audioBitrateKbps: number;
  onChangeAudioBitrateKbps: (val: number) => void;
  captureFraming: string;
  onChangeCaptureFraming: (val: string) => void;
  clipShortcut: string;
  recordShortcut: string;
  screenshotShortcut: string;
  colorPickerShortcut: string;
  bookmarkShortcut: string;
  colorCopyFormat: string;
  onChangeColorCopyFormat: (format: string) => void;
  onChangeKeybinds: (
    clip: string,
    record: string,
    screenshot: string,
    colorPicker: string,
    bookmark: string
  ) => Promise<void>;
  notificationsEnabled: boolean;
  onToggleNotifications: (enabled: boolean) => void;
  telemetryEnabled: boolean;
  onToggleTelemetry: (enabled: boolean) => void;
  autoCheckUpdates: boolean;
  onToggleAutoCheckUpdates: (enabled: boolean) => void;
  availableUpdate: AvailableUpdateInfo | null;
  installingUpdate: boolean;
  onUpdateFound: (info: AvailableUpdateInfo) => void;
  onInstallUpdate: (info: AvailableUpdateInfo) => Promise<void>;
  notificationDurationMs: number;
  onChangeNotificationDuration: (durationMs: number) => void;
  notificationFilters: NotificationFilters;
  onChangeNotificationFilters: (filters: NotificationFilters) => void;
  startWithWindows: boolean;
  startMinimized: boolean;
  minimizeToTrayOnExit: boolean;
  onChangeStartup: (
    startWithWindows: boolean,
    startMinimized: boolean,
    minimizeToTrayOnExit: boolean
  ) => void;
  clipSound: string;
  clipSoundEnabled: boolean;
  customSoundPath: string | null;
  onToggleClipSound: (enabled: boolean) => void;
  onChangeClipSound: (sound: string) => void;
  onPreviewClipSound: () => void;
  onPickCustomSound: () => void;
  theme: string;
  onChangeTheme: (theme: string) => void;
  wallpaperSwatch: { bg: string; accent: string } | null;
  onRescanWallpaper: () => Promise<void>;
  reducedMotion: boolean;
  onToggleReducedMotion: (enabled: boolean) => void;
  sidebarCollapsed: boolean;
  onToggleSidebarCollapsed: (collapsed: boolean) => void;
  uiZoom: number;
  onChangeUiZoom: (zoom: number) => void;
  onShowSetup: () => void;
  onRestartRecorder: () => Promise<void>;
  onResetSettings: () => Promise<void>;
  hasUnsavedCaptureChanges: boolean;
  savingCaptureChanges: boolean;
  onSaveCaptureChanges: () => Promise<void>;
  onCancelCaptureChanges: () => void;
  onClose?: () => void;
  unsavedShakeKey?: number;
  initialCategory?: SettingsCategory;
  onCategoryChange?: (category: SettingsCategory) => void;
}

const THEME_OPTIONS = [
  { id: "default", name: "Default", bg: "#111111", accent: "#fafafa" },
  { id: "oled", name: "OLED Black", bg: "#000000", accent: "#ffffff" },
  { id: "moss", name: "Moss Green", bg: "#0f1812", accent: "#74d987" },
  { id: "emerald", name: "Emerald", bg: "#0a1b16", accent: "#34d399" },
  { id: "galaxy", name: "Galaxy", bg: "#110f24", accent: "#a78bfa" },
  { id: "dracula", name: "Dracula", bg: "#222431", accent: "#bd93f9" },
  { id: "tokyo", name: "Tokyo Night", bg: "#1a1b26", accent: "#7aa2f7" },
  { id: "nord", name: "Nord", bg: "#2e3440", accent: "#88c0d0" },
  { id: "ocean", name: "Ocean", bg: "#0d1622", accent: "#38bdf8" },
  { id: "mocha", name: "Catppuccin", bg: "#1e1e2e", accent: "#f5c2e7" },
  { id: "sakura-dark", name: "Sakura Dark", bg: "#1d1219", accent: "#f9a8d4" },
  { id: "cyberpunk", name: "Cyberpunk", bg: "#120b20", accent: "#f43f8e" },
  { id: "crimson", name: "Crimson", bg: "#170e11", accent: "#fb7185" },
  { id: "sunset", name: "Sunset", bg: "#1e1017", accent: "#fb923c" },
  { id: "gruvbox", name: "Gruvbox", bg: "#282828", accent: "#fe8019" },
  { id: "amber", name: "Amber", bg: "#17120a", accent: "#fbbf24" },
  { id: "espresso", name: "Espresso", bg: "#1a130f", accent: "#d6a374" },
  { id: "light", name: "Snow Light", bg: "#f1f1f4", accent: "#18181b" },
  { id: "glacier", name: "Glacier", bg: "#e6edf6", accent: "#2563eb" },
  { id: "sky", name: "Sky", bg: "#e0f2fe", accent: "#0284c7" },
  { id: "mint", name: "Mint", bg: "#dcfce9", accent: "#059669" },
  { id: "matcha", name: "Matcha", bg: "#e8f1df", accent: "#4d7c0f" },
  { id: "cream", name: "Buttercream", bg: "#f6eedc", accent: "#b45309" },
  { id: "peach", name: "Peach", bg: "#ffe8db", accent: "#ea580c" },
  { id: "pink", name: "Blush Pink", bg: "#ffe4ec", accent: "#ec4899" },
  { id: "rosequartz", name: "Rose Quartz", bg: "#f2e4e8", accent: "#be123c" },
  { id: "lavender", name: "Lavender", bg: "#ede5ff", accent: "#7c3aed" },
];

function formatKeyCombo(e: KeyboardEvent): string | null {
  if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) {
    return null;
  }
  const parts: string[] = [];
  if (e.ctrlKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");

  let key = e.key;
  if (key === " ") key = "Space";
  else if (key.length === 1) key = key.toUpperCase();
  parts.push(key);
  return parts.join("+");
}

function formatBufferDuration(secs: number): string {
  if (secs < 60) return `${secs}s`;
  const m = Math.floor(secs / 60);
  const s = secs % 60;
  return s === 0 ? `${m}m` : `${m}m ${s}s`;
}

export const SettingsView = memo(function SettingsView({
  report,
  checking,
  downloading,
  downloadProgress = null,
  installError,
  onRecheck,
  onDownloadFfmpeg,
  onUninstallDependencies,
  onSetCustomDir,
  onChangeClipsDir,
  screenshotsDir,
  onChangeScreenshotsDir,
  screenshotCopyToClipboard,
  screenshotSaveToStorage,
  screenshotShowPreview,
  screenshotQuality,
  screenshotHighlightStyle,
  onChangeScreenshotSettings,
  clipNameFormat,
  recordingNameFormat,
  screenshotNameFormat,
  onChangeNameFormats,
  storageSenseClipsEnabled,
  storageSenseClipsMaxGb,
  storageSenseClipsUsedBytes,
  storageSenseScreenshotsEnabled,
  storageSenseScreenshotsMaxMb,
  storageSenseScreenshotsUsedBytes,
  onChangeStorageSense,
  organizeClipsByGame,
  onChangeOrganizeClipsByGame,
  pendingMigrations,
  migratingClips,
  migratingScreenshots,
  onMigrateClips,
  onMigrateScreenshots,
  onContinue,
  isRecording,
  selectedEncoder,
  onChangeEncoder,
  resolution,
  onChangeResolution,
  fps,
  onChangeFps,
  bufferSeconds,
  onChangeBufferSeconds,
  audioTracks,
  onChangeAudioTracks,
  outputDevice,
  onChangeOutputDevice,
  micDevice,
  onChangeMicDevice,
  gpuIndex,
  onChangeGpuIndex,
  monitorIndex,
  onChangeMonitorIndex,
  videoQuality,
  onChangeVideoQuality,
  customBitrateMbps,
  onChangeCustomBitrateMbps,
  audioBitrateKbps,
  onChangeAudioBitrateKbps,
  captureFraming,
  onChangeCaptureFraming,
  clipShortcut,
  recordShortcut,
  screenshotShortcut,
  colorPickerShortcut,
  bookmarkShortcut,
  colorCopyFormat,
  onChangeColorCopyFormat,
  onChangeKeybinds,
  notificationsEnabled,
  onToggleNotifications,
  telemetryEnabled,
  onToggleTelemetry,
  autoCheckUpdates,
  onToggleAutoCheckUpdates,
  availableUpdate,
  installingUpdate,
  onUpdateFound,
  onInstallUpdate,
  notificationDurationMs,
  onChangeNotificationDuration,
  notificationFilters,
  onChangeNotificationFilters,
  startWithWindows,
  startMinimized,
  minimizeToTrayOnExit,
  onChangeStartup,
  clipSound,
  clipSoundEnabled,
  customSoundPath,
  onToggleClipSound,
  onChangeClipSound,
  onPreviewClipSound,
  onPickCustomSound,
  theme,
  onChangeTheme,
  wallpaperSwatch,
  onRescanWallpaper,
  reducedMotion,
  onToggleReducedMotion,
  sidebarCollapsed,
  onToggleSidebarCollapsed,
  uiZoom,
  onChangeUiZoom,
  onShowSetup,
  onRestartRecorder,
  onResetSettings,
  hasUnsavedCaptureChanges,
  savingCaptureChanges,
  onSaveCaptureChanges,
  onCancelCaptureChanges,
  onClose,
  unsavedShakeKey = 0,
  initialCategory = "capture",
  onCategoryChange,
}: SettingsViewProps) {
  const [audioApps, setAudioApps] = useState<AudioAppInfo[]>([]);
  const [hwDevices, setHwDevices] = useState<HardwareDevicesInfo>({
    outputs: [],
    inputs: [],
    gpus: [],
    monitors: [],
  });
  const [audioMenuOpen, setAudioMenuOpen] = useState(false);
  const audioMenuRef = useRef<HTMLDivElement>(null);
  const [durationMenuOpen, setDurationMenuOpen] = useState(false);
  const durationMenuRef = useRef<HTMLDivElement>(null);
  const [listeningFor, setListeningFor] = useState<
    "clip" | "record" | "screenshot" | "color_picker" | "bookmark" | null
  >(null);
  const [keybindError, setKeybindError] = useState<string | null>(null);
  const [confirmReset, setConfirmReset] = useState(false);
  const [resetting, setResetting] = useState(false);
  const [confirmUninstall, setConfirmUninstall] = useState(false);
  const [uninstalling, setUninstalling] = useState(false);
  const [uninstallError, setUninstallError] = useState<string | null>(null);
  const [rescanningWallpaper, setRescanningWallpaper] = useState(false);
  const [restartingRecorder, setRestartingRecorder] = useState(false);
  const [appInfo, setAppInfo] = useState<{
    name: string;
    version: string;
    build_profile: string;
    target_os: string;
    target_arch: string;
    github_repo: string;
  } | null>(null);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [updateResult, setUpdateResult] = useState<{
    status: "up_to_date" | "update_available" | "unconfigured" | "error";
    message: string;
    downloadUrl?: string | null;
    latestVersion?: string;
    currentVersion?: string;
    notes?: string | null;
  } | null>(() =>
    availableUpdate
      ? {
          status: "update_available",
          message: `Update available: ${availableUpdate.latestVersion} (current: v${availableUpdate.currentVersion})`,
          downloadUrl: availableUpdate.downloadUrl,
          latestVersion: availableUpdate.latestVersion,
          currentVersion: availableUpdate.currentVersion,
          notes: availableUpdate.notes,
        }
      : null
  );

  useEffect(() => {
    if (availableUpdate && !updateResult) {
      setUpdateResult({
        status: "update_available",
        message: `Update available: ${availableUpdate.latestVersion} (current: v${availableUpdate.currentVersion})`,
        downloadUrl: availableUpdate.downloadUrl,
        latestVersion: availableUpdate.latestVersion,
        currentVersion: availableUpdate.currentVersion,
        notes: availableUpdate.notes,
      });
    }
  }, [availableUpdate, updateResult]);
  const [advancedOpen, setAdvancedOpen] = useState(true);
  const [notifTypesOpen, setNotifTypesOpen] = useState(false);
  const [shakingUnsaved, setShakingUnsaved] = useState(false);
  const [activeCategory, setActiveCategory] = useState<SettingsCategory>(
    () => initialCategory || "capture"
  );

  useEffect(() => {
    onCategoryChange?.(activeCategory);
  }, [activeCategory, onCategoryChange]);
  const settingsContentRef = useRef<HTMLDivElement>(null);
  const advancedCardRef = useRef<HTMLElement>(null);
  const clipFmtInputRef = useRef<HTMLInputElement>(null);
  const recFmtInputRef = useRef<HTMLInputElement>(null);
  const shotFmtInputRef = useRef<HTMLInputElement>(null);
  const {
    menu: tokenMenuState,
    open: openTokenMenu,
    close: closeTokenMenu,
  } = useAnimatedMenu<{
    target: "clip" | "recording" | "screenshot";
    x: number;
    y: number;
    selStart: number;
    selEnd: number;
  }>();
  const tokenMenu = tokenMenuState?.value ?? null;
  const tokenMenuRef = useClampedMenuRef(tokenMenu, tokenMenuState?.key);

  const NAME_TOKENS = [
    { token: "{game}", desc: "Detected game" },
    { token: "{date}", desc: "YYYY-MM-DD" },
    { token: "{time}", desc: "HH-MM-SS" },
    { token: "{timestamp}", desc: "Unix epoch" },
    { token: "{random_word}", desc: "Random word" },
    { token: "{random_id}", desc: "Short ID" },
    { token: "{year}", desc: "Year" },
    { token: "{month}", desc: "Month" },
    { token: "{day}", desc: "Day" },
    { token: "{hour}", desc: "Hour" },
    { token: "{minute}", desc: "Minute" },
    { token: "{second}", desc: "Second" },
  ];

  useDismissContextMenu(Boolean(tokenMenuState && !tokenMenuState.closing), closeTokenMenu);

  const insertToken = (token: string) => {
    if (!tokenMenu) return;
    const current =
      tokenMenu.target === "clip"
        ? clipNameFormat
        : tokenMenu.target === "recording"
        ? recordingNameFormat
        : screenshotNameFormat;
    const start = Math.min(tokenMenu.selStart, current.length);
    const end = Math.min(tokenMenu.selEnd, current.length);
    const updated = current.slice(0, start) + token + current.slice(end);
    if (tokenMenu.target === "clip") {
      onChangeNameFormats(updated, recordingNameFormat, screenshotNameFormat);
      setTimeout(() => {
        clipFmtInputRef.current?.focus();
        clipFmtInputRef.current?.setSelectionRange(start + token.length, start + token.length);
      }, 0);
    } else if (tokenMenu.target === "recording") {
      onChangeNameFormats(clipNameFormat, updated, screenshotNameFormat);
      setTimeout(() => {
        recFmtInputRef.current?.focus();
        recFmtInputRef.current?.setSelectionRange(start + token.length, start + token.length);
      }, 0);
    } else {
      onChangeNameFormats(clipNameFormat, recordingNameFormat, updated);
      setTimeout(() => {
        shotFmtInputRef.current?.focus();
        shotFmtInputRef.current?.setSelectionRange(start + token.length, start + token.length);
      }, 0);
    }
    closeTokenMenu();
  };

  useEffect(() => {
    if (!listeningFor) return;
    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        setListeningFor(null);
        return;
      }
      const combo = formatKeyCombo(e);
      if (!combo) return;

      const target = listeningFor;
      setListeningFor(null);
      setKeybindError(null);

      const nextClip = target === "clip" ? combo : clipShortcut;
      const nextRecord = target === "record" ? combo : recordShortcut;
      const nextScreenshot = target === "screenshot" ? combo : screenshotShortcut;
      const nextColorPicker = target === "color_picker" ? combo : colorPickerShortcut;
      const nextBookmark = target === "bookmark" ? combo : bookmarkShortcut;
      onChangeKeybinds(
        nextClip,
        nextRecord,
        nextScreenshot,
        nextColorPicker,
        nextBookmark
      ).catch((err) => {
        setKeybindError(String(err));
      });
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [
    listeningFor,
    clipShortcut,
    recordShortcut,
    screenshotShortcut,
    colorPickerShortcut,
    bookmarkShortcut,
    onChangeKeybinds,
  ]);

  const refreshAudioApps = () => {
    invoke<AudioAppInfo[]>("list_audio_apps")
      .then(setAudioApps)
      .catch(() => {});
  };

  const refreshHardwareDevices = () => {
    invoke<HardwareDevicesInfo>("list_hardware_devices")
      .then(setHwDevices)
      .catch(() => {});
  };

  useEffect(() => {
    refreshAudioApps();
    refreshHardwareDevices();
    invoke<{
      name: string;
      version: string;
      build_profile: string;
      target_os: string;
      target_arch: string;
      github_repo: string;
    }>("get_app_info")
      .then(setAppInfo)
      .catch(() => {});
  }, []);

  const handleCheckForUpdates = async () => {
    setCheckingUpdates(true);
    setUpdateResult(null);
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
        const info: AvailableUpdateInfo = {
          latestVersion: res.latest_version,
          currentVersion: res.current_version,
          downloadUrl: res.download_url,
          notes: res.notes ?? null,
        };
        setUpdateResult({
          status: "update_available",
          message: `Update available: ${res.latest_version} (current: v${res.current_version})`,
          downloadUrl: res.download_url,
          latestVersion: res.latest_version,
          currentVersion: res.current_version,
          notes: res.notes ?? null,
        });
        onUpdateFound(info);
      } else if (res.status === "up_to_date") {
        setUpdateResult({
          status: "up_to_date",
          message: `You're up to date (v${res.current_version})`,
        });
      } else {
        setUpdateResult({
          status: "unconfigured",
          message: "GitHub repository not configured yet (set GITHUB_REPO in lib.rs).",
        });
      }
    } catch (err) {
      setUpdateResult({
        status: "error",
        message: String(err),
      });
    } finally {
      setCheckingUpdates(false);
    }
  };

  const handleInstallUpdate = async () => {
    if (!updateResult?.downloadUrl) return;
    await onInstallUpdate({
      latestVersion: updateResult.latestVersion ?? availableUpdate?.latestVersion ?? "",
      currentVersion: updateResult.currentVersion ?? availableUpdate?.currentVersion ?? "",
      downloadUrl: updateResult.downloadUrl,
      notes: updateResult.notes ?? availableUpdate?.notes ?? null,
    });
  };

  const handleSimulateUpdate = () => {
    const current = appInfo?.version ?? "1.0.2";
    const parts = current.split(".").map((n) => parseInt(n, 10) || 0);
    const nextVer = `v${parts[0] ?? 1}.${parts[1] ?? 0}.${(parts[2] ?? 0) + 1}`;
    const simNotes = [
      `### What's New in ${nextVer} (Simulated)`,
      "- **Simulated Update Flow** — Tests the Update Available popup, silent background download progress toast, and post-update What's New popup.",
      "- **Zero Side Effects** — No installer is downloaded or executed, and Moment stays open.",
      "- Supports inline `code`, **bold text**, headings, and bullet lists from GitHub Releases.",
    ].join("\n");
    const info: AvailableUpdateInfo = {
      latestVersion: nextVer,
      currentVersion: current,
      downloadUrl: "__simulate_update__",
      notes: simNotes,
    };
    setUpdateResult({
      status: "update_available",
      message: `Simulated update available: ${nextVer} (current: v${current})`,
      downloadUrl: "__simulate_update__",
      latestVersion: nextVer,
      currentVersion: current,
      notes: simNotes,
    });
    onUpdateFound(info);
  };

  useEffect(() => {
    if (!audioMenuOpen) return;
    const onMouseDown = (e: MouseEvent) => {
      if (audioMenuRef.current && !audioMenuRef.current.contains(e.target as Node)) {
        setAudioMenuOpen(false);
      }
    };
    window.addEventListener("mousedown", onMouseDown);
    return () => window.removeEventListener("mousedown", onMouseDown);
  }, [audioMenuOpen]);

  useEffect(() => {
    if (!durationMenuOpen) return;
    const onMouseDown = (e: MouseEvent) => {
      if (durationMenuRef.current && !durationMenuRef.current.contains(e.target as Node)) {
        setDurationMenuOpen(false);
      }
    };
    window.addEventListener("mousedown", onMouseDown);
    return () => window.removeEventListener("mousedown", onMouseDown);
  }, [durationMenuOpen]);

  useEffect(() => {
    if (!audioMenuOpen && !durationMenuOpen && !(tokenMenuState && !tokenMenuState.closing)) {
      return;
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      if (tokenMenuState && !tokenMenuState.closing) {
        closeTokenMenu();
      } else if (audioMenuOpen) {
        setAudioMenuOpen(false);
      } else if (durationMenuOpen) {
        setDurationMenuOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [audioMenuOpen, durationMenuOpen, tokenMenuState, closeTokenMenu]);

  useEffect(() => {
    if (unsavedShakeKey <= 0 || !hasUnsavedCaptureChanges) return;
    setShakingUnsaved(false);
    const raf = window.requestAnimationFrame(() => {
      setShakingUnsaved(true);
    });
    const timer = window.setTimeout(() => {
      setShakingUnsaved(false);
    }, 460);
    return () => {
      window.cancelAnimationFrame(raf);
      window.clearTimeout(timer);
    };
  }, [unsavedShakeKey, hasUnsavedCaptureChanges]);

  const encoders = report?.encoders ?? [];

  // Derive tailored Capture & Audio recommendations from detected PC hardware specs.
  const pcSpecs = (() => {
    const activeGpu =
      hwDevices.gpus.find((g) => String(g.index) === gpuIndex) ?? hwDevices.gpus[0];
    const activeMon =
      hwDevices.monitors.find((m) => String(m.index) === monitorIndex) ?? hwDevices.monitors[0];
    const gpuName = activeGpu?.name || report?.gpus?.[0] || "";
    const shortGpuName = gpuName
      .replace(/^NVIDIA GeForce\s+/i, "")
      .replace(/^AMD Radeon(\(TM\))?\s+/i, "Radeon ")
      .replace(/^Intel(\(R\))?\s+/i, "Intel ")
      .trim();
    const vramMb = activeGpu?.vram_mb ?? 0;
    const vramGb = vramMb >= 512 ? Math.round(vramMb / 1024) : 0;
    const monW = activeMon?.width || 1920;
    const monH = activeMon?.height || 1080;
    const monHz = activeMon?.refresh_rate || 60;
    const ramGb = hwDevices.ram_gb || 16;
    const cpuThreads = hwDevices.cpu_threads || 8;
    const hasHwEnc = encoders.some((e) => e.hardware);
    const isIntegrated =
      /intel.*(uhd|hd|iris)|radeon\s*\(tm\)\s*graphics|vega\s*\d|microsoft basic/i.test(
        gpuName
      ) && vramMb < 4096;

    const tier: "high" | "mid" | "low" =
      hasHwEnc &&
      !isIntegrated &&
      ramGb >= 16 &&
      (vramMb >= 10_000 ||
        /rtx\s*(40[789]0|50[789]0|30[89]0)|rx\s*(7[89]00|9070|6[89]00)/i.test(gpuName))
        ? "high"
        : hasHwEnc && !isIntegrated && (vramMb >= 3800 || /rtx|gtx|rx\s*\d|arc/i.test(gpuName))
        ? "mid"
        : "low";

    const hasEnc = (id: string) => encoders.some((e) => e.id === id);
    let recEncoder = encoders.find((e) => e.hardware)?.id ?? "h264_sw";
    let recEncoderReason = "Uses your hardware GPU encoder for minimal gaming FPS impact";
    if (
      tier === "high" &&
      hasEnc("av1_mf") &&
      /rtx\s*(40|50)|rx\s*(7|9)|arc/i.test(gpuName)
    ) {
      recEncoder = "av1_mf";
      recEncoderReason = `${shortGpuName || "Your GPU"} has hardware AV1 for best quality per MB`;
    } else if (hasEnc("hevc_mf") && (tier === "high" || monH >= 1440)) {
      recEncoder = "hevc_mf";
      recEncoderReason = `Hardware H.265 handles ${monH}p smoothly on ${shortGpuName || "your GPU"}`;
    } else if (hasEnc("h264_mf")) {
      recEncoder = "h264_mf";
      recEncoderReason = `Fast hardware H.264 on ${shortGpuName || "your GPU"} with universal playback support`;
    } else if (!hasHwEnc) {
      recEncoder = "h264_sw";
      recEncoderReason = "No hardware GPU encoder detected — falling back to CPU software encoding";
    }
    const recEncoderLabel =
      encoders.find((e) => e.id === recEncoder)?.label ?? "H.264 Software";

    let recResolution = "";
    let recResolutionLabel = "Source";
    let recResolutionReason = `Captures your native ${monW}×${monH} display cleanly`;
    if (tier === "high") {
      recResolution = "";
      recResolutionLabel = "Source";
      recResolutionReason = `${shortGpuName || "Your GPU"}${vramGb ? ` (${vramGb} GB VRAM)` : ""} handles native ${monW}×${monH} effortlessly`;
    } else if (tier === "mid") {
      if (monH > 1440) {
        recResolution = "1440";
        recResolutionLabel = "1440p";
        recResolutionReason = `Downscaling ${monH}p to 1440p keeps frame times smooth on ${shortGpuName || "your GPU"}`;
      } else {
        recResolution = "";
        recResolutionLabel = "Source";
        recResolutionReason = `Native ${monW}×${monH} runs smoothly on ${shortGpuName || "your GPU"}`;
      }
    } else if (monH > 1080) {
      recResolution = "1080";
      recResolutionLabel = "1080p";
      recResolutionReason = "1080p keeps encoding lightweight on your system";
    } else if (!hasHwEnc && cpuThreads < 8) {
      recResolution = "720";
      recResolutionLabel = "720p";
      recResolutionReason = `720p prevents CPU bottlenecks on ${cpuThreads} threads without a GPU encoder`;
    }

    const recFraming = "original";
    const recFramingLabel = "Original";
    const recFramingReason = `Matches your native ${monW}×${monH} monitor without cropping or stretching`;

    let recFps = 60;
    let recFpsReason = "Smooth 60 FPS capture with low GPU overhead";
    if (tier === "high" && monHz >= 120) {
      recFps = 120;
      recFpsReason = `Matches your ${monHz}Hz display with ${shortGpuName || "high-end GPU"} headroom`;
    } else if (tier === "low" && !hasHwEnc && cpuThreads < 8) {
      recFps = 30;
      recFpsReason = `30 FPS keeps gameplay responsive on ${cpuThreads} CPU threads`;
    }

    let recVideoQuality = "high";
    let recVideoQualityLabel = "High";
    let recVideoQualityReason = "Sharp gameplay detail with balanced clip file sizes";
    if (tier === "high" && vramGb >= 12 && ramGb >= 32) {
      recVideoQuality = "ultra";
      recVideoQualityLabel = "Ultra";
      recVideoQualityReason = `${vramGb} GB VRAM & ${ramGb} GB RAM easily sustain Ultra bitrate`;
    } else if (tier === "low") {
      recVideoQuality = "medium";
      recVideoQualityLabel = "Balanced";
      recVideoQualityReason = "Balances visual clarity with lower encoder & disk load";
    }

    const recCustomBitrate =
      tier === "high" ? (fps >= 120 ? 75 : 55) : tier === "mid" ? 40 : 20;
    const recCustomBitrateReason = `Ideal target bitrate for ${recResolutionLabel} @ ${fps} FPS on your PC`;

    let recDuration = 30;
    let recDurationReason = `Balanced 30s replay buffer for ${ramGb} GB RAM`;
    if (ramGb >= 32) {
      recDuration = 60;
      recDurationReason = `${ramGb} GB RAM easily supports 1m instant replays`;
    } else if (ramGb < 16) {
      recDuration = 15;
      recDurationReason = `15s replay buffer keeps memory & disk light on ${ramGb} GB RAM`;
    }

    const hasMic = hwDevices.inputs.length > 0;
    const recAudioTrackIds = hasMic
      ? ["__desktop__", "__game__", "__mic__"]
      : ["__desktop__", "__game__"];
    const recAudioTracks: AudioTrackInput[] = hasMic
      ? [
          { id: "__desktop__", label: "Desktop Audio" },
          { id: "__game__", label: "Game Audio" },
          { id: "__mic__", label: "Microphone" },
        ]
      : [
          { id: "__desktop__", label: "Desktop Audio" },
          { id: "__game__", label: "Game Audio" },
        ];
    const recAudioLabel = hasMic ? "Desktop + Game + Mic" : "Desktop + Game";
    const recAudioReason = hasMic
      ? "Separates desktop, game, and detected mic into independently editable tracks"
      : "Separates desktop and game audio for independent volume control in the editor";

    const recAudioBitrate = tier === "high" ? 256 : tier === "mid" ? 192 : 128;
    const recAudioBitrateReason =
      tier === "high"
        ? "High-bitrate 256 kbps AAC for studio-clean gameplay & voice"
        : tier === "mid"
        ? "Transparent 192 kbps AAC with minimal file size impact"
        : "Lightweight 128 kbps AAC encoding";

    const specBadges: string[] = [];
    if (shortGpuName) {
      specBadges.push(vramGb > 0 ? `${shortGpuName} (${vramGb} GB)` : shortGpuName);
    }
    if (activeMon && monW > 0 && monH > 0) {
      specBadges.push(`${monW}×${monH} @ ${monHz}Hz`);
    }
    if (hwDevices.ram_gb) {
      specBadges.push(`${ramGb} GB RAM`);
    }

    return {
      specBadges,
      recEncoder,
      recEncoderLabel,
      recEncoderReason,
      recResolution,
      recResolutionLabel,
      recResolutionReason,
      recFraming,
      recFramingLabel,
      recFramingReason,
      recFps,
      recFpsReason,
      recVideoQuality,
      recVideoQualityLabel,
      recVideoQualityReason,
      recCustomBitrate,
      recCustomBitrateReason,
      recDuration,
      recDurationReason,
      recAudioTrackIds,
      recAudioTracks,
      recAudioLabel,
      recAudioReason,
      recAudioBitrate,
      recAudioBitrateReason,
    };
  })();

  const hasAllRecommendedAudio = pcSpecs.recAudioTrackIds.every((id) =>
    audioTracks.some((t) => t.id === id)
  );
  const allCaptureRecommended =
    selectedEncoder === pcSpecs.recEncoder &&
    resolution === pcSpecs.recResolution &&
    captureFraming === pcSpecs.recFraming &&
    fps === pcSpecs.recFps &&
    videoQuality === pcSpecs.recVideoQuality &&
    bufferSeconds === pcSpecs.recDuration &&
    hasAllRecommendedAudio &&
    audioBitrateKbps === pcSpecs.recAudioBitrate;

  const applyAllRecommendedCapture = () => {
    if (isRecording) return;
    onChangeEncoder(pcSpecs.recEncoder);
    onChangeResolution(pcSpecs.recResolution);
    onChangeCaptureFraming(pcSpecs.recFraming);
    onChangeFps(pcSpecs.recFps);
    onChangeVideoQuality(pcSpecs.recVideoQuality);
    onChangeBufferSeconds(pcSpecs.recDuration);
    if (!hasAllRecommendedAudio) {
      const merged = [...audioTracks];
      for (const t of pcSpecs.recAudioTracks) {
        if (!merged.some((x) => x.id === t.id)) merged.push(t);
      }
      onChangeAudioTracks(merged);
    }
    onChangeAudioBitrateKbps(pcSpecs.recAudioBitrate);
  };

  const renderRecPointer = (
    matched: boolean,
    label: string,
    reason: string,
    onApply: () => void
  ) =>
    matched ? null : (
      <button
        type="button"
        className="rec-pointer"
        disabled={isRecording}
        onClick={onApply}
        data-tooltip={`${reason} — Click to apply`}
        data-tooltip-variant="info"
      >
        <Sparkles size={10} /> Recommended: {label}
      </button>
    );

  const encoderOptions: SelectOption[] =
    encoders.length > 0
      ? encoders.map((enc) => ({
          value: enc.id,
          label: enc.label,
          tag: enc.hardware ? "GPU" : "CPU",
          recommended: enc.id === pcSpecs.recEncoder,
        }))
      : [
          {
            value: "h264_sw",
            label: "H.264 Software",
            tag: "CPU",
            recommended: pcSpecs.recEncoder === "h264_sw",
          },
        ];

  const qualityOptions: SelectOption[] = [
    { value: "", label: "Source", tag: "Native", recommended: pcSpecs.recResolution === "" },
    { value: "1440", label: "1440p", recommended: pcSpecs.recResolution === "1440" },
    { value: "1080", label: "1080p", recommended: pcSpecs.recResolution === "1080" },
    { value: "720", label: "720p", recommended: pcSpecs.recResolution === "720" },
    { value: "480", label: "480p", recommended: pcSpecs.recResolution === "480" },
  ];

  const fpsOptions: SelectOption[] = [
    { value: "30", label: "30 FPS", recommended: pcSpecs.recFps === 30 },
    { value: "60", label: "60 FPS", recommended: pcSpecs.recFps === 60 },
    { value: "120", label: "120 FPS", recommended: pcSpecs.recFps === 120 },
    { value: "144", label: "144 FPS", recommended: pcSpecs.recFps === 144 },
  ];

  const videoQualityOptions: SelectOption[] = [
    { value: "low", label: "Compact", tag: "Small", recommended: pcSpecs.recVideoQuality === "low" },
    { value: "medium", label: "Balanced", recommended: pcSpecs.recVideoQuality === "medium" },
    { value: "high", label: "High", recommended: pcSpecs.recVideoQuality === "high" },
    { value: "ultra", label: "Ultra", recommended: pcSpecs.recVideoQuality === "ultra" },
    { value: "studio", label: "Near-Lossless", tag: "Max", recommended: pcSpecs.recVideoQuality === "studio" },
    { value: "custom", label: "Custom Bitrate" },
  ];

  const audioBitrateOptions: SelectOption[] = [
    { value: "128", label: "128 kbps", recommended: pcSpecs.recAudioBitrate === 128 },
    { value: "192", label: "192 kbps", recommended: pcSpecs.recAudioBitrate === 192 },
    { value: "256", label: "256 kbps", recommended: pcSpecs.recAudioBitrate === 256 },
    { value: "320", label: "320 kbps", tag: "Studio", recommended: pcSpecs.recAudioBitrate === 320 },
  ];

  const captureFramingOptions: SelectOption[] = [
    { value: "original", label: "Original (Native)", recommended: pcSpecs.recFraming === "original" },
    { value: "16:9_stretch", label: "Stretch to 16:9" },
    { value: "16:9_crop", label: "Crop to 16:9" },
    { value: "16:9_fit", label: "Fit to 16:9 (Letterbox)" },
    { value: "9:16_crop", label: "9:16 Vertical (Crop)", tag: "Shorts" },
    { value: "9:16_stretch", label: "Stretch to 9:16 Vertical" },
    { value: "9:16_fit", label: "Fit to 9:16 (Letterbox)" },
    { value: "4:3_stretch", label: "Stretch to 4:3" },
    { value: "4:3_crop", label: "Crop to 4:3" },
    { value: "1:1_crop", label: "1:1 Square (Crop)" },
    { value: "1:1_stretch", label: "Stretch to 1:1 Square" },
    { value: "21:9_crop", label: "21:9 Ultrawide (Crop)" },
  ];

  const estimatedVideoMbps = (() => {
    if (videoQuality === "custom") return Math.max(5, Math.min(150, customBitrateMbps));
    const presetMap: Record<string, { base: number; min: number; max: number }> = {
      low: { base: 14, min: 6, max: 45 },
      medium: { base: 25, min: 10, max: 70 },
      high: { base: 45, min: 20, max: 120 },
      ultra: { base: 70, min: 30, max: 150 },
      studio: { base: 100, min: 45, max: 180 },
    };
    const p = presetMap[videoQuality] ?? presetMap.high;
    const selectedMon = hwDevices.monitors.find(
      (m) => String(m.index) === monitorIndex
    ) ?? hwDevices.monitors[0];
    const targetH = resolution ? Number(resolution) : selectedMon?.height ?? 1080;
    const targetW = resolution
      ? Math.round((targetH * 16) / 9)
      : selectedMon?.width ?? 1920;
    const resScale = (targetW * targetH) / (1920 * 1080);
    const fpsScale = Math.min(2.5, Math.max(0.5, fps / 60));
    const mbps = p.base * Math.max(0.55, Math.sqrt(resScale)) * Math.pow(fpsScale, 0.75);
    return Math.round(Math.min(p.max, Math.max(p.min, mbps)));
  })();

  const estimatedClipMb = Math.max(
    1,
    Math.round(
      ((estimatedVideoMbps + (audioBitrateKbps * Math.max(1, audioTracks.length)) / 1000) *
        bufferSeconds) /
        8
    )
  );

  const screenshotQualityOptions: SelectOption[] = [
    { value: "png", label: "Lossless (PNG)", tag: "Default" },
    { value: "jpeg_95", label: "High (JPEG 95%)" },
    { value: "jpeg_85", label: "Balanced (JPEG 85%)" },
    { value: "jpeg_70", label: "Compact (JPEG 70%)" },
  ];

  const highlightStyleOptions: SelectOption[] = [
    { value: "accent_rounded", label: "Rounded Accent", tag: "Default" },
    { value: "default", label: "Classic (Notched)" },
    { value: "rounded", label: "Rounded" },
    { value: "box", label: "Minimal Box" },
    { value: "dashed", label: "Dashed" },
    { value: "accent", label: "Theme Accent" },
    { value: "corners_only", label: "Viewfinder Corners" },
  ];

  const notificationDurationOptions: SelectOption[] = [
    { value: "1500", label: "1.5 seconds" },
    { value: "2000", label: "2 seconds" },
    { value: "3000", label: "3 seconds", tag: "Default" },
    { value: "4000", label: "4 seconds" },
    { value: "5000", label: "5 seconds" },
    { value: "7000", label: "7 seconds" },
    { value: "10000", label: "10 seconds" },
  ];

  const colorFormatOptions: SelectOption[] = [
    { value: "hex", label: "HEX (#RRGGBB)", tag: "Default" },
    { value: "hex_lower", label: "HEX lowercase (#rrggbb)" },
    { value: "hex_raw", label: "HEX no # (RRGGBB)" },
    { value: "rgb", label: "RGB (rgb(r, g, b))" },
    { value: "rgba", label: "RGBA (rgba(r, g, b, 1))" },
    { value: "rgb_csv", label: "RGB values (r, g, b)" },
    { value: "hsl", label: "HSL (hsl(h, s%, l%))" },
    { value: "hsv", label: "HSV (hsv(h, s%, v%))" },
    { value: "cmyk", label: "CMYK (cmyk(c%, m%, y%, k%))" },
    { value: "decimal", label: "Decimal (24-bit integer)" },
  ];

  const soundOptions: SelectOption[] = [
    { value: "chime", label: "Chime", tag: "Default" },
    { value: "snap", label: "Crisp Snap" },
    { value: "blip", label: "Double Blip" },
    { value: "pop", label: "Soft Pop" },
    { value: "sparkle", label: "Sparkle" },
    { value: "ping", label: "Glass Ping" },
    { value: "shutter", label: "Camera Shutter" },
    { value: "retro", label: "Retro Coin" },
    { value: "chord", label: "Warm Chord" },
    { value: "custom", label: "Custom File" },
  ];

  const outputDeviceOptions: SelectOption[] = [
    { value: "", label: "Default Output", tag: "Auto" },
    ...hwDevices.outputs.map((d) => ({ value: d, label: d })),
  ];

  const micDeviceOptions: SelectOption[] = [
    { value: "", label: "Default Microphone", tag: "Auto" },
    ...hwDevices.inputs.map((d) => ({ value: d, label: d })),
  ];

  const gpuOptions: SelectOption[] = [
    { value: "", label: "Auto (Primary GPU)", tag: "Auto" },
    ...hwDevices.gpus.map((g) => ({ value: String(g.index), label: g.name })),
  ];

  const monitorOptions: SelectOption[] = [
    { value: "", label: "Primary Display", tag: "Auto" },
    ...hwDevices.monitors.map((m) => ({
      value: String(m.index),
      label:
        m.width > 0 && m.height > 0
          ? `Display ${m.index} (${m.width}×${m.height})`
          : `Display ${m.index} (${m.name})`,
    })),
  ];

  const durationPresets = [10, 15, 30, 60, 120, 180, 300];

  const toggleAudioTrack = (track: AudioTrackInput) => {
    const exists = audioTracks.some((t) => t.id === track.id);
    if (exists) {
      onChangeAudioTracks(audioTracks.filter((t) => t.id !== track.id));
    } else {
      onChangeAudioTracks([...audioTracks, track]);
    }
  };

  const audioSummaryLabel =
    audioTracks.length === 0
      ? "Muted"
      : audioTracks.length === 1
      ? audioTracks[0].label
      : `${audioTracks.length} Tracks`;

  const availableAudioSources: {
    group: string;
    items: (AudioTrackInput & { tag?: string })[];
  }[] = [
    {
      group: "System & Game",
      items: [
        { id: "__desktop__", label: "Desktop Audio", tag: "Default" },
        { id: "__game__", label: "Game Audio", tag: "Game" },
        { id: "__mic__", label: "Microphone", tag: "Mic" },
      ],
    },
    ...(audioApps.length > 0
      ? [
          {
            group: "Applications (Separated)",
            items: audioApps.map((app) => ({
              id: app.id,
              label: app.name,
              tag: "App",
            })),
          },
        ]
      : []),
    ...(hwDevices.inputs.length > 0
      ? [
          {
            group: "Input Devices",
            items: hwDevices.inputs.map((dev) => ({
              id: `mic:${dev}`,
              label: dev,
              tag: "Mic",
            })),
          },
        ]
      : []),
  ];

  const settingsCategoryGroups: {
    group: string;
    items: {
      id:
        | "capture"
        | "devices"
        | "storage"
        | "screenshots"
        | "keybinds"
        | "appearance"
        | "notifications"
        | "startup"
        | "advanced"
        | "privacy"
        | "about";
      label: string;
      title: string;
      desc: string;
      icon: React.ReactNode;
      dot?: "danger" | "accent";
    }[];
  }[] = [
    {
      group: "Capture",
      items: [
        {
          id: "capture",
          label: "Capture & Audio",
          title: "Capture & Audio",
          desc: "Configure video encoding, resolution, frame rate, clip duration, and separated audio tracks.",
          icon: <Sliders size={14} />,
          dot: hasUnsavedCaptureChanges ? "accent" : undefined,
        },
        {
          id: "devices",
          label: "Devices",
          title: "Devices & Hardware",
          desc: "Choose your audio output, microphone input, capture GPU, and target display.",
          icon: <Cpu size={14} />,
        },
        {
          id: "storage",
          label: "Storage",
          title: "Storage",
          desc: "Manage clips and screenshots folders, file naming formats, and Storage Sense limits.",
          icon: <HardDrive size={14} />,
          dot:
            pendingMigrations.clips || pendingMigrations.screenshots ? "accent" : undefined,
        },
        {
          id: "screenshots",
          label: "Screenshots",
          title: "Screenshots",
          desc: "Customize clipboard behavior, image quality, selection box style, and color picker format.",
          icon: <Camera size={14} />,
        },
        {
          id: "keybinds",
          label: "Keybinds",
          title: "Global Keybinds",
          desc: "Set system-wide shortcuts for clipping, recording, screenshots, color picking, and bookmarks.",
          icon: <Keyboard size={14} />,
        },
      ],
    },
    {
      group: "Preferences",
      items: [
        {
          id: "appearance",
          label: "Appearance",
          title: "Appearance & Theme",
          desc: "Pick a color theme, match your desktop wallpaper, adjust UI scale, and configure the sidebar.",
          icon: <Palette size={14} />,
        },
        {
          id: "notifications",
          label: "Notifications",
          title: "Notifications & Sounds",
          desc: "Control screen overlay alerts, notification filters, and clip sound effects.",
          icon: <Bell size={14} />,
        },
        {
          id: "startup",
          label: "Startup",
          title: "Startup & Tray",
          desc: "Choose how Moment launches with Windows and behaves when closing the window.",
          icon: <Power size={14} />,
        },
      ],
    },
    {
      group: "System",
      items: [
        {
          id: "advanced",
          label: "Advanced",
          title: "Advanced & Reset",
          desc: "Restart the capture engine, manage dependencies, re-run setup, or reset settings.",
          icon: <Wrench size={14} />,
          dot: report && !report.all_required_ready ? "danger" : undefined,
        },
        {
          id: "privacy",
          label: "Privacy",
          title: "Privacy & Telemetry",
          desc: "Review and control optional anonymous error reporting.",
          icon: <ShieldCheck size={14} />,
        },
        {
          id: "about",
          label: "About & Updates",
          title: "About & Updates",
          desc: "Check for updates, report bugs, request features, or uninstall Moment.",
          icon: <Info size={14} />,
          dot: availableUpdate ? "danger" : undefined,
        },
      ],
    },
  ];

  const activeCategoryMeta =
    settingsCategoryGroups
      .flatMap((g) => g.items)
      .find((item) => item.id === activeCategory) ?? settingsCategoryGroups[0].items[0];

  const handleSelectCategory = (id: typeof activeCategory) => {
    setActiveCategory(id);
    if (id !== "keybinds") setListeningFor(null);
    if (id === "advanced") setAdvancedOpen(true);
    settingsContentRef.current?.scrollTo({ top: 0 });
  };

  return (
    <div className="settings-layout">
      <aside className="settings-sidebar" aria-label="Settings categories">
        <div className="settings-sidebar-header">
          <div className="settings-sidebar-title">Settings</div>
        </div>
        <nav className="settings-sidebar-nav">
          {settingsCategoryGroups.map((grp) => (
            <div key={grp.group} className="settings-sidebar-group">
              <div className="settings-sidebar-group-label">{grp.group}</div>
              {grp.items.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className={`settings-cat-item ${activeCategory === item.id ? "is-active" : ""}`}
                  onClick={() => handleSelectCategory(item.id)}
                >
                  {item.icon}
                  <span>{item.label}</span>
                  {item.dot && (
                    <span
                      className={`settings-cat-dot ${
                        item.dot === "danger" ? "is-danger" : "is-accent"
                      }`}
                    />
                  )}
                </button>
              ))}
            </div>
          ))}
        </nav>
        {appInfo && (
          <div className="settings-sidebar-footer">
            <span>Moment v{appInfo.version}</span>
          </div>
        )}
      </aside>

      <div className="settings-main">
        <header className="settings-pane-header">
          <div className="settings-pane-heading">
            <h2>{activeCategoryMeta.title}</h2>
            <p>{activeCategoryMeta.desc}</p>
          </div>
          {onClose && (
            <button
              type="button"
              className="settings-close-btn"
              onClick={onClose}
              aria-label="Close settings"
              data-tooltip="Close settings"
              data-tooltip-kbd="Esc"
              data-tooltip-pos="bottom"
              data-tooltip-variant="compact"
            >
              <X size={16} />
            </button>
          )}
        </header>

        <div className="settings-content-pane" ref={settingsContentRef}>
          <div className={`settings-page ${hasUnsavedCaptureChanges ? "has-unsaved-bar" : ""}`}>

          {activeCategory === "capture" && (
            <section className="settings-card">
        <div className="settings-card-title">
          <Sliders size={15} />
          <span>Capture &amp; Audio</span>
          {isRecording ? (
            <span className="settings-lock-note">Stop recording to edit</span>
          ) : (
            <button
              type="button"
              className="btn btn-secondary btn-sm"
              style={{ marginLeft: "auto" }}
              disabled={allCaptureRecommended}
              onClick={applyAllRecommendedCapture}
              data-tooltip={
                allCaptureRecommended
                  ? "All capture settings match your PC specs"
                  : "Apply all hardware-recommended capture & audio settings"
              }
              data-tooltip-variant="info"
            >
              {allCaptureRecommended ? (
                <>
                  <Check size={12} /> Recommended Applied
                </>
              ) : (
                <>
                  <Sparkles size={12} /> Apply Recommended
                </>
              )}
            </button>
          )}
        </div>

        {pcSpecs.specBadges.length > 0 && (
          <div className="pc-specs-strip">
            <Cpu size={13} />
            <span className="pc-specs-label">Detected PC:</span>
            {pcSpecs.specBadges.map((badge, idx) => (
              <span key={badge} className="pc-specs-item">
                {idx > 0 && <span className="capture-quality-dot">•</span>}
                <strong>{badge}</strong>
              </span>
            ))}
          </div>
        )}

        <div className="keybinds-list">
          <div className="keybind-row">
            <div>
              <div className="keybind-name-row">
                <span className="keybind-name">Encoder</span>
                {renderRecPointer(
                  selectedEncoder === pcSpecs.recEncoder,
                  pcSpecs.recEncoderLabel,
                  pcSpecs.recEncoderReason,
                  () => onChangeEncoder(pcSpecs.recEncoder)
                )}
              </div>
              <div className="keybind-desc">
                Hardware GPU encoders deliver smoother performance with lower CPU usage
              </div>
            </div>
            <CustomSelect
              label=""
              value={selectedEncoder}
              options={encoderOptions}
              onChange={onChangeEncoder}
              disabled={isRecording}
            />
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name-row">
                <span className="keybind-name">Resolution</span>
                {renderRecPointer(
                  resolution === pcSpecs.recResolution,
                  pcSpecs.recResolutionLabel,
                  pcSpecs.recResolutionReason,
                  () => onChangeResolution(pcSpecs.recResolution)
                )}
              </div>
              <div className="keybind-desc">
                Output video resolution; Source captures at your monitor&apos;s native resolution
              </div>
            </div>
            <CustomSelect
              label=""
              value={resolution}
              options={qualityOptions}
              onChange={onChangeResolution}
              disabled={isRecording}
            />
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name-row">
                <span className="keybind-name">Aspect / Framing</span>
                {renderRecPointer(
                  captureFraming === pcSpecs.recFraming,
                  pcSpecs.recFramingLabel,
                  pcSpecs.recFramingReason,
                  () => onChangeCaptureFraming(pcSpecs.recFraming)
                )}
              </div>
              <div className="keybind-desc">
                Crop, stretch, or letterbox captured video to a target aspect ratio
              </div>
            </div>
            <CustomSelect
              label=""
              value={captureFraming}
              options={captureFramingOptions}
              onChange={onChangeCaptureFraming}
              disabled={isRecording}
            />
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name-row">
                <span className="keybind-name">Frame Rate (FPS)</span>
                {renderRecPointer(
                  fps === pcSpecs.recFps,
                  `${pcSpecs.recFps} FPS`,
                  pcSpecs.recFpsReason,
                  () => onChangeFps(pcSpecs.recFps)
                )}
              </div>
              <div className="keybind-desc">
                Higher frame rates look smoother but use more GPU and disk space
              </div>
            </div>
            <CustomSelect
              label=""
              value={String(fps)}
              options={fpsOptions}
              onChange={(v) => onChangeFps(Number(v))}
              disabled={isRecording}
            />
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name-row">
                <span className="keybind-name">Video Quality</span>
                {renderRecPointer(
                  videoQuality === pcSpecs.recVideoQuality,
                  pcSpecs.recVideoQualityLabel,
                  pcSpecs.recVideoQualityReason,
                  () => onChangeVideoQuality(pcSpecs.recVideoQuality)
                )}
              </div>
              <div className="keybind-desc">
                Choose a bitrate preset or configure a custom target bitrate
              </div>
            </div>
            <CustomSelect
              label=""
              value={videoQuality}
              options={videoQualityOptions}
              onChange={onChangeVideoQuality}
              disabled={isRecording}
            />
          </div>

          {videoQuality === "custom" && (
            <div className="keybind-row">
              <div>
                <div className="keybind-name-row">
                  <span className="keybind-name">Target Bitrate</span>
                  {renderRecPointer(
                    customBitrateMbps === pcSpecs.recCustomBitrate,
                    `${pcSpecs.recCustomBitrate} Mbps`,
                    pcSpecs.recCustomBitrateReason,
                    () => onChangeCustomBitrateMbps(pcSpecs.recCustomBitrate)
                  )}
                </div>
                <div className="keybind-desc">
                  Fine-tune the target video bitrate in megabits per second
                </div>
              </div>
              <div className="duration-slider-control">
                <div className="custom-select-control">
                  <div className="duration-slider-pill">
                    <input
                      type="range"
                      min={5}
                      max={150}
                      step={5}
                      value={customBitrateMbps}
                      disabled={isRecording}
                      className="duration-slider"
                      onChange={(e) => onChangeCustomBitrateMbps(Number(e.target.value))}
                    />
                    <span className="duration-slider-value">{customBitrateMbps} Mbps</span>
                  </div>
                </div>
              </div>
            </div>
          )}

          <div className="keybind-row">
            <div>
              <div className="keybind-name-row">
                <span className="keybind-name">Clip Duration</span>
                {renderRecPointer(
                  bufferSeconds === pcSpecs.recDuration,
                  formatBufferDuration(pcSpecs.recDuration),
                  pcSpecs.recDurationReason,
                  () => onChangeBufferSeconds(pcSpecs.recDuration)
                )}
              </div>
              <div className="keybind-desc">
                How much recent screen activity is saved whenever you trigger a clip
              </div>
            </div>
            <div className="duration-slider-control" ref={durationMenuRef}>
              <div className="custom-select-control">
                <div className="duration-slider-pill">
                  <input
                    type="range"
                    min={10}
                    max={300}
                    step={5}
                    value={bufferSeconds}
                    disabled={isRecording}
                    className="duration-slider"
                    onChange={(e) => onChangeBufferSeconds(Number(e.target.value))}
                  />
                  <span className="duration-slider-value">
                    {formatBufferDuration(bufferSeconds)}
                  </span>
                  <button
                    type="button"
                    className={`duration-chevron-btn ${durationMenuOpen ? "is-open" : ""}`}
                    disabled={isRecording}
                    aria-label="Duration presets"
                    onClick={(e) => {
                      e.stopPropagation();
                      if (!isRecording) setDurationMenuOpen((v) => !v);
                    }}
                  >
                    <ChevronDown size={13} className="custom-select-chevron" />
                  </button>
                </div>

                {durationMenuOpen && (
                  <div className="custom-select-menu duration-presets-menu" role="listbox">
                    {durationPresets.map((secs) => {
                      const isSelected = bufferSeconds === secs;
                      const isRec = secs === pcSpecs.recDuration;
                      return (
                        <button
                          key={secs}
                          type="button"
                          role="option"
                          aria-selected={isSelected}
                          className={`custom-select-option ${
                            isSelected ? "is-selected" : ""
                          }`}
                          onClick={(e) => {
                            e.stopPropagation();
                            onChangeBufferSeconds(secs);
                            setDurationMenuOpen(false);
                          }}
                        >
                          <span className="option-check">
                            {isSelected && <Check size={12} strokeWidth={2.5} />}
                          </span>
                          <span className="option-label">
                            {formatBufferDuration(secs)}
                          </span>
                          {isRec && (
                            <span className="select-tag is-recommended">
                              <Sparkles size={10} /> Recommended
                            </span>
                          )}
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
            </div>
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name-row">
                <span className="keybind-name">Audio Tracks</span>
                {renderRecPointer(
                  hasAllRecommendedAudio,
                  pcSpecs.recAudioLabel,
                  pcSpecs.recAudioReason,
                  () => {
                    const merged = [...audioTracks];
                    for (const t of pcSpecs.recAudioTracks) {
                      if (!merged.some((x) => x.id === t.id)) merged.push(t);
                    }
                    onChangeAudioTracks(merged);
                  }
                )}
              </div>
              <div className="keybind-desc">
                Select which audio sources are captured as separate editable tracks
              </div>
            </div>
            <div className="custom-select" ref={audioMenuRef}>
              <div className="custom-select-control">
                <button
                  type="button"
                  className={`custom-select-trigger ${audioMenuOpen ? "is-open" : ""}`}
                  disabled={isRecording}
                  onClick={(e) => {
                    e.stopPropagation();
                    if (isRecording) return;
                    if (!audioMenuOpen) refreshAudioApps();
                    setAudioMenuOpen((v) => !v);
                  }}
                >
                  <AudioLines size={12} />
                  <span className="custom-select-value">{audioSummaryLabel}</span>
                  {audioTracks.length > 1 && (
                    <span className="select-tag">{audioTracks.length}</span>
                  )}
                  <ChevronDown size={13} className="custom-select-chevron" />
                </button>

                {audioMenuOpen && (
                  <div className="custom-select-menu audio-tracks-menu">
                    {availableAudioSources.map((grp) => (
                      <div key={grp.group} className="audio-group">
                        <div className="audio-group-label">{grp.group}</div>
                        {grp.items.map((item) => {
                          const checked = audioTracks.some((t) => t.id === item.id);
                          const isRec = pcSpecs.recAudioTrackIds.includes(item.id);
                          return (
                            <button
                              key={item.id}
                              type="button"
                              className={`custom-select-option ${
                                checked ? "is-selected" : ""
                              }`}
                              onClick={(e) => {
                                e.stopPropagation();
                                toggleAudioTrack({
                                  id: item.id,
                                  label: item.label,
                                });
                              }}
                            >
                              <span
                                className={`option-checkbox ${
                                  checked ? "is-checked" : ""
                                }`}
                              >
                                {checked && <Check size={11} strokeWidth={3} />}
                              </span>
                              <span className="option-label">{item.label}</span>
                              {isRec && (
                                <span className="select-tag is-recommended">
                                  <Sparkles size={10} /> Recommended
                                </span>
                              )}
                              {item.tag && !isRec && (
                                <span className="select-tag">{item.tag}</span>
                              )}
                            </button>
                          );
                        })}
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </div>
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name-row">
                <span className="keybind-name">Audio Bitrate</span>
                {renderRecPointer(
                  audioBitrateKbps === pcSpecs.recAudioBitrate,
                  `${pcSpecs.recAudioBitrate} kbps`,
                  pcSpecs.recAudioBitrateReason,
                  () => onChangeAudioBitrateKbps(pcSpecs.recAudioBitrate)
                )}
              </div>
              <div className="keybind-desc">
                Audio encoding quality for desktop, game, and microphone tracks
              </div>
            </div>
            <CustomSelect
              label=""
              value={String(audioBitrateKbps)}
              options={audioBitrateOptions}
              onChange={(v) => onChangeAudioBitrateKbps(Number(v))}
              disabled={isRecording}
            />
          </div>
        </div>
        <div className="capture-quality-summary">
          <span>
            Target video bitrate: <strong>~{estimatedVideoMbps} Mbps</strong>
          </span>
          <span className="capture-quality-dot">•</span>
          <span>
            Audio: <strong>{audioBitrateKbps} kbps</strong>
          </span>
          <span className="capture-quality-dot">•</span>
          <span>
            Est. {formatBufferDuration(bufferSeconds)} clip:{" "}
            <strong>
              {estimatedClipMb >= 1024
                ? `~${(estimatedClipMb / 1024).toFixed(2)} GB`
                : `~${estimatedClipMb} MB`}
            </strong>
          </span>
        </div>
      </section>
          )}

          {activeCategory === "devices" && (
      <section className="settings-card">
        <div className="settings-card-title">
          <Cpu size={15} />
          <span>Devices &amp; Hardware</span>
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            style={{ marginLeft: "auto" }}
            disabled={isRecording}
            onClick={refreshHardwareDevices}
            data-tooltip="Re-scan connected audio devices, GPUs, and displays"
            data-tooltip-variant="info"
          >
            <RefreshCw size={12} /> Refresh
          </button>
        </div>

        <div className="keybinds-list">
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Audio Output</div>
              <div className="keybind-desc">
                Speakers or headset used for Desktop Audio capture
              </div>
            </div>
            <CustomSelect
              label=""
              value={outputDevice}
              options={outputDeviceOptions}
              onChange={onChangeOutputDevice}
              disabled={isRecording}
            />
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name">Microphone Input</div>
              <div className="keybind-desc">
                Microphone device used when the Microphone track is enabled
              </div>
            </div>
            <CustomSelect
              label=""
              value={micDevice}
              options={micDeviceOptions}
              onChange={onChangeMicDevice}
              disabled={isRecording}
            />
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name">Capture GPU</div>
              <div className="keybind-desc">
                Graphics adapter used for screen capture and hardware encoding
              </div>
            </div>
            <CustomSelect
              label=""
              value={gpuIndex}
              options={gpuOptions}
              onChange={onChangeGpuIndex}
              disabled={isRecording}
            />
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name">Display</div>
              <div className="keybind-desc">
                Monitor captured during clipping and full-screen recording
              </div>
            </div>
            <CustomSelect
              label=""
              value={monitorIndex}
              options={monitorOptions}
              onChange={onChangeMonitorIndex}
              disabled={isRecording}
            />
          </div>
        </div>
      </section>
          )}

          {activeCategory === "storage" && (
      <section className="settings-card">
        <div className="settings-card-title">
          <HardDrive size={15} />
          <span>Storage</span>
        </div>
        <div className="keybinds-list">
          <div className="keybind-row">
            <div style={{ minWidth: 0 }}>
              <div className="keybind-name">Clips Storage Folder</div>
              <div
                className="keybind-desc storage-path-inline"
                data-tooltip={report?.clips_dir || undefined}
                data-tooltip-variant="info"
              >
                {report?.clips_dir ?? "Loading..."}
              </div>
              {pendingMigrations.clips && (
                <div
                  className="keybind-desc storage-migration-hint"
                  data-tooltip={`Previous folder: ${pendingMigrations.clips.source_dir}`}
                  data-tooltip-variant="info"
                >
                  {pendingMigrations.clips.file_count}{" "}
                  {pendingMigrations.clips.file_count === 1 ? "clip" : "clips"}
                  {pendingMigrations.clips.folder_count > 0
                    ? ` & ${pendingMigrations.clips.folder_count} ${
                        pendingMigrations.clips.folder_count === 1 ? "folder" : "folders"
                      }`
                    : ""}{" "}
                  in previous folder
                </div>
              )}
            </div>
            <div className="storage-row-actions">
              {pendingMigrations.clips && (
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  disabled={checking || downloading || migratingClips}
                  onClick={onMigrateClips}
                  data-tooltip={`Move clips & folders from ${pendingMigrations.clips.source_dir}`}
                  data-tooltip-variant="accent"
                >
                  {migratingClips ? (
                    <>
                      <RefreshCw size={13} className="spin" /> Migrating...
                    </>
                  ) : (
                    <>
                      <FolderInput size={13} /> Migrate Clips
                    </>
                  )}
                </button>
              )}
              <button
                type="button"
                className="btn btn-secondary btn-sm"
                disabled={checking || downloading || migratingClips}
                onClick={onChangeClipsDir}
              >
                <FolderOpen size={13} /> Change Folder
              </button>
            </div>
          </div>
          <div className="keybind-row">
            <div style={{ minWidth: 0 }}>
              <div className="keybind-name">Screenshots Storage Folder</div>
              <div
                className="keybind-desc storage-path-inline"
                data-tooltip={screenshotsDir || undefined}
                data-tooltip-variant="info"
              >
                {screenshotsDir || (report?.clips_dir ? `${report.clips_dir}\\Screenshots` : "Loading...")}
              </div>
              {pendingMigrations.screenshots && (
                <div
                  className="keybind-desc storage-migration-hint"
                  data-tooltip={`Previous folder: ${pendingMigrations.screenshots.source_dir}`}
                  data-tooltip-variant="info"
                >
                  {pendingMigrations.screenshots.file_count}{" "}
                  {pendingMigrations.screenshots.file_count === 1 ? "screenshot" : "screenshots"} in
                  previous folder
                </div>
              )}
            </div>
            <div className="storage-row-actions">
              {pendingMigrations.screenshots && (
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  disabled={checking || downloading || migratingScreenshots}
                  onClick={onMigrateScreenshots}
                  data-tooltip={`Move screenshots from ${pendingMigrations.screenshots.source_dir}`}
                  data-tooltip-variant="accent"
                >
                  {migratingScreenshots ? (
                    <>
                      <RefreshCw size={13} className="spin" /> Migrating...
                    </>
                  ) : (
                    <>
                      <FolderInput size={13} /> Migrate Screenshots
                    </>
                  )}
                </button>
              )}
              <button
                type="button"
                className="btn btn-secondary btn-sm"
                disabled={checking || downloading || migratingScreenshots}
                onClick={onChangeScreenshotsDir}
              >
                <FolderOpen size={13} /> Change Folder
              </button>
            </div>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Separate Games into Folders</div>
              <div className="keybind-desc">
                Save clips and recordings into separate system folders named after each detected game
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={organizeClipsByGame}
              className={`toggle-switch ${organizeClipsByGame ? "is-on" : ""}`}
              onClick={() => onChangeOrganizeClipsByGame(!organizeClipsByGame)}
            >
              <span className="toggle-thumb" />
            </button>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Clip Name Format</div>
              <div className="keybind-desc">
                Right-click the input to insert variables like <code>{"{game}"}</code> or <code>{"{random_word}"}</code>
              </div>
            </div>
            <input
              ref={clipFmtInputRef}
              type="text"
              className="name-format-input"
              autoComplete="off"
              spellCheck={false}
              value={clipNameFormat}
              placeholder="Clip_{date}_{time}"
              onChange={(e) =>
                onChangeNameFormats(e.target.value, recordingNameFormat, screenshotNameFormat)
              }
              onContextMenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                const el = e.currentTarget;
                openTokenMenu({
                  target: "clip",
                  x: e.clientX,
                  y: e.clientY,
                  selStart: el.selectionStart ?? clipNameFormat.length,
                  selEnd: el.selectionEnd ?? clipNameFormat.length,
                });
              }}
            />
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Recording Name Format</div>
              <div className="keybind-desc">
                Right-click the input to insert variables for full-screen recordings
              </div>
            </div>
            <input
              ref={recFmtInputRef}
              type="text"
              className="name-format-input"
              autoComplete="off"
              spellCheck={false}
              value={recordingNameFormat}
              placeholder="Recording_{date}_{time}"
              onChange={(e) =>
                onChangeNameFormats(clipNameFormat, e.target.value, screenshotNameFormat)
              }
              onContextMenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                const el = e.currentTarget;
                openTokenMenu({
                  target: "recording",
                  x: e.clientX,
                  y: e.clientY,
                  selStart: el.selectionStart ?? recordingNameFormat.length,
                  selEnd: el.selectionEnd ?? recordingNameFormat.length,
                });
              }}
            />
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Screenshot Name Format</div>
              <div className="keybind-desc">
                Right-click the input to insert variables for saved screenshots
              </div>
            </div>
            <input
              ref={shotFmtInputRef}
              type="text"
              className="name-format-input"
              autoComplete="off"
              spellCheck={false}
              value={screenshotNameFormat}
              placeholder="Screenshot_{date}_{time}"
              onChange={(e) =>
                onChangeNameFormats(clipNameFormat, recordingNameFormat, e.target.value)
              }
              onContextMenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                const el = e.currentTarget;
                openTokenMenu({
                  target: "screenshot",
                  x: e.clientX,
                  y: e.clientY,
                  selStart: el.selectionStart ?? screenshotNameFormat.length,
                  selEnd: el.selectionEnd ?? screenshotNameFormat.length,
                });
              }}
            />
          </div>

          {(() => {
            const formatUsed = (bytes: number) => {
              const gb = 1024 * 1024 * 1024;
              const mb = 1024 * 1024;
              if (bytes >= gb) return `${(bytes / gb).toFixed(2)} GB`;
              if (bytes >= mb) return `${(bytes / mb).toFixed(1)} MB`;
              return `${Math.max(bytes > 0 ? 1 : 0, Math.floor(bytes / 1024))} KB`;
            };
            const formatMbLimit = (mb: number) =>
              mb >= 1000
                ? `${mb % 1000 === 0 ? (mb / 1000).toFixed(0) : (mb / 1000).toFixed(1)} GB`
                : `${mb} MB`;

            const clipsMaxBytes = Math.max(1, storageSenseClipsMaxGb) * 1024 * 1024 * 1024;
            const clipsPct = Math.min(100, (storageSenseClipsUsedBytes / clipsMaxBytes) * 100);
            const clipsFull = storageSenseClipsEnabled && storageSenseClipsUsedBytes >= clipsMaxBytes;
            const clipsWarn = storageSenseClipsEnabled && !clipsFull && clipsPct >= 85;

            const shotsMaxBytes = Math.max(100, storageSenseScreenshotsMaxMb) * 1024 * 1024;
            const shotsPct = Math.min(100, (storageSenseScreenshotsUsedBytes / shotsMaxBytes) * 100);
            const shotsFull =
              storageSenseScreenshotsEnabled && storageSenseScreenshotsUsedBytes >= shotsMaxBytes;
            const shotsWarn = storageSenseScreenshotsEnabled && !shotsFull && shotsPct >= 85;

            return (
              <>
                <div className="storage-sense-block">
                  <div className="storage-sense-header">
                    <div>
                      <div className="keybind-name">Clips Storage Sense</div>
                      <div className="keybind-desc">
                        Warn and prevent saving new clips or recordings once clips storage hits the cap
                      </div>
                    </div>
                    <button
                      type="button"
                      role="switch"
                      aria-checked={storageSenseClipsEnabled}
                      className={`toggle-switch ${storageSenseClipsEnabled ? "is-on" : ""}`}
                      onClick={() =>
                        onChangeStorageSense(
                          !storageSenseClipsEnabled,
                          storageSenseClipsMaxGb,
                          storageSenseScreenshotsEnabled,
                          storageSenseScreenshotsMaxMb
                        )
                      }
                    >
                      <span className="toggle-thumb" />
                    </button>
                  </div>
                  <div
                    className={`storage-sense-slider-row ${
                      !storageSenseClipsEnabled ? "is-disabled" : ""
                    }`}
                  >
                    <div className="storage-sense-meter">
                      <div
                        className={`storage-sense-meter-labels ${
                          clipsFull ? "is-full" : clipsWarn ? "is-warn" : ""
                        }`}
                      >
                        <span>
                          Used: <strong>{formatUsed(storageSenseClipsUsedBytes)}</strong> /{" "}
                          {storageSenseClipsMaxGb} GB
                        </span>
                        {clipsFull && <strong>Limit reached</strong>}
                      </div>
                      <div className="storage-sense-bar">
                        <div
                          className={`storage-sense-bar-fill ${
                            clipsFull ? "is-full" : clipsWarn ? "is-warn" : ""
                          }`}
                          style={{ width: `${clipsPct.toFixed(1)}%` }}
                        />
                      </div>
                    </div>
                    <div className="duration-slider-control">
                      <div className="custom-select-control">
                        <div className="duration-slider-pill">
                          <input
                            type="range"
                            min={1}
                            max={250}
                            step={1}
                            value={storageSenseClipsMaxGb}
                            disabled={!storageSenseClipsEnabled}
                            className="duration-slider"
                            onChange={(e) =>
                              onChangeStorageSense(
                                storageSenseClipsEnabled,
                                Number(e.target.value),
                                storageSenseScreenshotsEnabled,
                                storageSenseScreenshotsMaxMb
                              )
                            }
                          />
                          <span className="duration-slider-value">
                            {storageSenseClipsMaxGb} GB
                          </span>
                        </div>
                      </div>
                    </div>
                  </div>
                </div>

                <div className="storage-sense-block">
                  <div className="storage-sense-header">
                    <div>
                      <div className="keybind-name">Screenshots Storage Sense</div>
                      <div className="keybind-desc">
                        Warn and prevent saving new screenshots once screenshots storage hits the cap
                      </div>
                    </div>
                    <button
                      type="button"
                      role="switch"
                      aria-checked={storageSenseScreenshotsEnabled}
                      className={`toggle-switch ${storageSenseScreenshotsEnabled ? "is-on" : ""}`}
                      onClick={() =>
                        onChangeStorageSense(
                          storageSenseClipsEnabled,
                          storageSenseClipsMaxGb,
                          !storageSenseScreenshotsEnabled,
                          storageSenseScreenshotsMaxMb
                        )
                      }
                    >
                      <span className="toggle-thumb" />
                    </button>
                  </div>
                  <div
                    className={`storage-sense-slider-row ${
                      !storageSenseScreenshotsEnabled ? "is-disabled" : ""
                    }`}
                  >
                    <div className="storage-sense-meter">
                      <div
                        className={`storage-sense-meter-labels ${
                          shotsFull ? "is-full" : shotsWarn ? "is-warn" : ""
                        }`}
                      >
                        <span>
                          Used: <strong>{formatUsed(storageSenseScreenshotsUsedBytes)}</strong> /{" "}
                          {formatMbLimit(storageSenseScreenshotsMaxMb)}
                        </span>
                        {shotsFull && <strong>Limit reached</strong>}
                      </div>
                      <div className="storage-sense-bar">
                        <div
                          className={`storage-sense-bar-fill ${
                            shotsFull ? "is-full" : shotsWarn ? "is-warn" : ""
                          }`}
                          style={{ width: `${shotsPct.toFixed(1)}%` }}
                        />
                      </div>
                    </div>
                    <div className="duration-slider-control">
                      <div className="custom-select-control">
                        <div className="duration-slider-pill">
                          <input
                            type="range"
                            min={100}
                            max={10000}
                            step={100}
                            value={storageSenseScreenshotsMaxMb}
                            disabled={!storageSenseScreenshotsEnabled}
                            className="duration-slider"
                            onChange={(e) =>
                              onChangeStorageSense(
                                storageSenseClipsEnabled,
                                storageSenseClipsMaxGb,
                                storageSenseScreenshotsEnabled,
                                Number(e.target.value)
                              )
                            }
                          />
                          <span className="duration-slider-value">
                            {formatMbLimit(storageSenseScreenshotsMaxMb)}
                          </span>
                        </div>
                      </div>
                    </div>
                  </div>
                </div>
              </>
            );
          })()}
        </div>
      </section>
          )}

          {activeCategory === "screenshots" && (
      <section className="settings-card">
        <div className="settings-card-title">
          <Camera size={15} />
          <span>Screenshots</span>
        </div>
        <div className="keybinds-list">
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Copy to Clipboard</div>
              <div className="keybind-desc">
                Automatically copy captured screenshots to your clipboard
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={screenshotCopyToClipboard}
              className={`toggle-switch ${screenshotCopyToClipboard ? "is-on" : ""}`}
              onClick={() =>
                onChangeScreenshotSettings(
                  !screenshotCopyToClipboard,
                  screenshotSaveToStorage,
                  screenshotShowPreview,
                  screenshotQuality,
                  screenshotHighlightStyle
                )
              }
            >
              <span className="toggle-thumb" />
            </button>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Save to Storage</div>
              <div className="keybind-desc">
                Save captured screenshots as PNG files in your screenshots folder
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={screenshotSaveToStorage}
              className={`toggle-switch ${screenshotSaveToStorage ? "is-on" : ""}`}
              onClick={() =>
                onChangeScreenshotSettings(
                  screenshotCopyToClipboard,
                  !screenshotSaveToStorage,
                  screenshotShowPreview,
                  screenshotQuality,
                  screenshotHighlightStyle
                )
              }
            >
              <span className="toggle-thumb" />
            </button>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Show Screenshot Preview After Save</div>
              <div className="keybind-desc">
                Display a small preview of the saved screenshot at the bottom of the overlay notification
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={screenshotShowPreview}
              className={`toggle-switch ${screenshotShowPreview ? "is-on" : ""}`}
              onClick={() =>
                onChangeScreenshotSettings(
                  screenshotCopyToClipboard,
                  screenshotSaveToStorage,
                  !screenshotShowPreview,
                  screenshotQuality,
                  screenshotHighlightStyle
                )
              }
            >
              <span className="toggle-thumb" />
            </button>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Screenshot Quality</div>
              <div className="keybind-desc">
                Choose between lossless PNG or smaller JPEG files when saving to storage
              </div>
            </div>
            <CustomSelect
              label=""
              value={screenshotQuality}
              options={screenshotQualityOptions}
              onChange={(val) =>
                onChangeScreenshotSettings(
                  screenshotCopyToClipboard,
                  screenshotSaveToStorage,
                  screenshotShowPreview,
                  val,
                  screenshotHighlightStyle
                )
              }
              disabled={!screenshotSaveToStorage}
            />
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Selection Box Style</div>
              <div className="keybind-desc">
                Customize the outline style of the screenshot drag highlighter
              </div>
            </div>
            <CustomSelect
              label=""
              value={screenshotHighlightStyle}
              options={highlightStyleOptions}
              onChange={(val) =>
                onChangeScreenshotSettings(
                  screenshotCopyToClipboard,
                  screenshotSaveToStorage,
                  screenshotShowPreview,
                  screenshotQuality,
                  val
                )
              }
            />
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Color Picker Copy Format</div>
              <div className="keybind-desc">
                Choose the format copied to your clipboard when picking a pixel color
              </div>
            </div>
            <CustomSelect
              label=""
              value={colorCopyFormat}
              options={colorFormatOptions}
              onChange={onChangeColorCopyFormat}
            />
          </div>
        </div>
      </section>
          )}

          {activeCategory === "keybinds" && (
      <section className="settings-card">
        <div className="settings-card-title">
          <Keyboard size={15} />
          <span>Global Keybinds</span>
          <span className="settings-lock-note">Click a keybind to change</span>
        </div>
        <div className="keybinds-list">
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Save Instant Replay</div>
              <div className="keybind-desc">Saves the last {formatBufferDuration(bufferSeconds)} when clipping is active</div>
            </div>
            <button
              type="button"
              className={`keybind-btn ${listeningFor === "clip" ? "is-listening" : ""}`}
              onClick={() => {
                setKeybindError(null);
                setListeningFor((v) => (v === "clip" ? null : "clip"));
              }}
            >
              {listeningFor === "clip" ? "Press keys..." : clipShortcut}
            </button>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Record (Start / Stop)</div>
              <div className="keybind-desc">Starts or stops full-screen capture on your primary monitor</div>
            </div>
            <button
              type="button"
              className={`keybind-btn ${listeningFor === "record" ? "is-listening" : ""}`}
              onClick={() => {
                setKeybindError(null);
                setListeningFor((v) => (v === "record" ? null : "record"));
              }}
            >
              {listeningFor === "record" ? "Press keys..." : recordShortcut}
            </button>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Take Screenshot</div>
              <div className="keybind-desc">Freezes the screen and lets you drag to capture a region</div>
            </div>
            <button
              type="button"
              className={`keybind-btn ${listeningFor === "screenshot" ? "is-listening" : ""}`}
              onClick={() => {
                setKeybindError(null);
                setListeningFor((v) => (v === "screenshot" ? null : "screenshot"));
              }}
            >
              {listeningFor === "screenshot" ? "Press keys..." : screenshotShortcut}
            </button>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Color Picker</div>
              <div className="keybind-desc">Freezes the screen with a magnifying glass to pick &amp; copy any color</div>
            </div>
            <button
              type="button"
              className={`keybind-btn ${listeningFor === "color_picker" ? "is-listening" : ""}`}
              onClick={() => {
                setKeybindError(null);
                setListeningFor((v) => (v === "color_picker" ? null : "color_picker"));
              }}
            >
              {listeningFor === "color_picker" ? "Press keys..." : colorPickerShortcut}
            </button>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Add Timeline Bookmark</div>
              <div className="keybind-desc">
                Drop a marker during recording or clipping to jump right to key moments in the editor
              </div>
            </div>
            <button
              type="button"
              className={`keybind-btn ${listeningFor === "bookmark" ? "is-listening" : ""}`}
              onClick={() => {
                setKeybindError(null);
                setListeningFor((v) => (v === "bookmark" ? null : "bookmark"));
              }}
            >
              {listeningFor === "bookmark" ? "Press keys..." : bookmarkShortcut}
            </button>
          </div>
        </div>
        {keybindError && <div className="error-inline">{keybindError}</div>}
      </section>
          )}

          {activeCategory === "appearance" && (
      <section className="settings-card">
        <div className="settings-card-title">
          <Palette size={15} />
          <span>Appearance &amp; Theme</span>
        </div>
        <div className="theme-grid">
          <button
            type="button"
            className={`theme-card ${theme === "wallpaper" ? "is-active" : ""}`}
            onClick={() => onChangeTheme("wallpaper")}
            data-tooltip="Match colors from your Windows desktop background"
            data-tooltip-variant="info"
          >
            <span
              className="theme-swatch"
              style={{ background: wallpaperSwatch?.bg ?? "#1c2331" }}
            >
              <span
                className="theme-swatch-dot"
                style={{ background: wallpaperSwatch?.accent ?? "#7aa2f7" }}
              />
            </span>
            <span>Match Desktop</span>
            {theme === "wallpaper" && <Check size={14} className="theme-card-check" />}
          </button>
          {THEME_OPTIONS.map((t) => {
            const active = theme === t.id;
            return (
              <button
                key={t.id}
                type="button"
                className={`theme-card ${active ? "is-active" : ""}`}
                onClick={() => onChangeTheme(t.id)}
              >
                <span className="theme-swatch" style={{ background: t.bg }}>
                  <span
                    className="theme-swatch-dot"
                    style={{ background: t.accent }}
                  />
                </span>
                <span>{t.name}</span>
                {active && <Check size={14} className="theme-card-check" />}
              </button>
            );
          })}
        </div>

        <div className="keybinds-list theme-custom-list">
          {theme === "wallpaper" && (
            <div className="keybind-row">
              <div>
                <div className="keybind-name">Match Desktop Background</div>
                <div className="keybind-desc">
                  Colors automatically adapt to your current Windows wallpaper (light or dark)
                </div>
              </div>
              <button
                type="button"
                className="btn btn-secondary btn-sm"
                disabled={rescanningWallpaper}
                onClick={async () => {
                  setRescanningWallpaper(true);
                  try {
                    await onRescanWallpaper();
                  } finally {
                    setRescanningWallpaper(false);
                  }
                }}
              >
                <RefreshCw size={12} className={rescanningWallpaper ? "spin" : ""} /> Rescan Wallpaper
              </button>
            </div>
          )}

          <div className="keybind-row">
            <div>
              <div className="keybind-name">UI Scale</div>
              <div className="keybind-desc">
                Resize interface text and controls (also adjustable with Ctrl+ / Ctrl-)
              </div>
            </div>
            <div className="sound-controls">
              {Math.round(uiZoom * 100) !== 120 && (
                <button
                  type="button"
                  className="btn btn-secondary btn-sm"
                  onClick={() => onChangeUiZoom(1.2)}
                >
                  Reset
                </button>
              )}
              <div className="duration-slider-control">
                <div className="custom-select-control">
                  <div className="duration-slider-pill">
                    <input
                      type="range"
                      min={75}
                      max={150}
                      step={5}
                      value={Math.round(uiZoom * 100)}
                      className="duration-slider"
                      onChange={(e) => onChangeUiZoom(Number(e.target.value) / 100)}
                    />
                    <span className="duration-slider-value">
                      {Math.round(uiZoom * 100)}%
                    </span>
                  </div>
                </div>
              </div>
            </div>
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name">Reduce Animations</div>
              <div className="keybind-desc">
                Disable UI transitions and motion effects for instant snapping
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={reducedMotion}
              className={`toggle-switch ${reducedMotion ? "is-on" : ""}`}
              onClick={() => onToggleReducedMotion(!reducedMotion)}
            >
              <span className="toggle-thumb" />
            </button>
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name">Collapse Sidebar</div>
              <div className="keybind-desc">
                Show a compact icon-only sidebar with hover tooltips
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={sidebarCollapsed}
              className={`toggle-switch ${sidebarCollapsed ? "is-on" : ""}`}
              onClick={() => onToggleSidebarCollapsed(!sidebarCollapsed)}
            >
              <span className="toggle-thumb" />
            </button>
          </div>
        </div>
      </section>
          )}

          {activeCategory === "notifications" && (
      <section className="settings-card">
        <div className="settings-card-title">
          <Bell size={15} />
          <span>Notifications</span>
        </div>
        <div className="keybinds-list">
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Screen Overlay Notifications</div>
              <div className="keybind-desc">
                Show a top-right overlay toast over everything when a clip is saved or recording starts/stops
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={notificationsEnabled}
              className={`toggle-switch ${notificationsEnabled ? "is-on" : ""}`}
              onClick={() => onToggleNotifications(!notificationsEnabled)}
            >
              <span className="toggle-thumb" />
            </button>
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name">Notification Duration</div>
              <div className="keybind-desc">
                How long both in-app and screen overlay notifications stay visible
              </div>
            </div>
            <CustomSelect
              label=""
              value={String(notificationDurationMs)}
              options={notificationDurationOptions}
              onChange={(val) => onChangeNotificationDuration(Number(val))}
            />
          </div>

          <div className="notif-types-drawer">
            <button
              type="button"
              className="notif-types-toggle"
              onClick={() => setNotifTypesOpen((v) => !v)}
              aria-expanded={notifTypesOpen}
            >
              <div>
                <div className="keybind-name">Notification Types</div>
                <div className="keybind-desc">
                  Choose which overlay and in-app notifications are shown
                </div>
              </div>
              <div className="notif-types-right">
                <span className="select-tag">
                  {Object.values(notificationFilters).filter(Boolean).length}/
                  {Object.values(notificationFilters).length} active
                </span>
                <ChevronDown
                  size={15}
                  className={`custom-select-chevron ${notifTypesOpen ? "is-open" : ""}`}
                />
              </div>
            </button>
            <div
              className={`advanced-collapse ${notifTypesOpen ? "is-open" : ""}`}
              aria-hidden={!notifTypesOpen}
            >
              <div className="advanced-collapse-inner">
                <div className="notif-types-list">
                  {(
                    [
                      {
                        key: "clip_saved",
                        label: "Clip Saved",
                        desc: "Notify when saving or finishing an instant replay clip",
                      },
                      {
                        key: "recording",
                        label: "Recording Start / Stop",
                        desc: "Notify when full-screen recording starts or stops",
                      },
                      {
                        key: "clipping_status",
                        label: "Clipping Start / Stop",
                        desc: "Notify when background clipping starts, stops, or restarts",
                      },
                      {
                        key: "screenshot",
                        label: "Screenshot Taken",
                        desc: "Notify when a screenshot is saved or copied to clipboard",
                      },
                      {
                        key: "color_picker",
                        label: "Color Picker",
                        desc: "Notify when a picked pixel color is copied",
                      },
                      {
                        key: "startup",
                        label: "Startup Minimized",
                        desc: "Notify when Moment launches minimized to the system tray",
                      },
                      {
                        key: "errors",
                        label: "Errors & Warnings",
                        desc: "Notify when a capture, shortcut, or save error occurs",
                      },
                    ] as const
                  ).map((item) => {
                    const enabled = notificationFilters[item.key];
                    return (
                      <div key={item.key} className="notif-type-row">
                        <div>
                          <div className="keybind-name">{item.label}</div>
                          <div className="keybind-desc">{item.desc}</div>
                        </div>
                        <button
                          type="button"
                          role="switch"
                          aria-checked={enabled}
                          className={`toggle-switch ${enabled ? "is-on" : ""}`}
                          onClick={() =>
                            onChangeNotificationFilters({
                              ...notificationFilters,
                              [item.key]: !enabled,
                            })
                          }
                        >
                          <span className="toggle-thumb" />
                        </button>
                      </div>
                    );
                  })}
                </div>
              </div>
            </div>
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name">Clip Sound</div>
              <div className="keybind-desc">
                Play a sound effect whenever a replay clip is saved
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={clipSoundEnabled}
              className={`toggle-switch ${clipSoundEnabled ? "is-on" : ""}`}
              onClick={() => onToggleClipSound(!clipSoundEnabled)}
            >
              <span className="toggle-thumb" />
            </button>
          </div>

          <div className="keybind-row">
            <div>
              <div className="keybind-name">Clip Sound Effect</div>
              <div className="keybind-desc">
                {clipSound === "custom" && customSoundPath
                  ? `Custom: ${customSoundPath.split(/[\\/]/).pop()}`
                  : "Choose which sound plays when a clip is saved"}
              </div>
            </div>
            <div className="sound-controls">
              <CustomSelect
                label=""
                value={clipSound}
                options={soundOptions}
                onChange={onChangeClipSound}
                disabled={!clipSoundEnabled}
                closeOnSelect={false}
              />
              {clipSound === "custom" && (
                <button
                  type="button"
                  className="btn btn-secondary btn-sm"
                  onClick={onPickCustomSound}
                  disabled={!clipSoundEnabled}
                  data-tooltip="Choose custom audio file"
                >
                  <FolderOpen size={13} /> Browse
                </button>
              )}
              <button
                type="button"
                className="btn btn-secondary btn-sm"
                disabled={!clipSoundEnabled}
                onClick={onPreviewClipSound}
                data-tooltip="Preview clip sound"
                data-tooltip-variant="accent"
              >
                <Volume2 size={13} />
              </button>
            </div>
          </div>
        </div>
      </section>
          )}

          {activeCategory === "startup" && (
      <section className="settings-card">
        <div className="settings-card-title">
          <Power size={15} />
          <span>Startup</span>
        </div>
        <div className="keybinds-list">
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Start with Windows</div>
              <div className="keybind-desc">
                Launch Moment automatically when you sign in to Windows
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={startWithWindows}
              className={`toggle-switch ${startWithWindows ? "is-on" : ""}`}
              onClick={() =>
                onChangeStartup(!startWithWindows, startMinimized, minimizeToTrayOnExit)
              }
            >
              <span className="toggle-thumb" />
            </button>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Start Minimized to Tray</div>
              <div className="keybind-desc">
                Start hidden in the system tray with clipping running in the background
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={startMinimized}
              className={`toggle-switch ${startMinimized ? "is-on" : ""}`}
              onClick={() =>
                onChangeStartup(startWithWindows, !startMinimized, minimizeToTrayOnExit)
              }
            >
              <span className="toggle-thumb" />
            </button>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Minimize to Tray on Exit</div>
              <div className="keybind-desc">
                Hide Moment to the system tray when closing the window so clipping stays active
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={minimizeToTrayOnExit}
              className={`toggle-switch ${minimizeToTrayOnExit ? "is-on" : ""}`}
              onClick={() =>
                onChangeStartup(startWithWindows, startMinimized, !minimizeToTrayOnExit)
              }
            >
              <span className="toggle-thumb" />
            </button>
          </div>
        </div>
      </section>
          )}

          {activeCategory === "advanced" && (
            <>
      <section className="settings-card advanced-card" ref={advancedCardRef}>
        <button
          type="button"
          className="advanced-toggle-btn"
          onClick={() => {
            const next = !advancedOpen;
            setAdvancedOpen(next);
            if (next) {
              setTimeout(() => {
                advancedCardRef.current?.scrollIntoView({
                  behavior: "smooth",
                  block: "center",
                });
              }, 200);
            }
          }}
          aria-expanded={advancedOpen}
        >
          <span className="settings-card-title" style={{ margin: 0 }}>
            <ShieldCheck size={15} />
            <span>Advanced Settings</span>
            {report && !report.all_required_ready && (
              <span
                className="nav-dot"
                data-tooltip="Setup attention needed"
                data-tooltip-variant="danger"
              />
            )}
          </span>
          <ChevronDown
            size={15}
            className={`custom-select-chevron ${advancedOpen ? "is-open" : ""}`}
          />
        </button>
        <div
          className={`advanced-collapse ${advancedOpen ? "is-open" : ""}`}
          aria-hidden={!advancedOpen}
        >
          <div className="advanced-collapse-inner">
            <div className="advanced-content">
              <div className="keybinds-list" style={{ marginBottom: 14 }}>
                <div className="keybind-row">
                  <div>
                    <div className="keybind-name">Restart Recorder</div>
                    <div className="keybind-desc">
                      Stop and re-initialize the capture engine with your current settings
                    </div>
                  </div>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    disabled={restartingRecorder}
                    onClick={async () => {
                      setRestartingRecorder(true);
                      try {
                        await onRestartRecorder();
                      } finally {
                        setRestartingRecorder(false);
                      }
                    }}
                  >
                    <RefreshCw size={13} className={restartingRecorder ? "spin" : ""} />{" "}
                    {restartingRecorder ? "Restarting..." : "Restart Recorder"}
                  </button>
                </div>
              </div>
              <SetupScreen
                report={report}
                checking={checking}
                downloading={downloading}
                downloadProgress={downloadProgress}
                installError={installError}
                onRecheck={onRecheck}
                onDownloadFfmpeg={onDownloadFfmpeg}
                onUninstallDependencies={onUninstallDependencies}
                onSetCustomDir={onSetCustomDir}
                onChangeClipsDir={onChangeClipsDir}
                onContinue={onContinue}
                isModalOrTab
              />
            </div>
          </div>
        </div>
      </section>

      <section className="settings-card">
        <div className="settings-card-title">
          <RotateCcw size={15} />
          <span>Setup &amp; Reset</span>
        </div>
        <div className="keybinds-list">
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Show Setup</div>
              <div className="keybind-desc">
                Open the initial setup &amp; dependency check screen
              </div>
            </div>
            <button
              type="button"
              className="btn btn-secondary btn-sm"
              onClick={onShowSetup}
            >
              <ShieldCheck size={13} /> Show Setup
            </button>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Factory Reset Settings</div>
              <div className="keybind-desc">
                Restore capture quality, audio tracks, keybinds, notifications, sounds, and startup options to defaults (your clips are kept)
              </div>
            </div>
            <div className="sound-controls">
              {confirmReset ? (
                <>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    disabled={resetting}
                    onClick={() => setConfirmReset(false)}
                  >
                    Cancel
                  </button>
                  <button
                    type="button"
                    className="btn btn-danger btn-sm"
                    disabled={isRecording || resetting}
                    onClick={async () => {
                      setResetting(true);
                      try {
                        await onResetSettings();
                      } finally {
                        setResetting(false);
                        setConfirmReset(false);
                      }
                    }}
                  >
                    {resetting ? "Resetting..." : "Confirm Reset"}
                  </button>
                </>
              ) : (
                <button
                  type="button"
                  className="btn btn-danger btn-sm"
                  disabled={isRecording}
                  onClick={() => setConfirmReset(true)}
                >
                  <RotateCcw size={13} /> Reset to Defaults
                </button>
              )}
            </div>
          </div>
        </div>
      </section>
            </>
          )}

          {activeCategory === "privacy" && (
      <section className="settings-card">
        <div className="settings-card-title">
          <ShieldCheck size={15} />
          <span>Privacy &amp; Telemetry</span>
        </div>
        <div className="keybinds-list">
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Error Telemetry</div>
              <div className="keybind-desc">
                Send minimal anonymous error reports to help fix bugs and crashes
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={telemetryEnabled}
              className={`toggle-switch ${telemetryEnabled ? "is-on" : ""}`}
              onClick={() => onToggleTelemetry(!telemetryEnabled)}
            >
              <span className="toggle-thumb" />
            </button>
          </div>
        </div>
        <div className="telemetry-info-box">
          <div className="telemetry-info-title">What is collected?</div>
          <p className="telemetry-info-note">
            Only these 3 fields are ever included when telemetry is enabled:
          </p>
          <ul className="telemetry-fields-list">
            <li>
              <code>build_version</code> — App version and build profile (e.g.{" "}
              {appInfo ? `v${appInfo.version} ${appInfo.build_profile}` : "v1.0.5"})
            </li>
            <li>
              <code>error_origin</code> — The feature or module where an error occurred
            </li>
            <li>
              <code>error</code> — The error message text
            </li>
          </ul>
          <p className="telemetry-info-footnote">
            No clips, screenshots, file paths, audio, IP addresses, or personal data are ever collected.
          </p>
        </div>
      </section>
          )}

          {activeCategory === "about" && (
      <section className="settings-card">
        <div className="settings-card-title">
          <Info size={15} />
          <span>About &amp; Updates</span>
        </div>
        <div className="keybinds-list">
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Automatic Update Checks</div>
              <div className="keybind-desc">
                Automatically check for new Moment updates when the app starts
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={autoCheckUpdates}
              className={`toggle-switch ${autoCheckUpdates ? "is-on" : ""}`}
              onClick={() => onToggleAutoCheckUpdates(!autoCheckUpdates)}
            >
              <span className="toggle-thumb" />
            </button>
          </div>
          <div className="keybind-row">
            <div>
              <div className="keybind-name">
                {appInfo ? `${appInfo.name} v${appInfo.version}` : "Moment"}
              </div>
              <div className="keybind-desc">
                {appInfo
                  ? `${appInfo.build_profile} build • ${appInfo.target_os} (${appInfo.target_arch})${
                      appInfo.github_repo ? ` • ${appInfo.github_repo}` : ""
                    }`
                  : "Loading build information..."}
              </div>
              {updateResult && (
                <div
                  className="keybind-desc"
                  style={{
                    marginTop: 4,
                    color:
                      updateResult.status === "error"
                        ? "#fca5a5"
                        : updateResult.status === "update_available"
                        ? "var(--accent)"
                        : "var(--text)",
                  }}
                >
                  {updateResult.message}
                </div>
              )}
            </div>
            <div className="sound-controls">
              {updateResult?.status === "update_available" && updateResult.downloadUrl && (
                <button
                  type="button"
                  className="btn btn-accent btn-sm"
                  disabled={installingUpdate}
                  onClick={handleInstallUpdate}
                >
                  <Download size={13} />{" "}
                  {installingUpdate ? "Updating..." : "Install Update"}
                </button>
              )}
              {appInfo?.build_profile === "Debug" && (
                <button
                  type="button"
                  className="btn btn-secondary btn-sm"
                  disabled={checkingUpdates || installingUpdate}
                  onClick={handleSimulateUpdate}
                  data-tooltip="Debug only: simulate finding and installing an update"
                  data-tooltip-variant="info"
                >
                  Simulate Update
                </button>
              )}
              <button
                type="button"
                className="btn btn-secondary btn-sm"
                disabled={checkingUpdates || installingUpdate}
                onClick={handleCheckForUpdates}
              >
                <RefreshCw size={13} className={checkingUpdates ? "spin" : ""} />{" "}
                {checkingUpdates ? "Checking..." : "Check for Updates"}
              </button>
            </div>
          </div>
          {(() => {
            const repoBase = `https://github.com/${appInfo?.github_repo || "vendorlang/Moment"}`;
            const openGitHub = (url: string) => {
              invoke("open_external_url", { url }).catch(() => {});
            };
            return (
              <div className="keybind-row about-links-keybind-row">
                <div>
                  <div className="keybind-name">GitHub &amp; Feedback</div>
                  <div className="keybind-desc">
                    Report bugs, request features, view release notes, or star Moment on GitHub
                  </div>
                </div>
                <div className="about-links-actions">
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    onClick={() => openGitHub(`${repoBase}/issues`)}
                  >
                    <Bug size={13} /> Report Bug
                  </button>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    onClick={() => openGitHub(`${repoBase}/issues/new`)}
                  >
                    <Lightbulb size={13} /> Request Feature
                  </button>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    onClick={() => openGitHub(`${repoBase}/releases`)}
                  >
                    <Tag size={13} /> Releases
                  </button>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    onClick={() => openGitHub(repoBase)}
                  >
                    <Star size={13} /> Star on GitHub <ExternalLink size={11} />
                  </button>
                </div>
              </div>
            );
          })()}
          <div className="keybind-row">
            <div>
              <div className="keybind-name">Uninstall Moment</div>
              <div className="keybind-desc">
                Remove Moment from your computer (your saved clips and screenshots are kept)
              </div>
              {uninstallError && (
                <div className="keybind-desc" style={{ marginTop: 4, color: "#fca5a5" }}>
                  {uninstallError}
                </div>
              )}
            </div>
            <div className="sound-controls">
              {confirmUninstall ? (
                <>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    disabled={uninstalling}
                    onClick={() => {
                      setConfirmUninstall(false);
                      setUninstallError(null);
                    }}
                  >
                    Cancel
                  </button>
                  <button
                    type="button"
                    className="btn btn-danger btn-sm"
                    disabled={uninstalling}
                    onClick={async () => {
                      setUninstalling(true);
                      setUninstallError(null);
                      try {
                        await invoke("uninstall_app");
                      } catch (err) {
                        setUninstallError(String(err));
                        setUninstalling(false);
                        setConfirmUninstall(false);
                      }
                    }}
                  >
                    {uninstalling ? "Uninstalling..." : "Confirm Uninstall"}
                  </button>
                </>
              ) : (
                <button
                  type="button"
                  className="btn btn-danger btn-sm"
                  disabled={uninstalling || installingUpdate}
                  onClick={() => {
                    setUninstallError(null);
                    setConfirmUninstall(true);
                  }}
                >
                  <Trash2 size={13} /> Uninstall
                </button>
              )}
            </div>
          </div>
        </div>
      </section>
          )}

          </div>
        </div>

        {hasUnsavedCaptureChanges && (
          <div
            className={`unsaved-settings-bar ${shakingUnsaved ? "is-shaking" : ""}`}
            role="region"
            aria-label="Unsaved capture settings"
          >
            <div className="unsaved-settings-text">
              <strong>Unsaved capture changes</strong>
              <span>Save to apply your new video &amp; audio settings and restart the recorder.</span>
            </div>
            <div className="unsaved-settings-actions">
              <button
                type="button"
                className="btn btn-secondary btn-sm"
                disabled={savingCaptureChanges}
                onClick={onCancelCaptureChanges}
              >
                Cancel
              </button>
              <button
                type="button"
                className="btn btn-accent btn-sm"
                disabled={savingCaptureChanges}
                onClick={onSaveCaptureChanges}
              >
                <Check size={13} /> {savingCaptureChanges ? "Saving..." : "Save Changes"}
              </button>
            </div>
          </div>
        )}
      </div>

      {tokenMenuState && (
        <div
          ref={tokenMenuRef}
          key={tokenMenuState.key}
          className={`context-menu token-context-menu ${tokenMenuState.closing ? "is-closing" : ""}`}
          style={{ left: tokenMenuState.value.x, top: tokenMenuState.value.y }}
          onClick={(e) => e.stopPropagation()}
          onContextMenu={(e) => {
            e.preventDefault();
            e.stopPropagation();
          }}
        >
          <div className="token-menu-header">Insert Variable</div>
          {NAME_TOKENS.map((item) => (
            <button
              key={item.token}
              type="button"
              className="context-item"
              onClick={() => insertToken(item.token)}
            >
              <code className="token-code">{item.token}</code>
              <span className="token-desc">{item.desc}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
});
