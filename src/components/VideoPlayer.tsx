import { useEffect, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import {
  Play,
  Pause,
  Volume2,
  VolumeX,
  Maximize2,
  Minimize2,
  ArrowLeft,
  Check,
  RotateCcw,
  Repeat,
  SkipBack,
  SkipForward,
  Sparkles,
  ChevronDown,
  Undo2,
  Redo2,
  Save,
  Ratio,
  Bookmark,
  ChevronLeft,
  ChevronRight,
  Share2,
  Copy,
  Film,
  Type,
  Gauge,
  SlidersHorizontal,
  PanelLeftClose,
  PanelLeftOpen,
  X,
} from "lucide-react";

const SPEED_OPTIONS = [0.25, 0.5, 0.75, 1, 1.5, 2, 4] as const;
const FADE_OPTIONS = [0, 0.5, 1, 1.5] as const;
const CAPTION_COLORS = ["#FFFFFF", "#FDE047", "#38BDF8", "#F43F5E", "#4ADE80"] as const;
const CAPTION_SIZES: { label: string; value: number }[] = [
  { label: "S", value: 32 },
  { label: "M", value: 44 },
  { label: "L", value: 58 },
  { label: "XL", value: 72 },
];

type AspectMode =
  | "original"
  | "9:16_crop"
  | "9:16_blur"
  | "9:16_stretch"
  | "1:1_crop"
  | "1:1_blur"
  | "4:3_stretch"
  | "16:9_stretch"
  | "21:9_crop";

const ASPECT_MODES: { id: AspectMode; short: string; label: string; desc: string }[] = [
  { id: "original", short: "Original", label: "Original", desc: "Keep source framing" },
  { id: "9:16_crop", short: "9:16 Crop", label: "9:16 Vertical (Crop)", desc: "Center crop for Shorts / TikTok" },
  { id: "9:16_blur", short: "9:16 Blur BG", label: "9:16 Vertical (Blurred BG)", desc: "Full clip over blurred 9:16 background" },
  { id: "9:16_stretch", short: "9:16 Stretch", label: "9:16 Vertical (Stretch)", desc: "Stretch to fill 9:16 vertical" },
  { id: "1:1_crop", short: "1:1 Crop", label: "1:1 Square (Crop)", desc: "Center square crop" },
  { id: "1:1_blur", short: "1:1 Blur BG", label: "1:1 Square (Blurred BG)", desc: "Full clip over blurred square" },
  { id: "4:3_stretch", short: "4:3 Stretch", label: "4:3 Stretched", desc: "Classic stretched 4:3 look" },
  { id: "16:9_stretch", short: "16:9 Stretch", label: "16:9 Stretch", desc: "Stretch to widescreen 16:9" },
  { id: "21:9_crop", short: "21:9 Crop", label: "21:9 Cinema (Crop)", desc: "Ultrawide cinematic crop" },
];
import type {
  ClipAudioProbeResult,
  ClipAudioTrack,
  ClipItem,
  ExportClipResult,
} from "../types";

const MAX_TRACK_CACHE_ENTRIES = 48;
const trackPromiseCache = new Map<string, Promise<ClipAudioTrack[]>>();
const trackResultCache = new Map<string, ClipAudioTrack[]>();

export function prefetchClipTracks(path: string): Promise<ClipAudioTrack[]> {
  const existing = trackPromiseCache.get(path);
  if (existing) return existing;
  const promise = invoke<ClipAudioTrack[]>("prepare_clip_audio_tracks", { path })
    .then((res) => {
      if (trackResultCache.size >= MAX_TRACK_CACHE_ENTRIES) {
        const oldest = trackResultCache.keys().next().value;
        if (oldest !== undefined) {
          trackResultCache.delete(oldest);
          trackPromiseCache.delete(oldest);
        }
      }
      trackResultCache.set(path, res);
      return res;
    })
    .catch(() => {
      trackPromiseCache.delete(path);
      return [];
    });
  trackPromiseCache.set(path, promise);
  return promise;
}

export function invalidateClipTracksCache(path: string) {
  trackPromiseCache.delete(path);
  trackResultCache.delete(path);
}

export function clearClipTracksCache() {
  trackPromiseCache.clear();
  trackResultCache.clear();
}

interface VideoPlayerProps {
  clip: ClipItem;
  bookmarks?: number[];
  initialTime?: number;
  initialPaused?: boolean;
  onPlaybackTimeChange?: (secs: number) => void;
  onBusyChange?: (busy: boolean) => void;
  onUpdateBookmarks?: (timestamps: number[]) => void;
  onCopyClip?: () => void;
  onExported?: (result: ExportClipResult, kind: "discord" | "gif") => void;
  onClose: () => void;
  onTrimmed?: (newPath: string, replaced: boolean) => void;
}

interface TrackMix {
  volume: number;
  muted: boolean;
  solo: boolean;
}

function formatTrackDisplayTitle(raw: string): string {
  const stripped = raw.replace(/^MomentAudio_/i, "").trim();
  if (!stripped) return raw;
  const lower = stripped.toLowerCase();
  if (lower === "desktop") return "Desktop Audio";
  if (lower === "game") return "Game Audio";
  if (lower === "mic" || lower === "microphone") return "Microphone";
  if (lower === "all") return "All Audio";
  return stripped;
}

function formatTime(secs: number, showTenths = false): string {
  if (!Number.isFinite(secs) || secs < 0) return showTenths ? "00:00.0" : "00:00";
  const m = Math.floor(secs / 60);
  const rem = secs % 60;
  if (showTenths) {
    const s = Math.floor(rem);
    const tenths = Math.floor((rem - s) * 10);
    return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}.${tenths}`;
  }
  const s = Math.floor(rem);
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

function WaveformCanvas({ peaks, loading = false }: { peaks: number[]; loading?: boolean }) {
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    if (loading && peaks.length === 0) return;
    const wrap = wrapRef.current;
    const canvas = canvasRef.current;
    if (!wrap || !canvas) return;

    const draw = () => {
      const rect = wrap.getBoundingClientRect();
      const width = Math.max(1, Math.floor(rect.width));
      const height = Math.max(1, Math.floor(rect.height));
      const dpr = window.devicePixelRatio || 1;
      const targetW = Math.round(width * dpr);
      const targetH = Math.round(height * dpr);
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }
      const ctx = canvas.getContext("2d");
      if (!ctx) return;

      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, width, height);

      const accent =
        getComputedStyle(document.documentElement)
          .getPropertyValue("--accent")
          .trim() || "#fafafa";
      ctx.fillStyle = accent;

      const padX = 2;
      const barW = 2;
      const step = 3.5; // 2px bar + 1.5px gap -> always thin & dense at any window width
      const usableW = Math.max(4, width - padX * 2);
      const count = Math.max(1, Math.floor(usableW / step));
      const totalSpan = (count - 1) * step + barW;
      const startX = padX + (usableW - totalSpan) / 2;
      const maxBarH = Math.max(4, height - 4);
      const midY = height / 2;
      const n = peaks.length;

      for (let i = 0; i < count; i++) {
        let p = 0.08;
        if (n > 0) {
          const from = Math.floor((i * n) / count);
          const to = Math.max(from + 1, Math.floor(((i + 1) * n) / count));
          let peakMax = 0;
          for (let j = from; j < to && j < n; j++) {
            if (peaks[j] > peakMax) peakMax = peaks[j];
          }
          p = peakMax;
        }
        const barH = Math.max(2, Math.round(p * maxBarH));
        const x = startX + i * step;
        const y = midY - barH / 2;
        ctx.beginPath();
        ctx.roundRect(x, y, barW, barH, 1);
        ctx.fill();
      }
    };

    draw();
    const ro = new ResizeObserver(draw);
    ro.observe(wrap);
    const mo = new MutationObserver(draw);
    mo.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-theme"],
    });
    return () => {
      ro.disconnect();
      mo.disconnect();
    };
  }, [peaks, loading]);

  if (loading && peaks.length === 0) {
    return (
      <div className="waveform-canvas-wrap waveform-loading-wrap" aria-label="Loading waveform">
        <div className="waveform-loading-shimmer" />
      </div>
    );
  }

  return (
    <div ref={wrapRef} className="waveform-canvas-wrap">
      <canvas ref={canvasRef} className="waveform-canvas" />
    </div>
  );
}

export function VideoPlayer({
  clip,
  bookmarks = [],
  initialTime,
  initialPaused = false,
  onPlaybackTimeChange,
  onBusyChange,
  onUpdateBookmarks,
  onCopyClip,
  onExported,
  onClose,
  onTrimmed,
}: VideoPlayerProps) {
  const editorRootRef = useRef<HTMLElement>(null);
  const videoRef = useRef<HTMLVideoElement>(null);
  const bgVideoRef = useRef<HTMLVideoElement>(null);
  const audioRefs = useRef<(HTMLAudioElement | null)[]>([]);
  const shareMenuRef = useRef<HTMLDivElement>(null);
  const timelineRef = useRef<HTMLDivElement>(null);
  const playheadRef = useRef<HTMLDivElement>(null);
  const scrubberFillRef = useRef<HTMLDivElement>(null);
  const lastShownSecRef = useRef<number>(-1);

  const [playing, setPlaying] = useState(false);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [displayTime, setDisplayTime] = useState(0);
  const [duration, setDuration] = useState(clip.duration_seconds ?? 0);
  const [rate, setRate] = useState(1);
  const [fadeIn, setFadeIn] = useState(0);
  const [fadeOut, setFadeOut] = useState(0);
  const [captionText, setCaptionText] = useState("");
  const [captionPosition, setCaptionPosition] = useState<"top" | "center" | "bottom">("bottom");
  const [captionColor, setCaptionColor] = useState<string>("#FFFFFF");
  const [captionSize, setCaptionSize] = useState<number>(44);
  const [tracks, setTracks] = useState<ClipAudioTrack[]>(
    () => trackResultCache.get(clip.path) ?? []
  );
  const [loadingTracks, setLoadingTracks] = useState(
    () => !trackResultCache.has(clip.path)
  );
  const [mix, setMix] = useState<Record<number, TrackMix>>(() => {
    const cached = trackResultCache.get(clip.path);
    if (!cached) return {};
    const initial: Record<number, TrackMix> = {};
    cached.forEach((t) => {
      initial[t.index] = { volume: 1, muted: false, solo: false };
    });
    return initial;
  });
  const [videoReady, setVideoReady] = useState(false);
  const [separatedAudioLatched, setSeparatedAudioLatched] = useState(false);
  const userPausedRef = useRef(Boolean(initialPaused));
  const appliedInitialTimeRef = useRef(false);
  const [dragMode, setDragMode] = useState<"scrub" | "start" | "end" | "window" | null>(
    null
  );
  const windowDragRef = useRef<{ startClientX: number; initStart: number; initEnd: number } | null>(
    null
  );
  const [trimStart, setTrimStart] = useState(0);
  const [trimEnd, setTrimEnd] = useState(clip.duration_seconds ?? 0);
  const [savingSnip, setSavingSnip] = useState(false);
  const [exportingLabel, setExportingLabel] = useState<string | null>(null);
  const [snipError, setSnipError] = useState<string | null>(null);

  useEffect(() => {
    onBusyChange?.(savingSnip || Boolean(exportingLabel));
    return () => {
      onBusyChange?.(false);
    };
  }, [savingSnip, exportingLabel, onBusyChange]);
  const [reloadVersion, setReloadVersion] = useState(0);
  const [loopEnabled, setLoopEnabled] = useState(true);
  const [motionBlur, setMotionBlur] = useState<"off" | "light" | "strong">("off");
  const [aspectMode, setAspectMode] = useState<AspectMode>("original");
  const [shareMenuOpen, setShareMenuOpen] = useState(false);
  const [inspectorOpen, setInspectorOpen] = useState(true);
  const [inspectorTab, setInspectorTab] = useState<"adjust" | "effects" | "markers">("adjust");
  const [inspectorWidth, setInspectorWidth] = useState<number>(() => {
    try {
      const saved = Number(localStorage.getItem("moment_video_inspector_w"));
      if (Number.isFinite(saved) && saved >= 230 && saved <= 520) return saved;
    } catch {}
    return 310;
  });
  const [timelineSidebarWidth, setTimelineSidebarWidth] = useState<number>(() => {
    try {
      const saved = Number(localStorage.getItem("moment_timeline_sidebar_w"));
      if (Number.isFinite(saved) && saved >= 176 && saved <= 360) return saved;
    } catch {}
    return 224;
  });
  const [resizingPanel, setResizingPanel] = useState<"inspector" | "timeline" | null>(null);
  const workspaceRef = useRef<HTMLDivElement | null>(null);
  const resizeCleanupRef = useRef<(() => void) | null>(null);
  const [audioCollapsed, setAudioCollapsed] = useState(false);
  const [hoverTime, setHoverTime] = useState<{ pct: number; time: number } | null>(null);

  useEffect(() => {
    return () => {
      resizeCleanupRef.current?.();
      resizeCleanupRef.current = null;
    };
  }, []);

  const startPanelResize = (
    panel: "inspector" | "timeline",
    e: React.MouseEvent
  ) => {
    e.preventDefault();
    e.stopPropagation();
    resizeCleanupRef.current?.();
    const startX = e.clientX;
    const startW = panel === "inspector" ? inspectorWidth : timelineSidebarWidth;
    const minW = panel === "inspector" ? 230 : 176;
    const workspaceW = workspaceRef.current?.getBoundingClientRect().width ?? 1200;
    const maxW =
      panel === "inspector"
        ? Math.max(minW, Math.min(520, workspaceW - 320))
        : Math.max(minW, Math.min(360, workspaceW - 280));
    let latestW = startW;

    setResizingPanel(panel);
    document.body.style.cursor = "col-resize";
    document.body.style.userSelect = "none";

    const onMove = (ev: MouseEvent) => {
      const next = Math.round(Math.max(minW, Math.min(maxW, startW + (ev.clientX - startX))));
      latestW = next;
      if (panel === "inspector") {
        setInspectorWidth(next);
      } else {
        setTimelineSidebarWidth(next);
      }
    };

    const cleanup = () => {
      setResizingPanel(null);
      document.body.style.cursor = "";
      document.body.style.userSelect = "";
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", cleanup);
      resizeCleanupRef.current = null;
      try {
        localStorage.setItem(
          panel === "inspector" ? "moment_video_inspector_w" : "moment_timeline_sidebar_w",
          String(latestW)
        );
      } catch {}
    };

    resizeCleanupRef.current = cleanup;
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", cleanup);
  };

  const resetPanelWidth = (panel: "inspector" | "timeline") => {
    const def = panel === "inspector" ? 310 : 224;
    if (panel === "inspector") {
      setInspectorWidth(def);
    } else {
      setTimelineSidebarWidth(def);
    }
    try {
      localStorage.setItem(
        panel === "inspector" ? "moment_video_inspector_w" : "moment_timeline_sidebar_w",
        String(def)
      );
    } catch {}
  };

  // Undo / Redo history for video edits
  type VideoEditSnapshot = {
    trimStart: number;
    trimEnd: number;
    motionBlur: "off" | "light" | "strong";
    aspectMode: AspectMode;
    rate: number;
    fadeIn: number;
    fadeOut: number;
    captionText: string;
    captionPosition: "top" | "center" | "bottom";
    captionColor: string;
    captionSize: number;
    mix: Record<number, TrackMix>;
  };
  const [editHistory, setEditHistory] = useState<VideoEditSnapshot[]>([]);
  const [editHistoryIdx, setEditHistoryIdx] = useState(-1);
  const applyingHistoryRef = useRef(false);

  const cloneMix = (m: Record<number, TrackMix>): Record<number, TrackMix> => {
    const out: Record<number, TrackMix> = {};
    for (const [k, v] of Object.entries(m)) out[Number(k)] = { ...v };
    return out;
  };

  useEffect(() => {
    if (loadingTracks || dragMode || duration <= 0) return;
    if (applyingHistoryRef.current) {
      applyingHistoryRef.current = false;
      return;
    }
    const timer = window.setTimeout(() => {
      const snap: VideoEditSnapshot = {
        trimStart,
        trimEnd,
        motionBlur,
        aspectMode,
        rate,
        fadeIn,
        fadeOut,
        captionText,
        captionPosition,
        captionColor,
        captionSize,
        mix: cloneMix(mix),
      };
      setEditHistory((prev) => {
        const cur = prev[editHistoryIdx];
        if (cur && JSON.stringify(cur) === JSON.stringify(snap)) return prev;
        let sliced = prev.slice(0, editHistoryIdx + 1);
        sliced.push(snap);
        if (sliced.length > 50) {
          sliced = sliced.slice(sliced.length - 50);
        }
        setEditHistoryIdx(sliced.length - 1);
        return sliced;
      });
    }, 120);
    return () => window.clearTimeout(timer);
  }, [
    loadingTracks,
    dragMode,
    duration,
    trimStart,
    trimEnd,
    motionBlur,
    aspectMode,
    rate,
    fadeIn,
    fadeOut,
    captionText,
    captionPosition,
    captionColor,
    captionSize,
    mix,
    editHistoryIdx,
  ]);

  useEffect(() => {
    if (!shareMenuOpen) return;
    const onDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (shareMenuRef.current && !shareMenuRef.current.contains(target)) {
        setShareMenuOpen(false);
      }
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [shareMenuOpen]);

  const canUndo = editHistoryIdx > 0;
  const canRedo = editHistoryIdx >= 0 && editHistoryIdx < editHistory.length - 1;

  const applySnapshot = (snap: VideoEditSnapshot, nextIdx: number) => {
    applyingHistoryRef.current = true;
    setEditHistoryIdx(nextIdx);
    setTrimStart(snap.trimStart);
    setTrimEnd(snap.trimEnd);
    setMotionBlur(snap.motionBlur);
    setAspectMode(snap.aspectMode);
    setRate(snap.rate);
    setFadeIn(snap.fadeIn);
    setFadeOut(snap.fadeOut);
    setCaptionText(snap.captionText);
    setCaptionPosition(snap.captionPosition);
    setCaptionColor(snap.captionColor);
    setCaptionSize(snap.captionSize);
    setMix(cloneMix(snap.mix));
  };

  const handleUndo = () => {
    if (!canUndo) return;
    const prevSnap = editHistory[editHistoryIdx - 1];
    if (prevSnap) applySnapshot(prevSnap, editHistoryIdx - 1);
  };

  const handleRedo = () => {
    if (!canRedo) return;
    const nextSnap = editHistory[editHistoryIdx + 1];
    if (nextSnap) applySnapshot(nextSnap, editHistoryIdx + 1);
  };

  useEffect(() => {
    let cancelled = false;
    const cached = reloadVersion === 0 ? trackResultCache.get(clip.path) : undefined;
    setVideoReady(false);
    setSeparatedAudioLatched(false);
    setTrimStart(0);
    setTrimEnd(clip.duration_seconds ?? 0);
    setMotionBlur("off");
    setAspectMode("original");
    setRate(1);
    setFadeIn(0);
    setFadeOut(0);
    setCaptionText("");
    setCaptionPosition("bottom");
    setCaptionColor("#FFFFFF");
    setCaptionSize(44);
    setEditHistory([]);
    setEditHistoryIdx(-1);
    setSnipError(null);

    if (cached) {
      setTracks(cached);
      const initialMix: Record<number, TrackMix> = {};
      cached.forEach((t) => {
        initialMix[t.index] = { volume: 1, muted: false, solo: false };
      });
      setMix(initialMix);
      setLoadingTracks(false);
      return;
    }

    setLoadingTracks(true);
    setTracks([]);
    setMix({});

    // Stage 1 (~2ms disk cache hit, ~50ms ffprobe on first open): render track lanes immediately
    invoke<ClipAudioProbeResult>("probe_clip_audio_tracks", { path: clip.path })
      .then((probe) => {
        if (cancelled) return;
        if (probe.tracks.length > 0) {
          setTracks(probe.tracks);
          setMix((prev) => {
            const next: Record<number, TrackMix> = { ...prev };
            probe.tracks.forEach((t) => {
              if (!next[t.index]) {
                next[t.index] = { volume: 1, muted: false, solo: false };
              }
            });
            return next;
          });
        }
        if (probe.ready) {
          if (trackResultCache.size >= MAX_TRACK_CACHE_ENTRIES) {
            const oldest = trackResultCache.keys().next().value;
            if (oldest !== undefined) {
              trackResultCache.delete(oldest);
              trackPromiseCache.delete(oldest);
            }
          }
          trackResultCache.set(clip.path, probe.tracks);
          setLoadingTracks(false);
          return;
        }

        // Stage 2: extract separated audio (with -discard:v all) + compute waveforms in parallel
        prefetchClipTracks(clip.path)
          .then((res) => {
            if (cancelled) return;
            setTracks(res);
            setMix((prev) => {
              const next: Record<number, TrackMix> = { ...prev };
              res.forEach((t) => {
                if (!next[t.index]) {
                  next[t.index] = { volume: 1, muted: false, solo: false };
                }
              });
              return next;
            });
          })
          .catch(() => {
            if (!cancelled) setTracks([]);
          })
          .finally(() => {
            if (!cancelled) setLoadingTracks(false);
          });
      })
      .catch(() => {
        if (cancelled) return;
        prefetchClipTracks(clip.path)
          .then((res) => {
            if (cancelled) return;
            setTracks(res);
            const initialMix: Record<number, TrackMix> = {};
            res.forEach((t) => {
              initialMix[t.index] = { volume: 1, muted: false, solo: false };
            });
            setMix(initialMix);
          })
          .catch(() => {
            if (!cancelled) setTracks([]);
          })
          .finally(() => {
            if (!cancelled) setLoadingTracks(false);
          });
      });

    return () => {
      cancelled = true;
    };
  }, [clip.path, reloadVersion]);

  const anySolo = Object.values(mix).some((m) => m.solo);
  const hasAudioEdits = tracks.some((t) => {
    const state = mix[t.index];
    if (!state) return false;
    const audible = !state.muted && (!anySolo || state.solo);
    return !audible || Math.abs(state.volume - 1) > 0.01;
  });
  // Moment multi-track clips embed an "All Audio" mix on stream 0, so separated tracks start at index >= 1.
  // Keep playing the native embedded mix uninterrupted until separated files are ready & needed.
  const hasEmbeddedMix = tracks.length > 1 && tracks.every((t) => t.index > 0);
  const separatedFilesReady = tracks.length > 1 && tracks.every((t) => Boolean(t.audio_path));
  const useSeparatedAudio =
    separatedFilesReady && (!hasEmbeddedMix || separatedAudioLatched || hasAudioEdits);

  useEffect(() => {
    if (tracks.length > 1 && hasAudioEdits && !separatedAudioLatched) {
      setSeparatedAudioLatched(true);
    }
  }, [tracks.length, hasAudioEdits, separatedAudioLatched]);

  // Release decoded media buffers & file handles promptly on unmount or track list shrink
  useEffect(() => {
    audioRefs.current.length = tracks.length;
  }, [tracks.length]);

  useEffect(() => {
    return () => {
      const v = videoRef.current;
      if (v) {
        v.pause();
        v.removeAttribute("src");
        v.load();
      }
      const bg = bgVideoRef.current;
      if (bg) {
        bg.pause();
        bg.removeAttribute("src");
        bg.load();
      }
      audioRefs.current.forEach((el) => {
        if (!el) return;
        el.pause();
        el.removeAttribute("src");
        el.load();
      });
      audioRefs.current = [];
    };
  }, []);

  const applyGain = (el: HTMLMediaElement | null, gainVal: number) => {
    if (!el) return;
    // HTMLMediaElement.volume is clamped to [0, 1]; >1.0 gain is applied on export via FFmpeg.
    // (Using Web Audio createMediaElementSource on asset:// URLs causes Chromium CORS muting.)
    el.volume = Math.max(0, Math.min(1, gainVal));
  };

  // Sync video/audio elements' volume, mute, playbackRate, and seamless separated-audio handover
  useEffect(() => {
    const v = videoRef.current;
    if (!useSeparatedAudio && v) {
      if (tracks.length === 1) {
        const t = tracks[0];
        const state = mix[t.index] ?? { volume: 1, muted: false, solo: false };
        const audible = !state.muted && (!anySolo || state.solo);
        applyGain(v, audible ? state.volume : 0);
        v.muted = !audible;
      } else {
        applyGain(v, 1);
        v.muted = false;
      }
      audioRefs.current.forEach((el) => {
        if (el && !el.paused) el.pause();
      });
      return;
    }
    if (v) {
      v.muted = true;
    }
    const curTime = v?.currentTime ?? 0;
    const isPlayingNow = Boolean(v && !v.paused);
    tracks.forEach((t, i) => {
      const el = audioRefs.current[i];
      if (!el) return;
      const state = mix[t.index] ?? { volume: 1, muted: false, solo: false };
      const audible = !state.muted && (!anySolo || state.solo);
      applyGain(el, audible ? state.volume : 0);
      el.muted = !audible;
      el.playbackRate = rate;
      if (Math.abs(el.currentTime - curTime) > 0.08) {
        try {
          el.currentTime = curTime;
        } catch {}
      }
      if (isPlayingNow && el.paused) {
        el.play().catch(() => {});
      }
    });
  }, [tracks, mix, anySolo, rate, useSeparatedAudio]);

  useEffect(() => {
    const v = videoRef.current;
    if (v) v.playbackRate = rate;
    const bg = bgVideoRef.current;
    if (bg) bg.playbackRate = rate;
  }, [rate]);

  const isBlurBgMode = aspectMode === "9:16_blur" || aspectMode === "1:1_blur";
  const syncBgVideo = (time: number, shouldPlay?: boolean) => {
    const bg = bgVideoRef.current;
    if (!bg) return;
    if (Math.abs(bg.currentTime - time) > 0.12) {
      bg.currentTime = time;
    }
    if (shouldPlay === true && bg.paused) {
      bg.play().catch(() => {});
    } else if (shouldPlay === false && !bg.paused) {
      bg.pause();
    }
  };

  useEffect(() => {
    if (!isBlurBgMode) return;
    const v = videoRef.current;
    if (v) syncBgVideo(v.currentTime, !v.paused);
  }, [isBlurBgMode]);

  // Update playhead & scrubber directly via DOM refs (0 React re-renders per frame!)
  const updateVisualPlayhead = (t: number, dur: number) => {
    const pct = dur > 0 ? Math.min(100, Math.max(0, (t / dur) * 100)) : 0;
    if (playheadRef.current) {
      playheadRef.current.style.left = `${pct}%`;
    }
    if (scrubberFillRef.current) {
      scrubberFillRef.current.style.width = `${pct}%`;
    }
    const wholeSec = Math.floor(t);
    if (wholeSec !== lastShownSecRef.current) {
      lastShownSecRef.current = wholeSec;
      setDisplayTime(t);
    }
  };

  // Smooth 60+ FPS playhead updates via requestAnimationFrame
  useEffect(() => {
    if (!playing || dragMode) return;
    let rafId = 0;
    const tick = () => {
      const v = videoRef.current;
      if (v && !v.paused) {
        const t = v.currentTime;
        if (duration > 0 && trimEnd < duration - 0.05 && t >= trimEnd) {
          if (loopEnabled) {
            v.currentTime = trimStart;
            updateVisualPlayhead(trimStart, duration);
            if (useSeparatedAudio) {
              audioRefs.current.forEach((el) => {
                if (!el) return;
                el.currentTime = trimStart;
                el.play().catch(() => {});
              });
            }
          } else {
            v.pause();
            v.currentTime = trimStart;
            updateVisualPlayhead(trimStart, duration);
            syncAllAudioTo(trimStart, false);
            setPlaying(false);
            return;
          }
        } else {
          updateVisualPlayhead(t, duration);
        }
      }
      rafId = requestAnimationFrame(tick);
    };
    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
  }, [playing, dragMode, duration, trimStart, trimEnd, loopEnabled]);

  const syncAllAudioTo = (time: number, shouldPlay?: boolean) => {
    if (!useSeparatedAudio) return;
    audioRefs.current.forEach((el) => {
      if (!el) return;
      if (Math.abs(el.currentTime - time) > 0.08) {
        try {
          el.currentTime = time;
        } catch {}
      }
      if (shouldPlay === true && el.paused) {
        el.play().catch(() => {});
      } else if (shouldPlay === false && !el.paused) {
        el.pause();
      }
    });
  };

  const togglePlay = () => {
    const v = videoRef.current;
    if (!v) return;
    if (v.paused) {
      userPausedRef.current = false;
      if (duration > 0 && (v.currentTime < trimStart || v.currentTime >= trimEnd - 0.05)) {
        v.currentTime = trimStart;
        updateVisualPlayhead(trimStart, duration);
      }
      v.play().catch(() => {});
      syncAllAudioTo(v.currentTime, true);
      setPlaying(true);
    } else {
      userPausedRef.current = true;
      v.pause();
      syncAllAudioTo(v.currentTime, false);
      setPlaying(false);
    }
  };

  const seekToTime = (target: number) => {
    const v = videoRef.current;
    if (!v || !duration) return;
    const clamped = Math.max(0, Math.min(duration, target));
    v.currentTime = clamped;
    updateVisualPlayhead(clamped, duration);
    syncAllAudioTo(clamped);
  };

  const handleTimelinePointer = (
    clientX: number,
    mode: "scrub" | "start" | "end" | "window"
  ) => {
    const rect = timelineRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0 || duration <= 0) return;
    const ratio = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    const time = ratio * duration;
    const minGap = Math.min(0.5, duration * 0.1);

    if (mode === "scrub") {
      seekToTime(time);
    } else if (mode === "start") {
      const clampedStart = Math.max(0, Math.min(trimEnd - minGap, time));
      setTrimStart(clampedStart);
      seekToTime(clampedStart);
    } else if (mode === "end") {
      const clampedEnd = Math.min(duration, Math.max(trimStart + minGap, time));
      setTrimEnd(clampedEnd);
      seekToTime(clampedEnd);
    } else if (mode === "window" && windowDragRef.current) {
      const { startClientX, initStart, initEnd } = windowDragRef.current;
      const span = initEnd - initStart;
      const deltaSecs = ((clientX - startClientX) / rect.width) * duration;
      const nextStart = Math.max(0, Math.min(duration - span, initStart + deltaSecs));
      setTrimStart(nextStart);
      setTrimEnd(nextStart + span);
      seekToTime(nextStart);
    }
  };

  useEffect(() => {
    if (!dragMode) return;
    const onMove = (e: MouseEvent) => handleTimelinePointer(e.clientX, dragMode);
    const onUp = () => {
      setDragMode(null);
      windowDragRef.current = null;
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  });

  useEffect(() => {
    const onFsChange = () => {
      setIsFullscreen(document.fullscreenElement === editorRootRef.current);
    };
    document.addEventListener("fullscreenchange", onFsChange);
    return () => document.removeEventListener("fullscreenchange", onFsChange);
  }, []);

  const toggleFullscreen = () => {
    if (document.fullscreenElement) {
      document.exitFullscreen().catch(() => {});
    } else {
      editorRootRef.current?.requestFullscreen().catch(() => {});
    }
  };

  const markInAtPlayhead = () => {
    const t = videoRef.current?.currentTime ?? 0;
    const minGap = Math.min(0.5, duration * 0.1);
    setTrimStart(Math.max(0, Math.min(trimEnd - minGap, t)));
  };

  const markOutAtPlayhead = () => {
    const t = videoRef.current?.currentTime ?? duration;
    const minGap = Math.min(0.5, duration * 0.1);
    setTrimEnd(Math.min(duration, Math.max(trimStart + minGap, t)));
  };

  const sortedBookmarks = [...bookmarks]
    .filter((t) => Number.isFinite(t) && t >= 0 && (duration <= 0 || t <= duration + 0.5))
    .sort((a, b) => a - b);

  const addBookmarkAtPlayhead = () => {
    if (!onUpdateBookmarks) return;
    const t = Math.max(0, Math.min(duration || 99999, videoRef.current?.currentTime ?? displayTime));
    const rounded = Math.round(t * 100) / 100;
    if (sortedBookmarks.some((b) => Math.abs(b - rounded) < 0.2)) return;
    onUpdateBookmarks([...sortedBookmarks, rounded].sort((a, b) => a - b));
  };

  const removeBookmarkAt = (target: number) => {
    if (!onUpdateBookmarks) return;
    onUpdateBookmarks(sortedBookmarks.filter((b) => Math.abs(b - target) > 0.05));
  };

  const jumpToBookmark = (dir: -1 | 1) => {
    if (sortedBookmarks.length === 0) return;
    const cur = videoRef.current?.currentTime ?? displayTime;
    if (dir > 0) {
      const next = sortedBookmarks.find((b) => b > cur + 0.15) ?? sortedBookmarks[0];
      seekToTime(next);
    } else {
      const prev =
        [...sortedBookmarks].reverse().find((b) => b < cur - 0.25) ??
        sortedBookmarks[sortedBookmarks.length - 1];
      seekToTime(prev);
    }
  };

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (document.documentElement.dataset.settingsOpen === "1") return;
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
        e.preventDefault();
        if (e.shiftKey) handleRedo();
        else handleUndo();
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "y") {
        e.preventDefault();
        handleRedo();
        return;
      }
      if (e.key === " ") {
        e.preventDefault();
        togglePlay();
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        const step = e.shiftKey ? 1 / 60 : 0.5;
        seekToTime((videoRef.current?.currentTime ?? 0) - step);
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        const step = e.shiftKey ? 1 / 60 : 0.5;
        seekToTime((videoRef.current?.currentTime ?? 0) + step);
      } else if (e.key === "i" || e.key === "I") {
        e.preventDefault();
        markInAtPlayhead();
      } else if (e.key === "o" || e.key === "O") {
        e.preventDefault();
        markOutAtPlayhead();
      } else if (e.key === "m" || e.key === "M") {
        e.preventDefault();
        addBookmarkAtPlayhead();
      } else if (e.key === "[") {
        e.preventDefault();
        jumpToBookmark(-1);
      } else if (e.key === "]") {
        e.preventDefault();
        jumpToBookmark(1);
      } else if (e.key === "l" || e.key === "L") {
        e.preventDefault();
        setLoopEnabled((v) => !v);
      } else if (e.key === "f" || e.key === "F") {
        e.preventDefault();
        toggleFullscreen();
      } else if (e.key === "Escape" && !document.fullscreenElement) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });

  const buildCurrentAudioMix = () =>
    tracks.map((t) => {
      const state = mix[t.index] ?? { volume: 1, muted: false, solo: false };
      const audible = !state.muted && (!anySolo || state.solo);
      return {
        index: t.index,
        volume: audible ? state.volume : 0,
      };
    });

  const handleSaveSnip = async (replace: boolean) => {
    setSavingSnip(true);
    setSnipError(null);
    if (replace) {
      const v = videoRef.current;
      if (v && !v.paused) {
        v.pause();
        setPlaying(false);
        syncAllAudioTo(v.currentTime, false);
      }
    }
    try {
      const newPath = await invoke<string>("trim_clip", {
        path: clip.path,
        startSeconds: trimStart,
        endSeconds: trimEnd,
        replace,
        audioMix: buildCurrentAudioMix(),
        motionBlur: motionBlur === "off" ? null : motionBlur,
        aspectMode: aspectMode === "original" ? null : aspectMode,
        speed: Math.abs(rate - 1) > 0.01 ? rate : null,
        fadeIn: fadeIn > 0 ? fadeIn : null,
        fadeOut: fadeOut > 0 ? fadeOut : null,
        captionText: captionText.trim() ? captionText.trim() : null,
        captionPosition: captionText.trim() ? captionPosition : null,
        captionColor: captionText.trim() ? captionColor : null,
        captionSize: captionText.trim() ? captionSize : null,
      });
      onTrimmed?.(newPath, replace);
      if (replace) {
        invalidateClipTracksCache(clip.path);
        setSeparatedAudioLatched(false);
        setTrimStart(0);
        setRate(1);
        setFadeIn(0);
        setFadeOut(0);
        setCaptionText("");
        setMotionBlur("off");
        setAspectMode("original");
        setReloadVersion((v) => v + 1);
      }
    } catch (err) {
      setSnipError(String(err).replace(/^Storage limit reached:\s*/, ""));
    } finally {
      setSavingSnip(false);
    }
  };

  const handleExportDiscord = async (maxMb: number) => {
    setShareMenuOpen(false);
    setExportingLabel(`Discord ${maxMb}MB...`);
    setSnipError(null);
    try {
      const res = await invoke<ExportClipResult>("export_clip_for_discord", {
        path: clip.path,
        maxMb,
        startSeconds: trimStart,
        endSeconds: trimEnd,
        audioMix: buildCurrentAudioMix(),
        motionBlur: motionBlur === "off" ? null : motionBlur,
        aspectMode: aspectMode === "original" ? null : aspectMode,
        speed: Math.abs(rate - 1) > 0.01 ? rate : null,
        fadeIn: fadeIn > 0 ? fadeIn : null,
        fadeOut: fadeOut > 0 ? fadeOut : null,
        captionText: captionText.trim() ? captionText.trim() : null,
        captionPosition: captionText.trim() ? captionPosition : null,
        captionColor: captionText.trim() ? captionColor : null,
        captionSize: captionText.trim() ? captionSize : null,
        copyToClipboard: true,
      });
      onExported?.(res, "discord");
    } catch (err) {
      setSnipError(String(err).replace(/^Storage limit reached:\s*/, ""));
    } finally {
      setExportingLabel(null);
    }
  };

  const handleExportGif = async (width: number, fps: number) => {
    setShareMenuOpen(false);
    setExportingLabel("Exporting GIF...");
    setSnipError(null);
    try {
      const res = await invoke<ExportClipResult>("export_clip_as_gif", {
        path: clip.path,
        startSeconds: trimStart,
        endSeconds: trimEnd,
        fps,
        width,
        speed: Math.abs(rate - 1) > 0.01 ? rate : null,
        aspectMode: aspectMode === "original" ? null : aspectMode,
        captionText: captionText.trim() ? captionText.trim() : null,
        captionPosition: captionText.trim() ? captionPosition : null,
        captionColor: captionText.trim() ? captionColor : null,
        captionSize: captionText.trim() ? captionSize : null,
        copyToClipboard: true,
      });
      onExported?.(res, "gif");
    } catch (err) {
      setSnipError(String(err).replace(/^Storage limit reached:\s*/, ""));
    } finally {
      setExportingLabel(null);
    }
  };

  const trimStartPct = duration > 0 ? (trimStart / duration) * 100 : 0;
  const trimEndPct = duration > 0 ? (trimEnd / duration) * 100 : 100;
  const hasTrim = duration > 0 && (trimStart > 0.05 || trimEnd < duration - 0.05);
  const hasSpeed = Math.abs(rate - 1) > 0.01;
  const hasFade = fadeIn > 0 || fadeOut > 0;
  const hasCaption = captionText.trim().length > 0;
  const hasFx = hasFade || hasCaption || motionBlur !== "off";
  const hasEdits =
    hasTrim || hasAudioEdits || hasFx || aspectMode !== "original" || hasSpeed;

  // Live fade-in / fade-out opacity preview during playback
  const liveFadeOpacity = (() => {
    if (!hasFade || duration <= 0) return 1;
    const clipLen = Math.max(0.1, (trimEnd - trimStart) / rate);
    const relOut = Math.max(0, (displayTime - trimStart) / rate);
    let op = 1;
    if (fadeIn > 0) {
      const d = Math.min(fadeIn, clipLen * 0.45);
      if (relOut < d) op = Math.min(op, Math.max(0, relOut / d));
    }
    if (fadeOut > 0) {
      const d = Math.min(fadeOut, clipLen * 0.45);
      const rem = clipLen - relOut;
      if (rem < d) op = Math.min(op, Math.max(0, rem / d));
    }
    return op;
  })();

  // Start playback immediately on mount without waiting for audio track waveforms
  const tryImmediatePlay = () => {
    const v = videoRef.current;
    if (!v || userPausedRef.current || !v.paused) return;
    v.play()
      .then(() => {
        setPlaying(true);
        if (useSeparatedAudio) {
          syncAllAudioTo(v.currentTime, true);
        }
      })
      .catch(() => {});
  };

  useEffect(() => {
    userPausedRef.current = false;
    lastShownSecRef.current = -1;
    updateVisualPlayhead(0, clip.duration_seconds ?? 0);
    tryImmediatePlay();
  }, [clip.path, reloadVersion]);

  const outputDuration = duration > 0 ? Math.max(0.1, (trimEnd - trimStart) / rate) : 0;

  return (
    <section
      ref={editorRootRef}
      className="player-panel editor-compact nle-editor"
      onClick={(e) => e.stopPropagation()}
    >
      {/* Workspace Top Bar */}
      <div className="editor-topbar nle-topbar">
        <button type="button" className="btn btn-secondary btn-sm" onClick={onClose}>
          <ArrowLeft size={13} /> Back to Clips
        </button>
        <button
          type="button"
          className={`btn btn-ghost btn-sm ${inspectorOpen ? "is-panel-open" : ""}`}
          onClick={() => setInspectorOpen((v) => !v)}
          data-tooltip={inspectorOpen ? "Hide Effect Controls" : "Show Effect Controls"}
          data-tooltip-pos="bottom"
          data-tooltip-variant="compact"
        >
          {inspectorOpen ? <PanelLeftClose size={14} /> : <PanelLeftOpen size={14} />}
        </button>
        <div className="editor-title-meta">
          <h3 data-tooltip={clip.name} data-tooltip-pos="bottom" data-tooltip-variant="compact">
            {clip.name}
          </h3>
          {hasTrim && (
            <span className="nle-meta-pill">
              {formatTime(trimStart, true)} – {formatTime(trimEnd, true)} ({outputDuration.toFixed(1)}s)
            </span>
          )}
        </div>
        <div className="snip-controls">
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            disabled={!canUndo || savingSnip}
            onClick={handleUndo}
            data-tooltip="Undo"
            data-tooltip-kbd="Ctrl+Z"
            data-tooltip-pos="bottom"
          >
            <Undo2 size={13} />
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            disabled={!canRedo || savingSnip}
            onClick={handleRedo}
            data-tooltip="Redo"
            data-tooltip-kbd="Ctrl+Y"
            data-tooltip-pos="bottom"
          >
            <Redo2 size={13} />
          </button>
          {hasEdits && (
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              disabled={savingSnip || Boolean(exportingLabel)}
              onClick={() => {
                setTrimStart(0);
                setTrimEnd(duration);
                setMotionBlur("off");
                setAspectMode("original");
                setRate(1);
                setFadeIn(0);
                setFadeOut(0);
                setCaptionText("");
                const resetMix: Record<number, TrackMix> = {};
                tracks.forEach((t) => {
                  resetMix[t.index] = { volume: 1, muted: false, solo: false };
                });
                setMix(resetMix);
              }}
              data-tooltip="Reset all video edits"
              data-tooltip-pos="bottom"
              data-tooltip-variant="danger"
            >
              <RotateCcw size={13} /> Reset
            </button>
          )}
          <div className="aspect-picker-wrap" ref={shareMenuRef}>
            <button
              type="button"
              className="btn btn-secondary btn-sm"
              disabled={savingSnip || Boolean(exportingLabel)}
              onClick={(e) => {
                e.stopPropagation();
                setShareMenuOpen((v) => !v);
              }}
              data-tooltip="Compress for Discord, export GIF, or copy file"
              data-tooltip-pos="bottom"
              data-tooltip-variant="info"
            >
              <Share2 size={13} />
              <span>{exportingLabel ?? "Export"}</span>
              <ChevronDown size={11} />
            </button>
            {shareMenuOpen && (
              <div
                className="aspect-picker-menu editor-share-menu"
                onClick={(e) => e.stopPropagation()}
              >
                {onCopyClip && (
                  <button
                    type="button"
                    className="aspect-picker-option"
                    onClick={() => {
                      setShareMenuOpen(false);
                      onCopyClip();
                    }}
                  >
                    <div className="aspect-opt-top">
                      <strong>
                        <Copy size={12} style={{ marginRight: 5, verticalAlign: -1 }} />
                        Copy Video File
                      </strong>
                    </div>
                    <span>Paste straight into Discord with Ctrl+V</span>
                  </button>
                )}
                <div className="editor-menu-section-label">Compress for Discord (+ Copy)</div>
                <button
                  type="button"
                  className="aspect-picker-option"
                  onClick={() => handleExportDiscord(10)}
                >
                  <div className="aspect-opt-top">
                    <strong>Discord 10 MB</strong>
                    <span className="menu-pill-tag">Free</span>
                  </div>
                  <span>Auto bitrate &amp; resolution to fit under 10 MB</span>
                </button>
                <button
                  type="button"
                  className="aspect-picker-option"
                  onClick={() => handleExportDiscord(25)}
                >
                  <div className="aspect-opt-top">
                    <strong>Discord 25 MB</strong>
                    <span className="menu-pill-tag">Basic</span>
                  </div>
                  <span>Crisp high-bitrate export under 25 MB</span>
                </button>
                <button
                  type="button"
                  className="aspect-picker-option"
                  onClick={() => handleExportDiscord(50)}
                >
                  <div className="aspect-opt-top">
                    <strong>Discord 50 MB</strong>
                    <span className="menu-pill-tag">Nitro</span>
                  </div>
                  <span>Full-quality export under 50 MB</span>
                </button>
                <div className="editor-menu-section-label">Animated GIF (+ Copy)</div>
                <button
                  type="button"
                  className="aspect-picker-option"
                  onClick={() => handleExportGif(480, 15)}
                >
                  <div className="aspect-opt-top">
                    <strong>
                      <Film size={12} style={{ marginRight: 5, verticalAlign: -1 }} />
                      Export GIF (Compact)
                    </strong>
                    <span className="menu-pill-tag">480p • 15fps</span>
                  </div>
                  <span>Small loopable GIF (up to 20s) for Discord</span>
                </button>
                <button
                  type="button"
                  className="aspect-picker-option"
                  onClick={() => handleExportGif(640, 20)}
                >
                  <div className="aspect-opt-top">
                    <strong>
                      <Film size={12} style={{ marginRight: 5, verticalAlign: -1 }} />
                      Export GIF (High Quality)
                    </strong>
                    <span className="menu-pill-tag">640p • 20fps</span>
                  </div>
                  <span>Smoother, sharper loopable GIF (up to 20s)</span>
                </button>
              </div>
            )}
          </div>
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            disabled={savingSnip || Boolean(exportingLabel) || !hasEdits}
            onClick={() => handleSaveSnip(true)}
            data-tooltip="Overwrite the original video"
            data-tooltip-pos="bottom"
            data-tooltip-variant="danger"
          >
            <Check size={13} /> {savingSnip ? "Saving..." : "Replace"}
          </button>
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={savingSnip || Boolean(exportingLabel) || !hasEdits}
            onClick={() => handleSaveSnip(false)}
            data-tooltip="Save as a new file in /Edits"
            data-tooltip-pos="bottom"
            data-tooltip-variant="accent"
          >
            <Save size={13} /> {savingSnip ? "Saving..." : "Save Copy"}
          </button>
        </div>
      </div>

      {snipError && <div className="error-inline">{snipError}</div>}

      {/* Main Docked Workspace: Tabbed Effect Controls (Left) + Program Monitor (Center) */}
      <div className="nle-workspace" ref={workspaceRef}>
        {inspectorOpen && (
          <>
            <aside
              className="nle-panel nle-inspector"
              style={{ width: inspectorWidth }}
              aria-label="Effect Controls"
            >
            <div className="nle-panel-header nle-tabs-header">
              <button
                type="button"
                className={`nle-panel-tab ${inspectorTab === "adjust" ? "is-active" : ""}`}
                onClick={() => setInspectorTab("adjust")}
              >
                <SlidersHorizontal size={12} />
                <span>Adjust</span>
                {(aspectMode !== "original" || hasSpeed) && <span className="nle-tab-dot" />}
              </button>
              <button
                type="button"
                className={`nle-panel-tab ${inspectorTab === "effects" ? "is-active" : ""}`}
                onClick={() => setInspectorTab("effects")}
              >
                <Sparkles size={12} />
                <span>Effects</span>
                {hasFx && <span className="nle-tab-dot" />}
              </button>
              {onUpdateBookmarks && (
                <button
                  type="button"
                  className={`nle-panel-tab ${inspectorTab === "markers" ? "is-active" : ""}`}
                  onClick={() => setInspectorTab("markers")}
                >
                  <Bookmark size={12} />
                  <span>Markers</span>
                  {sortedBookmarks.length > 0 && (
                    <span className="nle-tab-count">{sortedBookmarks.length}</span>
                  )}
                </button>
              )}
            </div>

            <div className="nle-inspector-body nle-inspector-padded">
              {inspectorTab === "adjust" && (
                <>
                  <div className="nle-group">
                    <div className="nle-group-head">
                      <Ratio size={12} />
                      <span>Framing &amp; Aspect</span>
                    </div>
                    <div className="nle-chip-grid">
                      {ASPECT_MODES.map((m) => (
                        <button
                          key={m.id}
                          type="button"
                          className={`nle-choice-btn ${aspectMode === m.id ? "is-active" : ""}`}
                          onClick={() => setAspectMode(m.id)}
                          data-tooltip={m.desc}
                          data-tooltip-pos="right"
                          data-tooltip-variant="info"
                        >
                          {m.short}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="nle-group">
                    <div className="nle-group-head">
                      <Gauge size={12} />
                      <span>Playback Speed</span>
                      <strong className="nle-group-val">{rate}x</strong>
                    </div>
                    <div className="nle-seg-row">
                      {SPEED_OPTIONS.map((r) => (
                        <button
                          key={r}
                          type="button"
                          className={`nle-seg-btn ${rate === r ? "is-active" : ""}`}
                          onClick={() => setRate(r)}
                        >
                          {r}x
                        </button>
                      ))}
                    </div>
                    <div className="nle-kv-row">
                      <span>Output Length</span>
                      <strong>{formatTime(outputDuration, true)}</strong>
                    </div>
                  </div>
                </>
              )}

              {inspectorTab === "effects" && (
                <>
                  <div className="nle-group">
                    <div className="nle-group-head">
                      <Type size={12} />
                      <span>Text Overlay</span>
                      {captionText && (
                        <button
                          type="button"
                          className="fx-clear-link"
                          onClick={() => setCaptionText("")}
                        >
                          Clear
                        </button>
                      )}
                    </div>
                    <input
                      type="text"
                      className="fx-text-input"
                      autoComplete="off"
                      value={captionText}
                      maxLength={140}
                      placeholder="Add overlay text..."
                      onChange={(e) => setCaptionText(e.target.value)}
                    />
                    <div className="nle-field">
                      <span className="nle-field-label">Position</span>
                      <div className="nle-seg-row">
                        {(["top", "center", "bottom"] as const).map((pos) => (
                          <button
                            key={pos}
                            type="button"
                            className={`nle-seg-btn ${captionPosition === pos ? "is-active" : ""}`}
                            onClick={() => setCaptionPosition(pos)}
                          >
                            {pos[0].toUpperCase() + pos.slice(1)}
                          </button>
                        ))}
                      </div>
                    </div>
                    <div className="nle-field">
                      <span className="nle-field-label">Size</span>
                      <div className="nle-seg-row">
                        {CAPTION_SIZES.map((sz) => (
                          <button
                            key={sz.value}
                            type="button"
                            className={`nle-seg-btn ${captionSize === sz.value ? "is-active" : ""}`}
                            onClick={() => setCaptionSize(sz.value)}
                          >
                            {sz.label}
                          </button>
                        ))}
                      </div>
                    </div>
                    <div className="fx-color-row">
                      {CAPTION_COLORS.map((c) => (
                        <button
                          key={c}
                          type="button"
                          className={`fx-color-dot ${captionColor === c ? "is-active" : ""}`}
                          style={{ backgroundColor: c }}
                          onClick={() => setCaptionColor(c)}
                          aria-label={`Caption color ${c}`}
                        />
                      ))}
                    </div>
                  </div>

                  <div className="nle-group">
                    <div className="nle-group-head">
                      <Sparkles size={12} />
                      <span>Transitions &amp; Blur</span>
                    </div>
                    <div className="nle-field">
                      <span className="nle-field-label">Fade In</span>
                      <div className="nle-seg-row">
                        {FADE_OPTIONS.map((sec) => (
                          <button
                            key={`in-${sec}`}
                            type="button"
                            className={`nle-seg-btn ${fadeIn === sec ? "is-active" : ""}`}
                            onClick={() => setFadeIn(sec)}
                          >
                            {sec === 0 ? "Off" : `${sec}s`}
                          </button>
                        ))}
                      </div>
                    </div>
                    <div className="nle-field">
                      <span className="nle-field-label">Fade Out</span>
                      <div className="nle-seg-row">
                        {FADE_OPTIONS.map((sec) => (
                          <button
                            key={`out-${sec}`}
                            type="button"
                            className={`nle-seg-btn ${fadeOut === sec ? "is-active" : ""}`}
                            onClick={() => setFadeOut(sec)}
                          >
                            {sec === 0 ? "Off" : `${sec}s`}
                          </button>
                        ))}
                      </div>
                    </div>
                    <div className="nle-field">
                      <span className="nle-field-label">Motion Blur</span>
                      <div className="nle-seg-row">
                        {(["off", "light", "strong"] as const).map((mb) => (
                          <button
                            key={mb}
                            type="button"
                            className={`nle-seg-btn ${motionBlur === mb ? "is-active" : ""}`}
                            onClick={() => setMotionBlur(mb)}
                          >
                            {mb[0].toUpperCase() + mb.slice(1)}
                          </button>
                        ))}
                      </div>
                    </div>
                  </div>
                </>
              )}

              {inspectorTab === "markers" && onUpdateBookmarks && (
                <div className="nle-group">
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm nle-full-btn"
                    onClick={addBookmarkAtPlayhead}
                  >
                    <Bookmark size={12} /> Add Marker at {formatTime(displayTime, true)} (M)
                  </button>
                  {sortedBookmarks.length === 0 ? (
                    <div className="nle-empty-note">
                      No markers yet. Press <code>M</code> while watching to mark highlights.
                    </div>
                  ) : (
                    <div className="nle-marker-list">
                      {sortedBookmarks.map((bm, idx) => (
                        <div key={bm} className="nle-marker-row">
                          <button
                            type="button"
                            className="nle-marker-jump"
                            onClick={() => seekToTime(bm)}
                          >
                            <Bookmark size={11} />
                            <span>Marker {idx + 1}</span>
                            <code>{formatTime(bm, true)}</code>
                          </button>
                          <button
                            type="button"
                            className="nle-panel-icon-btn"
                            onClick={() => removeBookmarkAt(bm)}
                            data-tooltip="Delete marker"
                            data-tooltip-pos="left"
                            data-tooltip-variant="danger"
                          >
                            <X size={11} />
                          </button>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
            <div
              className={`nle-corner-grip is-right ${resizingPanel === "inspector" ? "is-resizing" : ""}`}
              onMouseDown={(e) => startPanelResize("inspector", e)}
              onDoubleClick={() => resetPanelWidth("inspector")}
              data-tooltip="Drag to resize width • Double-click to reset"
              data-tooltip-pos="top"
              data-tooltip-variant="compact"
            />
          </aside>
          <div
            className={`nle-splitter ${resizingPanel === "inspector" ? "is-resizing" : ""}`}
            role="separator"
            aria-orientation="vertical"
            aria-label="Resize Effect Controls panel"
            onMouseDown={(e) => startPanelResize("inspector", e)}
            onDoubleClick={() => resetPanelWidth("inspector")}
            data-tooltip="Drag to resize • Double-click to reset"
            data-tooltip-pos="right"
            data-tooltip-variant="compact"
          >
            <span className="nle-splitter-pill" />
          </div>
          </>
        )}

        {/* Center/Right: Clean Program Monitor */}
        <div className="nle-panel nle-monitor">
          {/* Video Canvas */}
          <div
            className="player-stage nle-monitor-stage"
            onClick={togglePlay}
            onDoubleClick={toggleFullscreen}
          >
            <div
              className={`player-aspect-frame mode-${aspectMode.replace(":", "_")}`}
              style={{ opacity: liveFadeOpacity }}
            >
              {isBlurBgMode && (
                <video
                  ref={bgVideoRef}
                  key={`bg-${clip.path}-${reloadVersion}`}
                  src={`${convertFileSrc(clip.path)}?v=${reloadVersion}`}
                  preload="auto"
                  muted
                  className="clip-video-blur-bg"
                  draggable={false}
                  aria-hidden="true"
                />
              )}
              <video
                ref={videoRef}
                key={`${clip.path}-${reloadVersion}`}
                src={`${convertFileSrc(clip.path)}?v=${reloadVersion}`}
                poster={clip.thumbnail_path ? convertFileSrc(clip.thumbnail_path) : undefined}
                autoPlay={!initialPaused}
                playsInline
                preload="auto"
                muted={useSeparatedAudio}
                className="clip-video"
                draggable={false}
                onLoadedMetadata={(e) => {
                  const d = e.currentTarget.duration;
                  if (Number.isFinite(d) && d > 0) {
                    setDuration(d);
                    setTrimEnd(d);
                    if (
                      !appliedInitialTimeRef.current &&
                      typeof initialTime === "number" &&
                      Number.isFinite(initialTime) &&
                      initialTime > 0 &&
                      initialTime < d
                    ) {
                      appliedInitialTimeRef.current = true;
                      e.currentTarget.currentTime = initialTime;
                      setDisplayTime(initialTime);
                      updateVisualPlayhead(initialTime, d);
                      onPlaybackTimeChange?.(initialTime);
                    }
                  }
                }}
                onLoadedData={() => {
                  setVideoReady(true);
                  tryImmediatePlay();
                }}
                onCanPlay={() => {
                  setVideoReady(true);
                  tryImmediatePlay();
                }}
                onPlay={() => {
                  setPlaying(true);
                  setVideoReady(true);
                  if (videoRef.current) {
                    syncBgVideo(videoRef.current.currentTime, true);
                    if (useSeparatedAudio) {
                      syncAllAudioTo(videoRef.current.currentTime, true);
                    }
                  }
                }}
                onPause={() => {
                  setPlaying(false);
                  if (videoRef.current) {
                    onPlaybackTimeChange?.(videoRef.current.currentTime);
                    syncBgVideo(videoRef.current.currentTime, false);
                    if (useSeparatedAudio) {
                      syncAllAudioTo(videoRef.current.currentTime, false);
                    }
                  }
                }}
                onTimeUpdate={(e) => {
                  const t = e.currentTarget.currentTime;
                  onPlaybackTimeChange?.(t);
                  if (isBlurBgMode) syncBgVideo(t);
                  if (!useSeparatedAudio) return;
                  // Only correct separated audio drift if >350ms to avoid micro-stutters
                  audioRefs.current.forEach((el) => {
                    if (el && Math.abs(el.currentTime - t) > 0.35) {
                      el.currentTime = t;
                    }
                  });
                }}
                onEnded={() => {
                  const v = videoRef.current;
                  const start = trimStart > 0.05 ? trimStart : 0;
                  if (loopEnabled && v) {
                    v.currentTime = start;
                    updateVisualPlayhead(start, duration);
                    syncBgVideo(start, true);
                    if (useSeparatedAudio) {
                      audioRefs.current.forEach((el) => {
                        if (!el) return;
                        el.currentTime = start;
                        el.play().catch(() => {});
                      });
                    }
                    v.play().catch(() => {});
                  } else {
                    setPlaying(false);
                    syncBgVideo(start, false);
                    if (useSeparatedAudio) syncAllAudioTo(start, false);
                  }
                }}
                onError={() => {
                  if (reloadVersion < 2) {
                    setTimeout(() => setReloadVersion((v) => v + 1), 350);
                  }
                }}
              />
              {hasCaption && (
                <div
                  className={`editor-caption-preview pos-${captionPosition}`}
                  style={{
                    color: captionColor,
                    fontSize: `${Math.round(captionSize * 0.56)}px`,
                  }}
                >
                  {captionText}
                </div>
              )}
            </div>
            {tracks.length > 1 &&
              tracks.map((t, i) =>
                t.audio_path ? (
                  <audio
                    key={`${clip.path}-${t.index}-${reloadVersion}`}
                    ref={(el) => {
                      audioRefs.current[i] = el;
                    }}
                    src={`${convertFileSrc(t.audio_path)}?v=${reloadVersion}`}
                    preload={useSeparatedAudio || videoReady ? "auto" : "metadata"}
                    onCanPlay={(e) => {
                      if (!useSeparatedAudio) return;
                      const v = videoRef.current;
                      if (!v) return;
                      const el = e.currentTarget;
                      if (Math.abs(el.currentTime - v.currentTime) > 0.08) {
                        try {
                          el.currentTime = v.currentTime;
                        } catch {}
                      }
                      if (!v.paused && el.paused) {
                        el.play().catch(() => {});
                      }
                    }}
                  />
                ) : null
              )}
          </div>

          {/* Monitor Transport Footer */}
          <div className="nle-monitor-footer">
            <span
              className="nle-timecode is-current"
              data-tooltip="Current playhead time"
              data-tooltip-variant="compact"
            >
              {formatTime(displayTime, true)}
            </span>

            <div className="nle-transport-center">
              <button
                type="button"
                className="nle-tbtn nle-tbtn-mark"
                onClick={markInAtPlayhead}
                data-tooltip="Mark In"
                data-tooltip-kbd="I"
              >
                {"{"}
              </button>
              <button
                type="button"
                className="nle-tbtn nle-tbtn-mark"
                onClick={markOutAtPlayhead}
                data-tooltip="Mark Out"
                data-tooltip-kbd="O"
              >
                {"}"}
              </button>
              <span className="nle-tsep" />
              <button
                type="button"
                className="nle-tbtn"
                onClick={() => seekToTime((videoRef.current?.currentTime ?? 0) - 0.5)}
                data-tooltip="Step back 0.5s • Shift for 1 frame"
                data-tooltip-kbd="←"
                data-tooltip-variant="info"
              >
                <SkipBack size={13} />
              </button>
              <button
                type="button"
                className="nle-tbtn is-play"
                onClick={togglePlay}
                data-tooltip={playing ? "Pause" : "Play"}
                data-tooltip-kbd="Space"
                data-tooltip-variant="accent"
              >
                {playing ? <Pause size={14} /> : <Play size={14} fill="currentColor" />}
              </button>
              <button
                type="button"
                className="nle-tbtn"
                onClick={() => seekToTime((videoRef.current?.currentTime ?? 0) + 0.5)}
                data-tooltip="Step forward 0.5s • Shift for 1 frame"
                data-tooltip-kbd="→"
                data-tooltip-variant="info"
              >
                <SkipForward size={13} />
              </button>
              <span className="nle-tsep" />
              <button
                type="button"
                className={`nle-tbtn ${loopEnabled ? "is-active" : ""}`}
                onClick={() => setLoopEnabled((v) => !v)}
                data-tooltip={loopEnabled ? "Loop On" : "Loop Off"}
                data-tooltip-kbd="L"
                data-tooltip-variant={loopEnabled ? "accent" : "default"}
              >
                <Repeat size={13} />
              </button>
              {onUpdateBookmarks && (
                <>
                  <button
                    type="button"
                    className={`nle-tbtn ${sortedBookmarks.length > 0 ? "is-bookmark" : ""}`}
                    onClick={addBookmarkAtPlayhead}
                    data-tooltip="Add Marker at playhead"
                    data-tooltip-kbd="M"
                  >
                    <Bookmark size={13} />
                  </button>
                  {sortedBookmarks.length > 0 && (
                    <>
                      <button
                        type="button"
                        className="nle-tbtn"
                        onClick={() => jumpToBookmark(-1)}
                        data-tooltip="Previous Marker"
                        data-tooltip-kbd="["
                      >
                        <ChevronLeft size={13} />
                      </button>
                      <button
                        type="button"
                        className="nle-tbtn"
                        onClick={() => jumpToBookmark(1)}
                        data-tooltip="Next Marker"
                        data-tooltip-kbd="]"
                      >
                        <ChevronRight size={13} />
                      </button>
                    </>
                  )}
                </>
              )}
            </div>

            <div className="nle-monitor-footer-right">
              <span
                className="nle-timecode is-duration"
                data-tooltip="Total clip duration"
                data-tooltip-variant="compact"
              >
                {formatTime(duration, true)}
              </span>
              <button
                type="button"
                className="nle-tbtn"
                data-tooltip={isFullscreen ? "Exit Fullscreen" : "Fullscreen"}
                data-tooltip-kbd="F"
                data-tooltip-pos="left"
                onClick={toggleFullscreen}
              >
                {isFullscreen ? <Minimize2 size={13} /> : <Maximize2 size={13} />}
              </button>
            </div>
          </div>
        </div>
      </div>

      {/* Bottom Docked Timeline: Timecode Ruler + Separated Audio Tracks */}
      <div className="timeline-shell">
        <div className={`timeline-split ${audioCollapsed ? "is-audio-collapsed" : ""}`}>
          {/* Left: Track Headers (Ruler + A1..An) */}
          <div
            className="timeline-sidebars"
            style={{ width: timelineSidebarWidth }}
          >
            <div className="lane-sidebar lane-sidebar-scrubber">
              <div className="lane-scrubber-row">
                <span className="nle-ruler-timecode">{formatTime(displayTime, true)}</span>
                {tracks.length > 0 && (
                  <button
                    type="button"
                    className="lane-collapse-btn"
                    onClick={() => setAudioCollapsed((v) => !v)}
                    data-tooltip={audioCollapsed ? "Show audio tracks" : "Hide audio tracks"}
                    data-tooltip-pos="top"
                    data-tooltip-variant="compact"
                    aria-expanded={!audioCollapsed}
                  >
                    <span>Audio ({tracks.length})</span>
                    <ChevronDown
                      size={12}
                      className={`custom-select-chevron ${!audioCollapsed ? "is-open" : ""}`}
                    />
                  </button>
                )}
              </div>
            </div>
            {tracks.map((track, idx) => {
              const state = mix[track.index] ?? {
                volume: 1,
                muted: false,
                solo: false,
              };
              const volPct = Math.round((state.muted ? 0 : state.volume) * 100);
              const displayTitle = formatTrackDisplayTitle(track.title);
              return (
                <div key={track.index} className="lane-sidebar lane-sidebar-audio">
                  <div className="lane-title-row">
                    <span className="nle-track-badge is-audio">A{idx + 1}</span>
                    <span
                      className="lane-label"
                      data-tooltip={displayTitle}
                      data-tooltip-pos="right"
                      data-tooltip-variant="compact"
                    >
                      {displayTitle}
                    </span>
                    <span className="lane-vol-pct">{volPct}%</span>
                  </div>
                  <div className="lane-controls">
                    <button
                      type="button"
                      className={`lane-chip ${state.muted ? "is-muted" : ""}`}
                      data-tooltip={state.muted ? "Unmute track" : "Mute track"}
                      data-tooltip-variant={state.muted ? "danger" : "default"}
                      onClick={() =>
                        setMix((prev) => ({
                          ...prev,
                          [track.index]: { ...state, muted: !state.muted },
                        }))
                      }
                    >
                      {state.muted ? <VolumeX size={11} /> : <Volume2 size={11} />}
                    </button>
                    <button
                      type="button"
                      className={`lane-chip ${state.solo ? "is-solo" : ""}`}
                      data-tooltip={state.solo ? "Unsolo track" : "Solo track"}
                      data-tooltip-variant={state.solo ? "accent" : "default"}
                      onClick={() =>
                        setMix((prev) => ({
                          ...prev,
                          [track.index]: { ...state, solo: !state.solo },
                        }))
                      }
                    >
                      S
                    </button>
                    <input
                      type="range"
                      min={0}
                      max={2}
                      step={0.02}
                      value={state.volume}
                      className="lane-volume"
                      data-tooltip="Track volume • Double-click to reset"
                      data-tooltip-variant="info"
                      onDoubleClick={() =>
                        setMix((prev) => ({
                          ...prev,
                          [track.index]: { ...state, volume: 1, muted: false },
                        }))
                      }
                      onChange={(e) => {
                        const vol = Number(e.target.value);
                        setMix((prev) => ({
                          ...prev,
                          [track.index]: { ...state, volume: vol, muted: vol === 0 },
                        }));
                      }}
                    />
                  </div>
                </div>
              );
            })}
            <div
              className={`nle-timeline-resizer ${resizingPanel === "timeline" ? "is-resizing" : ""}`}
              role="separator"
              aria-orientation="vertical"
              aria-label="Resize track headers"
              onMouseDown={(e) => startPanelResize("timeline", e)}
              onDoubleClick={() => resetPanelWidth("timeline")}
              data-tooltip="Drag to resize • Double-click to reset"
              data-tooltip-pos="top"
              data-tooltip-variant="compact"
            />
          </div>

          {/* Right: Unified Track Area with Ruler, Audio Waveforms, Trim & Playhead */}
          <div
            className="timeline-tracks-area"
            ref={timelineRef}
            onMouseMove={(e) => {
              const rect = timelineRef.current?.getBoundingClientRect();
              if (!rect || rect.width <= 0 || duration <= 0) return;
              const pct = Math.max(0, Math.min(100, ((e.clientX - rect.left) / rect.width) * 100));
              setHoverTime({ pct, time: (pct / 100) * duration });
            }}
            onMouseLeave={() => setHoverTime(null)}
            onMouseDown={(e) => {
              setDragMode("scrub");
              handleTimelinePointer(e.clientX, "scrub");
            }}
          >
            {/* Timecode Ruler */}
            <div className="lane-track scrubber-track">
              <div
                ref={scrubberFillRef}
                className="scrubber-fill"
                style={{ width: "0%" }}
              />
              {duration > 0 && (
                <div className="ruler-ticks" aria-hidden="true">
                  {(() => {
                    const step =
                      duration <= 15 ? 2 : duration <= 45 ? 5 : duration <= 120 ? 15 : 30;
                    const marks: number[] = [];
                    for (let t = step; t < duration - step * 0.35; t += step) {
                      marks.push(t);
                    }
                    return marks.map((t) => (
                      <span
                        key={t}
                        className="ruler-tick"
                        style={{ left: `${(t / duration) * 100}%` }}
                      >
                        {formatTime(t)}
                      </span>
                    ));
                  })()}
                </div>
              )}
              {duration > 0 &&
                sortedBookmarks.map((bm) => (
                  <button
                    key={bm}
                    type="button"
                    className="timeline-bookmark-pin"
                    style={{ left: `${Math.min(100, Math.max(0, (bm / duration) * 100))}%` }}
                    data-tooltip={`Marker ${formatTime(bm, true)} — Click to jump, right-click to delete`}
                    data-tooltip-variant="info"
                    onMouseDown={(e) => {
                      e.stopPropagation();
                    }}
                    onClick={(e) => {
                      e.stopPropagation();
                      seekToTime(bm);
                    }}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      removeBookmarkAt(bm);
                    }}
                  />
                ))}
              {hoverTime && (
                <div
                  className="timeline-hover-tip"
                  style={{ left: `${hoverTime.pct}%` }}
                >
                  {formatTime(hoverTime.time, true)}
                </div>
              )}
            </div>

            {/* A1..An Separated Audio Waveform Rows */}
            {tracks.map((track) => {
              const state = mix[track.index] ?? {
                volume: 1,
                muted: false,
                solo: false,
              };
              const audible = !state.muted && (!anySolo || state.solo);

              return (
                <div
                  key={track.index}
                  className={`lane-track waveform-track ${
                    audible ? "" : "track-dimmed"
                  }`}
                >
                  <WaveformCanvas peaks={track.peaks} loading={loadingTracks} />
                </div>
              );
            })}

            {/* Dimmed regions outside snip range across ALL tracks */}
            <div
              className="trim-dim"
              style={{ left: 0, width: `${trimStartPct}%` }}
            />
            <div
              className="trim-dim"
              style={{ left: `${trimEndPct}%`, right: 0 }}
            />

            {/* Full-height Snip Window & Draggable Side Bars inside the track */}
            <div
              className="trim-window"
              style={{
                left: `${trimStartPct}%`,
                width: `${Math.max(0, trimEndPct - trimStartPct)}%`,
              }}
            >
              <div
                className="trim-window-mover"
                data-tooltip="Drag to slide trimmed range"
                data-tooltip-variant="compact"
                onMouseDown={(e) => {
                  e.stopPropagation();
                  windowDragRef.current = {
                    startClientX: e.clientX,
                    initStart: trimStart,
                    initEnd: trimEnd,
                  };
                  setDragMode("window");
                }}
              />
              <div
                className="trim-handle trim-handle-start"
                data-tooltip={`In: ${formatTime(trimStart, true)}`}
                data-tooltip-variant="accent"
                onMouseDown={(e) => {
                  e.stopPropagation();
                  setDragMode("start");
                }}
              >
                <span className="trim-grip" />
              </div>
              <div
                className="trim-handle trim-handle-end"
                data-tooltip={`Out: ${formatTime(trimEnd, true)}`}
                data-tooltip-variant="accent"
                onMouseDown={(e) => {
                  e.stopPropagation();
                  setDragMode("end");
                }}
              >
                <span className="trim-grip" />
              </div>
            </div>

            {/* Full-height Playhead */}
            <div
              ref={playheadRef}
              className="playhead-line"
              style={{ left: "0%" }}
            >
              <span className="playhead-knob" />
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
