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
  Terminal,
  Trash2,
} from "lucide-react";
import type { DependencyCheck, EnvironmentReport } from "../types";
import { MeshGradient } from "./MeshGradient";

interface SetupScreenProps {
  report: EnvironmentReport | null;
  checking: boolean;
  downloading: boolean;
  installError: string | null;
  onRecheck: () => void;
  onDownloadFfmpeg: () => void;
  onUninstallDependencies: () => Promise<void>;
  onSetCustomDir: (dir: string) => Promise<void>;
  onChangeClipsDir: () => Promise<void>;
  onContinue: () => void;
  isModalOrTab?: boolean;
}

function getCheckIcon(id: string) {
  switch (id) {
    case "ffmpeg":
      return <Film size={16} />;
    case "ffprobe":
      return <Terminal size={16} />;
    case "encoder":
      return <Cpu size={16} />;
    case "audio":
      return <Volume2 size={16} />;
    case "storage":
      return <HardDrive size={16} />;
    default:
      return <Terminal size={16} />;
  }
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

export function SetupScreen({
  report,
  checking,
  downloading,
  installError,
  onRecheck,
  onDownloadFfmpeg,
  onUninstallDependencies,
  onSetCustomDir,
  onChangeClipsDir,
  onContinue,
  isModalOrTab = false,
}: SetupScreenProps) {
  const [customPath, setCustomPath] = useState(report?.custom_ffmpeg_dir ?? "");
  const [showCustomPath, setShowCustomPath] = useState(false);
  const [savingPath, setSavingPath] = useState(false);
  const [confirmUninstall, setConfirmUninstall] = useState(false);

  const hasLocalDeps = Boolean(report?.ffmpeg_path || report?.ffprobe_path);

  const ffmpegMissing =
    report?.checks.some(
      (c) => (c.id === "ffmpeg" || c.id === "ffprobe") && c.status === "missing"
    ) ?? false;

  const handleApplyPath = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingPath(true);
    try {
      await onSetCustomDir(customPath);
    } finally {
      setSavingPath(false);
    }
  };

  return (
    <div className={`setup-container ${isModalOrTab ? "setup-embedded" : "setup-fullscreen"}`}>
      {!isModalOrTab && <MeshGradient />}
      <div className="setup-card">
        <header className="setup-header">
          <div>
            {!isModalOrTab ? (
              <div className="setup-brand-pill">
                <span className="setup-brand-mark">
                  <img
                    src="/app-icon.png"
                    alt="Moment"
                    className="brand-icon-img"
                    draggable={false}
                  />
                </span>
                <span>MOMENT / SETUP</span>
              </div>
            ) : (
              <div className="setup-eyebrow">MOMENT / SETUP</div>
            )}
            <h1>{isModalOrTab ? "System Check" : "Welcome to Moment"}</h1>
            <p className="setup-subtitle">
              {isModalOrTab
                ? "Verifying local capture dependencies before you start clipping."
                : "Let's verify your GPU, audio devices, and clip tools before you start clipping."}
            </p>
          </div>
          <div className="sound-controls">
            {hasLocalDeps && (
              confirmUninstall ? (
                <>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    disabled={checking || downloading}
                    onClick={() => setConfirmUninstall(false)}
                  >
                    Cancel
                  </button>
                  <button
                    type="button"
                    className="btn btn-danger btn-sm"
                    disabled={checking || downloading}
                    onClick={async () => {
                      setConfirmUninstall(false);
                      await onUninstallDependencies();
                    }}
                  >
                    Confirm Uninstall
                  </button>
                </>
              ) : (
                <button
                  type="button"
                  className="btn btn-danger btn-sm"
                  disabled={checking || downloading}
                  onClick={() => setConfirmUninstall(true)}
                  data-tooltip="Remove installed clip processing tools"
                  data-tooltip-variant="danger"
                >
                  <Trash2 size={13} />
                  Uninstall Dependencies
                </button>
              )
            )}
            <button
              className="btn btn-secondary"
              onClick={onRecheck}
              disabled={checking || downloading}
            >
              <RefreshCw size={14} className={checking ? "spin" : ""} />
              {checking ? "Checking" : "Re-check"}
            </button>
          </div>
        </header>

        <div className="checks-surface">
          {!report ? (
            <div className="loading-state">
              <RefreshCw size={18} className="spin" />
              <span>Scanning environment...</span>
            </div>
          ) : (
            report.checks.map((check) => {
              const canDownload =
                check.status === "missing" &&
                (check.id === "ffmpeg" || check.id === "ffprobe");
              const isStorage = check.id === "storage";

              return (
                <div key={check.id} className="check-row">
                  <div className="check-icon">{getCheckIcon(check.id)}</div>

                  <div className="check-body">
                    <div className="check-title-row">
                      <span className="check-name">
                        {check.name}
                        {check.required && (
                          <span
                            className="req-dot"
                            data-tooltip="Required"
                            data-tooltip-variant="compact"
                          />
                        )}
                      </span>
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
                    {canDownload && (
                      <button
                        className="btn btn-primary btn-sm"
                        onClick={onDownloadFfmpeg}
                        disabled={downloading || checking}
                        data-tooltip={`Download to ${report.app_bin_dir}`}
                        data-tooltip-variant="info"
                      >
                        <span
                          className={`icon-swap ${
                            downloading ? "is-loading" : ""
                          }`}
                        >
                          <Download
                            size={13}
                            className="icon-swap-item icon-download"
                          />
                          <span className="icon-swap-item icon-loader">
                            <Loader2 size={13} className="spin" />
                          </span>
                        </span>
                        {downloading ? "Downloading..." : "Download"}
                      </button>
                    )}
                    {isStorage && (
                      <button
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
              );
            })
          )}
        </div>

        {report && ffmpegMissing && (
          <div className="bin-hint-row">
            <span className="bin-hint-text">
              Downloads to <code>{report.app_bin_dir}</code>
            </span>
            <button
              type="button"
              className="link-btn"
              onClick={() => setShowCustomPath((v) => !v)}
            >
              {showCustomPath ? "Hide custom path" : "Use existing folder"}
            </button>
          </div>
        )}

        {showCustomPath && (
          <form className="custom-path-form" autoComplete="off" onSubmit={handleApplyPath}>
            <input
              type="text"
              autoComplete="off"
              spellCheck={false}
              value={customPath}
              onChange={(e) => setCustomPath(e.target.value)}
              placeholder="C:\path\to\tools\bin"
              aria-label="Custom clip tools bin directory"
            />
            <button
              type="submit"
              className="btn btn-secondary"
              disabled={savingPath || checking}
            >
              {savingPath ? "Checking..." : "Apply Path"}
            </button>
          </form>
        )}

        {installError && <div className="error-inline">{installError}</div>}

        {!isModalOrTab && (
          <footer className="setup-footer">
            <span className="footer-hint">
              {report?.all_required_ready
                ? "All required dependencies ready."
                : "Required clip tools are needed for saving & editing."}
            </span>
            <div className="footer-buttons">
              {!report?.all_required_ready && (
                <button
                  className="btn btn-ghost"
                  onClick={onContinue}
                  disabled={checking || downloading}
                >
                  Skip for now
                </button>
              )}
              <button
                className="btn btn-primary"
                onClick={onContinue}
                disabled={!report?.all_required_ready || checking || downloading}
              >
                Continue <ArrowRight size={14} />
              </button>
            </div>
          </footer>
        )}
      </div>
    </div>
  );
}
