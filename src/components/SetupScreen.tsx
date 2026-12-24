import { useState } from "react";
import {
  Check,
  Minus,
  RefreshCw,
  Download,
  Loader2,
  FolderOpen,
  ArrowRight,
  Cpu,
  Film,
  Volume2,
  HardDrive,
  Trash2,
  ShieldCheck,
  Sliders,
  Power,
  RotateCcw,
} from "lucide-react";
import type { DependencyCheck, EnvironmentReport } from "../types";

export interface FfmpegDownloadProgress {
  stage: string;
  percent: number | null;
  detail: string;
}

export interface QuickSetupSelection {
  fps: number;
  resolution: string;
  bufferSeconds: number;
  startWithWindows: boolean;
}

interface SetupScreenProps {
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
  onContinue: (quickSetup?: QuickSetupSelection) => void;
  initialFps?: number;
  initialResolution?: string;
  initialBufferSeconds?: number;
  initialStartWithWindows?: boolean;
  clipShortcut?: string;
  isModalOrTab?: boolean;
}

function formatSizeMb(bytes?: number | null): string | null {
  if (!bytes || bytes <= 0) return null;
  return `${(bytes / (1024 * 1024)).toFixed(0)} MB`;
}

function StatusTag({ check }: { check: DependencyCheck }) {
  if (check.status === "ready") {
    return (
      <span className="status-tag tag-ready">
        <Check size={12} strokeWidth={2.5} /> Ready
      </span>
    );
  }
  if (check.status === "warning") {
    return (
      <span className="status-tag tag-optional">
        <Minus size={12} /> Optional
      </span>
    );
  }
  return <span className="status-tag tag-missing">Missing</span>;
}

const CAPTURE_PRESETS: { id: string; label: string; sub: string; fps: number; resolution: string }[] = [
  { id: "1080p60", label: "1080p • 60 FPS", sub: "Balanced", fps: 60, resolution: "1080" },
  { id: "native60", label: "Native • 60 FPS", sub: "Crisp", fps: 60, resolution: "" },
  { id: "native120", label: "Native • 120 FPS", sub: "Ultra Smooth", fps: 120, resolution: "" },
];

const BUFFER_OPTIONS = [30, 60, 90, 120] as const;

export function SetupScreen({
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
  onContinue,
  initialFps = 60,
  initialResolution = "",
  initialBufferSeconds = 30,
  initialStartWithWindows = true,
  clipShortcut = "F9",
  isModalOrTab = false,
}: SetupScreenProps) {
  const [customPath, setCustomPath] = useState(report?.custom_ffmpeg_dir ?? "");
  const [showCustomPath, setShowCustomPath] = useState(false);
  const [savingPath, setSavingPath] = useState(false);
  const [confirmUninstall, setConfirmUninstall] = useState(false);
  const [finishing, setFinishing] = useState(false);

  // Fullscreen onboarding quick-setup state
  const [setupFps, setSetupFps] = useState<number>(initialFps || 60);
  const [setupRes, setSetupRes] = useState<string>(initialResolution ?? "");
  const [setupBuffer, setSetupBuffer] = useState<number>(initialBufferSeconds || 30);
  const [setupAutostart, setSetupAutostart] = useState<boolean>(initialStartWithWindows);

  const ffmpegCheck = report?.checks.find((c) => c.id === "ffmpeg") ?? null;
  const ffprobeCheck = report?.checks.find((c) => c.id === "ffprobe") ?? null;
  const gpuCheck = report?.checks.find((c) => c.id === "encoder") ?? null;
  const audioCheck = report?.checks.find((c) => c.id === "audio") ?? null;
  const storageCheck = report?.checks.find((c) => c.id === "storage") ?? null;

  const engineReady =
    ffmpegCheck?.status === "ready" && ffprobeCheck?.status === "ready";
  const hasLocalDeps = Boolean(report?.ffmpeg_path || report?.ffprobe_path);
  const engineSize = formatSizeMb(report?.ffmpeg_size_bytes);
  const engineVerShort = ffmpegCheck?.summary
    ? ffmpegCheck.summary.split("Copyright")[0].trim()
    : null;

  const activePresetId =
    setupFps >= 120 && setupRes === ""
      ? "native120"
      : setupRes === "1080" && setupFps === 60
      ? "1080p60"
      : "native60";

  const handleApplyPath = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingPath(true);
    try {
      await onSetCustomDir(customPath);
    } finally {
      setSavingPath(false);
    }
  };

  const handleFinish = async () => {
    if (finishing) return;
    setFinishing(true);
    try {
      if (isModalOrTab) {
        onContinue();
      } else {
        await onContinue({
          fps: setupFps,
          resolution: setupRes,
          bufferSeconds: setupBuffer,
          startWithWindows: setupAutostart,
        });
      }
    } finally {
      setFinishing(false);
    }
  };

  const pct =
    downloadProgress && typeof downloadProgress.percent === "number"
      ? Math.max(0, Math.min(100, downloadProgress.percent))
      : null;

  return (
    <div className={`setup-container ${isModalOrTab ? "setup-embedded" : "setup-fullscreen"}`}>
      <div className="setup-card">
        <header className="setup-header">
          <div className="setup-header-left">
            {!isModalOrTab && (
              <div className="setup-icon-badge">
                <img
                  src="/app-icon.png"
                  alt="Moment"
                  className="brand-icon-img"
                  draggable={false}
                />
              </div>
            )}
            <div>
              <div className="setup-eyebrow">
                {isModalOrTab ? "DIAGNOSTICS & ENGINE" : "MOMENT • FIRST-TIME SETUP"}
              </div>
              <h1>{isModalOrTab ? "System & Clip Engine" : "Set up Moment"}</h1>
              <p className="setup-subtitle">
                {isModalOrTab
                  ? "Manage Moment's dedicated FFmpeg engine and inspect capture hardware."
                  : "Install Moment's dedicated clip engine and choose your default capture settings."}
              </p>
            </div>
          </div>

          <div className="setup-header-actions">
            <button
              type="button"
              className="btn btn-secondary btn-sm"
              onClick={onRecheck}
              disabled={checking || downloading}
            >
              <RefreshCw size={13} className={checking ? "spin" : ""} />
              {checking ? "Scanning..." : "Re-check"}
            </button>
          </div>
        </header>

        {/* Dedicated App-Only FFmpeg Engine Card */}
        <section className="setup-engine-card">
          <div className="setup-engine-top">
            <div className="check-icon setup-engine-icon">
              <Film size={16} />
            </div>
            <div className="check-body">
              <div className="check-title-row">
                <span className="check-name">
                  Dedicated FFmpeg Engine
                  <span className="setup-pill-subtle">App-Only</span>
                </span>
              </div>
              <div className="check-summary">
                {engineReady
                  ? `${engineVerShort || "FFmpeg & FFprobe ready"}${engineSize ? ` • ${engineSize}` : ""}`
                  : "Downloads a verified FFmpeg + FFprobe build used solely by Moment."}
              </div>
              <div
                className="check-path"
                data-tooltip={report?.ffmpeg_path || report?.app_bin_dir || ""}
                data-tooltip-variant="info"
              >
                {report?.ffmpeg_path
                  ? report.ffmpeg_path
                  : report?.app_bin_dir
                  ? `Private folder: ${report.app_bin_dir}`
                  : "Checking local engine..."}
              </div>
            </div>

            <div className="setup-engine-actions">
              {!engineReady ? (
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  onClick={onDownloadFfmpeg}
                  disabled={downloading || checking}
                >
                  {downloading ? (
                    <Loader2 size={13} className="spin" />
                  ) : (
                    <Download size={13} />
                  )}
                  {downloading ? "Installing..." : "Install Engine"}
                </button>
              ) : (
                <>
                  <span className="status-tag tag-ready">
                    <ShieldCheck size={12} />
                    {report?.ffmpeg_managed ? "Private" : "Custom"}
                  </span>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    onClick={onDownloadFfmpeg}
                    disabled={downloading || checking}
                    data-tooltip="Re-download & verify Moment's private FFmpeg build"
                    data-tooltip-variant="compact"
                  >
                    <RotateCcw size={12} />
                    Reinstall
                  </button>
                </>
              )}
              {hasLocalDeps && !downloading && (
                confirmUninstall ? (
                  <>
                    <button
                      type="button"
                      className="btn btn-secondary btn-sm"
                      onClick={() => setConfirmUninstall(false)}
                    >
                      Cancel
                    </button>
                    <button
                      type="button"
                      className="btn btn-danger btn-sm"
                      onClick={async () => {
                        setConfirmUninstall(false);
                        await onUninstallDependencies();
                      }}
                    >
                      Confirm
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    className="btn btn-ghost btn-sm setup-remove-btn"
                    disabled={checking || downloading}
                    onClick={() => setConfirmUninstall(true)}
                    data-tooltip="Remove Moment's local FFmpeg binaries"
                    data-tooltip-variant="danger"
                  >
                    <Trash2 size={13} />
                  </button>
                )
              )}
            </div>
          </div>

          {downloading && (
            <div className="setup-dl-progress">
              <div className="setup-dl-meta">
                <span>
                  {downloadProgress?.stage === "extracting"
                    ? "Verifying SHA-256 & extracting..."
                    : downloadProgress?.detail || "Connecting to gyan.dev..."}
                </span>
                <span className="setup-dl-pct">
                  {pct !== null ? `${pct}%` : "..."}
                </span>
              </div>
              <div className="setup-dl-track">
                <div
                  className={`setup-dl-fill ${pct === null ? "is-indeterminate" : ""}`}
                  style={pct !== null ? { width: `${pct}%` } : undefined}
                />
              </div>
            </div>
          )}

          <div className="setup-engine-foot">
            <span className="setup-engine-note">
              Isolated inside Moment&apos;s app data — never modifies your system PATH or conflicts with other installs.
            </span>
            <button
              type="button"
              className="link-btn"
              onClick={() => setShowCustomPath((v) => !v)}
            >
              {showCustomPath ? "Hide custom folder" : "Use custom folder"}
            </button>
          </div>

          {showCustomPath && (
            <form className="custom-path-form" autoComplete="off" onSubmit={handleApplyPath}>
              <input
                type="text"
                autoComplete="off"
                spellCheck={false}
                value={customPath}
                onChange={(e) => setCustomPath(e.target.value)}
                placeholder="C:\path\to\ffmpeg\bin (leave empty for Moment's private build)"
                aria-label="Custom FFmpeg directory"
              />
              <button
                type="submit"
                className="btn btn-secondary btn-sm"
                disabled={savingPath || checking}
              >
                {savingPath ? "Checking..." : "Apply"}
              </button>
            </form>
          )}
        </section>

        {/* System Readiness Surface */}
        <section className="checks-surface">
          {!report ? (
            <div className="loading-state">
              <RefreshCw size={16} className="spin" />
              <span>Scanning GPU, audio, and storage...</span>
            </div>
          ) : (
            [
              { check: gpuCheck, icon: <Cpu size={15} />, isStorage: false },
              { check: audioCheck, icon: <Volume2 size={15} />, isStorage: false },
              { check: storageCheck, icon: <HardDrive size={15} />, isStorage: true },
            ].map(({ check, icon, isStorage }) =>
              check ? (
                <div key={check.id} className="check-row">
                  <div className="check-icon">{icon}</div>
                  <div className="check-body">
                    <div className="check-title-row">
                      <span className="check-name">{check.name}</span>
                    </div>
                    <div className="check-summary">{check.summary}</div>
                    {check.path ? (
                      <div
                        className="check-path"
                        data-tooltip={check.path}
                        data-tooltip-variant="info"
                      >
                        {check.path}
                      </div>
                    ) : (
                      <div className="check-detail">{check.detail}</div>
                    )}
                  </div>
                  <div className="check-actions">
                    {isStorage && (
                      <button
                        type="button"
                        className="btn btn-secondary btn-sm"
                        onClick={onChangeClipsDir}
                        disabled={checking || downloading}
                      >
                        <FolderOpen size={13} />
                        Change
                      </button>
                    )}
                    <StatusTag check={check} />
                  </div>
                </div>
              ) : null
            )
          )}
        </section>

        {/* Quick Capture Preferences (Fullscreen Setup Only) */}
        {!isModalOrTab && (
          <section className="setup-prefs-card">
            <div className="setup-prefs-header">
              <Sliders size={14} />
              <span>Quick Capture Setup</span>
              <span className="setup-hotkey-badge">Clip Key: {clipShortcut}</span>
            </div>

            <div className="setup-prefs-grid">
              <div className="setup-pref-group">
                <label className="setup-pref-label">Video Quality &amp; FPS</label>
                <div className="setup-seg-row">
                  {CAPTURE_PRESETS.map((p) => (
                    <button
                      key={p.id}
                      type="button"
                      className={`setup-seg-btn ${activePresetId === p.id ? "is-active" : ""}`}
                      onClick={() => {
                        setSetupFps(p.fps);
                        setSetupRes(p.resolution);
                      }}
                    >
                      <span className="setup-seg-title">{p.label}</span>
                      <span className="setup-seg-sub">{p.sub}</span>
                    </button>
                  ))}
                </div>
              </div>

              <div className="setup-pref-group">
                <label className="setup-pref-label">Instant Replay Buffer</label>
                <div className="setup-pill-row">
                  {BUFFER_OPTIONS.map((sec) => (
                    <button
                      key={sec}
                      type="button"
                      className={`setup-buf-btn ${setupBuffer === sec ? "is-active" : ""}`}
                      onClick={() => setSetupBuffer(sec)}
                    >
                      {sec}s
                    </button>
                  ))}
                </div>
              </div>
            </div>

            <label className="setup-toggle-row">
              <div className="setup-toggle-left">
                <Power size={14} />
                <div>
                  <div className="setup-toggle-title">Launch Moment when Windows starts</div>
                  <div className="setup-toggle-sub">
                    Starts silently in the system tray so instant replay is always ready
                  </div>
                </div>
              </div>
              <input
                type="checkbox"
                className="setup-switch-input"
                checked={setupAutostart}
                onChange={(e) => setSetupAutostart(e.target.checked)}
              />
              <span className={`setup-switch ${setupAutostart ? "is-on" : ""}`} />
            </label>
          </section>
        )}

        {installError && <div className="error-inline">{installError}</div>}

        {!isModalOrTab && (
          <footer className="setup-footer">
            <span className="footer-hint">
              {report?.all_required_ready
                ? "Everything is verified and ready for instant replay."
                : "Install the dedicated FFmpeg engine to enable saving & editing clips."}
            </span>
            <div className="footer-buttons">
              {!report?.all_required_ready && (
                <button
                  type="button"
                  className="btn btn-ghost"
                  onClick={handleFinish}
                  disabled={checking || downloading || finishing}
                >
                  Skip for now
                </button>
              )}
              <button
                type="button"
                className="btn btn-primary"
                onClick={handleFinish}
                disabled={!report?.all_required_ready || checking || downloading || finishing}
              >
                {finishing ? (
                  <>
                    <Loader2 size={14} className="spin" />
                    Starting...
                  </>
                ) : (
                  <>
                    Start Clipping <ArrowRight size={14} />
                  </>
                )}
              </button>
            </div>
          </footer>
        )}
      </div>
    </div>
  );
}
