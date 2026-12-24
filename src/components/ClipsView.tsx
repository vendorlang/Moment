import { memo, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import {
  FolderOpen,
  Folder,
  FolderPlus,
  FolderMinus,
  Trash2,
  Play,
  RefreshCw,
  Film,
  AlertCircle,
  Info,
  X,
  ExternalLink,
  Star,
  Pencil,
  ChevronLeft,
  ChevronRight,
  Check,
  Bookmark,
  Copy,
  Share2,
  Gamepad2,
} from "lucide-react";
import type {
  ClipDetails,
  ClipItem,
  EnvironmentReport,
  ExportClipResult,
  LibraryFolder,
  LibraryMeta,
  RecorderStatus,
} from "../types";
import { VideoPlayer, prefetchClipTracks } from "./VideoPlayer";
import { useMarqueeSelection } from "../hooks/useMarqueeSelection";
import { useVisibleGridPaths } from "../hooks/useViewportVisibility";
import { useAnimatedMenu } from "../hooks/useAnimatedMenu";
import {
  useClampedMenuRef,
  useClampedSubmenuRef,
  useDismissContextMenu,
} from "../hooks/useViewportMenu";

function ClipGameLogo({
  gameName,
  iconPath,
  compact = false,
}: {
  gameName: string;
  iconPath?: string | null;
  compact?: boolean;
}) {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [iconPath]);

  if (iconPath && !failed) {
    return (
      <img
        src={convertFileSrc(iconPath)}
        alt={gameName}
        data-tooltip={gameName}
        data-tooltip-variant="compact"
        className={`clip-game-icon ${compact ? "is-compact" : ""}`}
        loading="lazy"
        draggable={false}
        onError={() => setFailed(true)}
      />
    );
  }

  return (
    <span
      className={`clip-game-fallback ${compact ? "is-compact" : ""}`}
      data-tooltip={gameName}
      data-tooltip-variant="compact"
      aria-label={gameName}
    >
      <Gamepad2 size={compact ? 10 : 11} />
    </span>
  );
}

const GAME_VIEW_PREFIX = "game:";

interface ClipsViewProps {
  report: EnvironmentReport | null;
  status: RecorderStatus;
  clips: ClipItem[];
  totalClipsCaptured?: number;
  libraryMeta: LibraryMeta;
  onToggleFavorite: (paths: string[], favorite: boolean) => Promise<void>;
  onCreateFolder: (name: string) => Promise<void>;
  onRenameFolder: (folderId: string, name: string) => Promise<void>;
  onDeleteFolder: (folderId: string, folderName: string, filesDeleted?: boolean) => Promise<void>;
  onAssignToFolder: (
    paths: string[],
    folderId: string | null,
    folderName?: string
  ) => Promise<void>;
  onSetClipBookmarks?: (path: string, timestamps: number[]) => Promise<void>;
  onCopyClipToClipboard?: (path: string, name: string) => Promise<void>;
  onExportClipForDiscord?: (path: string, maxMb: number, clipName?: string) => Promise<void>;
  onClipExported?: (result: ExportClipResult, kind: "discord" | "gif") => void;
  clipShortcut: string;
  recordShortcut: string;
  bookmarkShortcut?: string;
  onRefreshClips: () => void;
  onRequestClipPreviews?: (paths: string[]) => void;
  onStartRecording: () => Promise<void>;
  onStopRecording: () => Promise<void>;
  onStartBuffer: () => Promise<void>;
  onSaveReplay: () => Promise<void>;
  onRestartRecorder: () => Promise<void>;
  onDeleteClips: (paths: string[], useRecycleBin: boolean) => Promise<void>;
  onOpenFolder: () => Promise<void>;
  onClipTrimmed: (newPath: string, replaced: boolean) => void;
  actionError: string | null;
  clipsLoaded?: boolean;
  initialActiveView?: string;
  onActiveViewChange?: (view: string) => void;
  restorePlayingClipPath?: string | null;
  restorePlayingClipTime?: number;
  onPlayingClipChange?: (path: string | null) => void;
  onPlayingClipTimeChange?: (secs: number) => void;
  onEditorBusyChange?: (busy: boolean) => void;
}

type ContextMenuState =
  | { kind: "clip"; x: number; y: number; clip: ClipItem }
  | { kind: "folder"; x: number; y: number; folder: LibraryFolder }
  | { kind: "empty"; x: number; y: number };

interface FolderModalState {
  mode: "create" | "rename";
  folderId?: string;
  assignPaths?: string[];
}

function formatDuration(secs: number | null): string {
  if (secs === null || Number.isNaN(secs)) return "--:--";
  const total = Math.round(secs);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export const ClipsView = memo(function ClipsView({
  report,
  status,
  clips,
  totalClipsCaptured = 0,
  libraryMeta,
  onToggleFavorite,
  onCreateFolder,
  onRenameFolder,
  onDeleteFolder,
  onAssignToFolder,
  onSetClipBookmarks,
  onCopyClipToClipboard,
  onExportClipForDiscord,
  onClipExported,
  bookmarkShortcut,
  onRefreshClips,
  onRequestClipPreviews,
  onRestartRecorder,
  onDeleteClips,
  onOpenFolder,
  onClipTrimmed,
  actionError,
  clipsLoaded = true,
  initialActiveView = "all",
  onActiveViewChange,
  restorePlayingClipPath = null,
  restorePlayingClipTime = 0,
  onPlayingClipChange,
  onPlayingClipTimeChange,
  onEditorBusyChange,
}: ClipsViewProps) {
  const [playingClip, setPlayingClip] = useState<ClipItem | null>(null);
  const [restoredClipMeta, setRestoredClipMeta] = useState<{
    path: string;
    time: number;
  } | null>(null);
  const attemptedRestoreClipRef = useRef(false);
  const [busy, setBusy] = useState(false);

  // Favorites & custom folders state
  const [activeView, setActiveView] = useState<"all" | "favorites" | string>(
    () => initialActiveView || "all"
  );

  useEffect(() => {
    onActiveViewChange?.(activeView);
  }, [activeView, onActiveViewChange]);

  useEffect(() => {
    if (attemptedRestoreClipRef.current) return;
    if (!restorePlayingClipPath) {
      attemptedRestoreClipRef.current = true;
      return;
    }
    if (!clipsLoaded) return;
    attemptedRestoreClipRef.current = true;
    const match = clips.find((c) => c.path === restorePlayingClipPath);
    if (match) {
      setRestoredClipMeta({ path: match.path, time: restorePlayingClipTime });
      setPlayingClip(match);
    } else {
      onPlayingClipChange?.(null);
    }
  }, [clipsLoaded, clips, restorePlayingClipPath, restorePlayingClipTime, onPlayingClipChange]);

  useEffect(() => {
    if (!attemptedRestoreClipRef.current && restorePlayingClipPath) return;
    onPlayingClipChange?.(playingClip?.path ?? null);
    if (!playingClip) {
      onPlayingClipTimeChange?.(0);
    }
  }, [playingClip, restorePlayingClipPath, onPlayingClipChange, onPlayingClipTimeChange]);
  const [folderModal, setFolderModal] = useState<FolderModalState | null>(null);
  const [folderNameInput, setFolderNameInput] = useState("");
  const [folderModalError, setFolderModalError] = useState<string | null>(null);
  const [savingFolder, setSavingFolder] = useState(false);
  const [pendingDeleteFolder, setPendingDeleteFolder] = useState<LibraryFolder | null>(null);
  const [deleteFolderFiles, setDeleteFolderFiles] = useState(false);
  const [deletingFolder, setDeletingFolder] = useState(false);
  const [dragOverFolderId, setDragOverFolderId] = useState<string | null>(null);

  // Multi-select, context menu & delete confirmation state
  const [selectedPaths, setSelectedPaths] = useState<Set<string>>(new Set());
  const lastSelectedIdxRef = useRef<number | null>(null);
  const {
    menu: contextMenuState,
    open: openContextMenu,
    close: closeContextMenu,
  } = useAnimatedMenu<ContextMenuState>();
  const {
    menu: folderSubmenuState,
    open: openFolderSubmenu,
    close: closeFolderSubmenu,
    closeImmediate: closeFolderSubmenuImmediate,
  } = useAnimatedMenu<true>(100);
  const {
    menu: discordSubmenuState,
    open: openDiscordSubmenu,
    close: closeDiscordSubmenu,
    closeImmediate: closeDiscordSubmenuImmediate,
  } = useAnimatedMenu<true>(100);
  const contextMenu = contextMenuState?.value ?? null;
  const contextMenuRef = useClampedMenuRef(contextMenu, contextMenuState?.key);
  const folderSubmenuRef = useClampedSubmenuRef(Boolean(folderSubmenuState), folderSubmenuState?.key);
  const discordSubmenuRef = useClampedSubmenuRef(Boolean(discordSubmenuState), discordSubmenuState?.key);
  useDismissContextMenu(Boolean(contextMenuState && !contextMenuState.closing), () => {
    closeContextMenu();
    closeFolderSubmenu();
    closeDiscordSubmenu();
  });
  const [detailsClip, setDetailsClip] = useState<ClipDetails | null>(null);
  const [loadingDetails, setLoadingDetails] = useState(false);
  const [pendingDeletePaths, setPendingDeletePaths] = useState<string[]>([]);
  const [deleting, setDeleting] = useState(false);
  const [useRecycleBin, setUseRecycleBin] = useState<boolean>(
    () => localStorage.getItem("moment_use_recycle_bin") !== "0"
  );
  const INITIAL_RENDER_BATCH = 24;
  const RENDER_BATCH_STEP = 24;
  const [renderCount, setRenderCount] = useState<number>(INITIAL_RENDER_BATCH);
  const gridRef = useRef<HTMLDivElement>(null);
  const loadMoreRef = useRef<HTMLDivElement>(null);

  const favoriteSet = useMemo(
    () => new Set(libraryMeta.favorites),
    [libraryMeta.favorites]
  );
  const clipFolders = useMemo(
    () => libraryMeta.folders.filter((f) => f.kind === "clips"),
    [libraryMeta.folders]
  );
  const folderById = useMemo(() => {
    const map = new Map<string, LibraryFolder>();
    for (const f of clipFolders) map.set(f.id, f);
    return map;
  }, [clipFolders]);

  const detectedGames = useMemo(() => {
    const map = new Map<string, { name: string; count: number; iconPath: string | null }>();
    for (const c of clips) {
      const name = c.game_name?.trim();
      if (!name) continue;
      const existing = map.get(name);
      if (existing) {
        existing.count += 1;
        if (!existing.iconPath && c.game_icon_path) {
          existing.iconPath = c.game_icon_path;
        }
      } else {
        map.set(name, {
          name,
          count: 1,
          iconPath: c.game_icon_path ?? null,
        });
      }
    }
    return [...map.values()].sort(
      (a, b) => b.count - a.count || a.name.localeCompare(b.name)
    );
  }, [clips]);

  const activeGame = activeView.startsWith(GAME_VIEW_PREFIX)
    ? activeView.slice(GAME_VIEW_PREFIX.length)
    : null;

  const activeFolder =
    activeView !== "all" && activeView !== "favorites" && !activeGame
      ? folderById.get(activeView) ?? null
      : null;

  useEffect(() => {
    if (!clipsLoaded) return;
    if (activeGame) {
      if (!detectedGames.some((g) => g.name === activeGame)) {
        setActiveView("all");
      }
      return;
    }
    if (activeView !== "all" && activeView !== "favorites" && !folderById.has(activeView)) {
      setActiveView("all");
    }
  }, [clipsLoaded, activeView, activeGame, detectedGames, folderById]);

  const favCount = useMemo(
    () => clips.filter((c) => favoriteSet.has(c.path)).length,
    [clips, favoriteSet]
  );

  const folderCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const c of clips) {
      const fid = libraryMeta.folder_items[c.path];
      if (fid && folderById.has(fid)) {
        counts.set(fid, (counts.get(fid) ?? 0) + 1);
      }
    }
    return counts;
  }, [clips, libraryMeta.folder_items, folderById]);

  const visibleClips = useMemo(() => {
    if (activeView === "favorites") {
      return clips.filter((c) => favoriteSet.has(c.path));
    }
    if (activeGame) {
      return clips.filter((c) => c.game_name?.trim() === activeGame);
    }
    if (activeFolder) {
      return clips.filter((c) => libraryMeta.folder_items[c.path] === activeFolder.id);
    }
    return clips;
  }, [clips, activeView, activeGame, activeFolder, favoriteSet, libraryMeta.folder_items]);

  // Reset rendered batch when switching categories/folders so huge libraries stay instant
  useEffect(() => {
    setRenderCount(INITIAL_RENDER_BATCH);
  }, [activeView]);

  const renderedClips = useMemo(
    () => visibleClips.slice(0, renderCount),
    [visibleClips, renderCount]
  );
  const renderedClipPaths = useMemo(
    () => renderedClips.map((c) => c.path),
    [renderedClips]
  );
  const inViewClipPaths = useVisibleGridPaths(gridRef, renderedClipPaths, !playingClip);
  const hasMoreClips = renderCount < visibleClips.length;

  // Hydrate thumbnails & durations strictly for cards currently near the viewport
  useEffect(() => {
    if (playingClip || !onRequestClipPreviews || renderedClips.length === 0) return;
    const needed = renderedClips
      .filter(
        (c) =>
          inViewClipPaths.has(c.path) &&
          (!c.thumbnail_path || c.duration_seconds === null)
      )
      .map((c) => c.path);
    if (needed.length > 0) {
      onRequestClipPreviews(needed);
    }
  }, [playingClip, renderedClips, inViewClipPaths, onRequestClipPreviews]);

  // Progressive infinite scroll: load the next batch smoothly before hitting the bottom
  useEffect(() => {
    if (playingClip || !hasMoreClips) return;
    const sentinel = loadMoreRef.current;
    if (!sentinel) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setRenderCount((prev) => Math.min(prev + RENDER_BATCH_STEP, visibleClips.length));
        }
      },
      { rootMargin: "600px 0px" }
    );
    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [playingClip, hasMoreClips, visibleClips.length, renderCount]);

  const { marquee, justDraggedRef, handleMarqueeMouseDown } =
    useMarqueeSelection({
      selectedPaths,
      setSelectedPaths,
      gridRef,
    });

  useEffect(() => {
    const valid = new Set(clips.map((c) => c.path));
    if (playingClip && !valid.has(playingClip.path)) {
      setPlayingClip(null);
    }
    setSelectedPaths((prev) => {
      const next = new Set([...prev].filter((p) => valid.has(p)));
      return next.size === prev.size ? prev : next;
    });
  }, [clips, playingClip]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (document.documentElement.dataset.settingsOpen === "1") return;
      const target = e.target as HTMLElement | null;
      const isTyping =
        target?.tagName === "INPUT" ||
        target?.tagName === "TEXTAREA" ||
        target?.isContentEditable;

      if (e.key === "Escape") {
        closeContextMenu();
        closeFolderSubmenu();
        closeDiscordSubmenu();
        setFolderModal(null);
        setDetailsClip(null);
        setPendingDeletePaths([]);
        if (!deletingFolder) setPendingDeleteFolder(null);
        setSelectedPaths(new Set());
        return;
      }

      if (
        isTyping ||
        playingClip ||
        folderModal ||
        detailsClip ||
        pendingDeletePaths.length > 0 ||
        Boolean(pendingDeleteFolder) ||
        visibleClips.length === 0
      ) {
        return;
      }

      if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "a") {
        e.preventDefault();
        closeContextMenu();
        closeFolderSubmenu();
        setSelectedPaths(new Set(visibleClips.map((c) => c.path)));
        lastSelectedIdxRef.current = visibleClips.length - 1;
        return;
      }

      if (
        e.key === "ArrowRight" ||
        e.key === "ArrowLeft" ||
        e.key === "ArrowDown" ||
        e.key === "ArrowUp"
      ) {
        e.preventDefault();
        closeContextMenu();
        closeFolderSubmenu();
        const cols = gridRef.current
          ? Math.max(
              1,
              window
                .getComputedStyle(gridRef.current)
                .gridTemplateColumns.split(" ")
                .filter(Boolean).length
            )
          : 1;
        const curIdx =
          lastSelectedIdxRef.current !== null &&
          lastSelectedIdxRef.current >= 0 &&
          lastSelectedIdxRef.current < visibleClips.length &&
          selectedPaths.has(visibleClips[lastSelectedIdxRef.current].path)
            ? lastSelectedIdxRef.current
            : visibleClips.findIndex((c) => selectedPaths.has(c.path));

        let nextIdx: number;
        if (curIdx === -1) {
          nextIdx = 0;
        } else if (e.key === "ArrowRight") {
          nextIdx = Math.min(visibleClips.length - 1, curIdx + 1);
        } else if (e.key === "ArrowLeft") {
          nextIdx = Math.max(0, curIdx - 1);
        } else if (e.key === "ArrowDown") {
          nextIdx = Math.min(visibleClips.length - 1, curIdx + cols);
        } else {
          nextIdx = Math.max(0, curIdx - cols);
        }
        const nextClip = visibleClips[nextIdx];
        setSelectedPaths(new Set([nextClip.path]));
        lastSelectedIdxRef.current = nextIdx;
        const card = gridRef.current?.querySelector<HTMLElement>(
          `[data-clip-path="${CSS.escape(nextClip.path)}"]`
        );
        card?.scrollIntoView({ block: "nearest", behavior: "smooth" });
      } else if (e.key === "Enter" && selectedPaths.size === 1) {
        const onlyPath = [...selectedPaths][0];
        const match = visibleClips.find((c) => c.path === onlyPath);
        if (match) {
          e.preventDefault();
          setPlayingClip(match);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [
    closeContextMenu,
    closeFolderSubmenu,
    closeDiscordSubmenu,
    playingClip,
    visibleClips,
    selectedPaths,
    folderModal,
    detailsClip,
    pendingDeletePaths.length,
    pendingDeleteFolder,
    deletingFolder,
  ]);

  const toolsReady = Boolean(report?.ffmpeg_path);

  const runAction = async (fn: () => Promise<void>) => {
    setBusy(true);
    try {
      await fn();
    } finally {
      setBusy(false);
    }
  };

  const handleCardClick = (
    e: React.MouseEvent,
    clip: ClipItem,
    index: number
  ) => {
    e.stopPropagation();
    closeContextMenu();
    closeFolderSubmenu();

    if (e.shiftKey && lastSelectedIdxRef.current !== null) {
      const start = Math.min(lastSelectedIdxRef.current, index);
      const end = Math.max(lastSelectedIdxRef.current, index);
      const range = visibleClips.slice(start, end + 1).map((c) => c.path);
      setSelectedPaths((prev) => {
        const next = new Set(e.ctrlKey || e.metaKey ? prev : []);
        range.forEach((p) => next.add(p));
        return next;
      });
      return;
    }

    if (e.ctrlKey || e.metaKey) {
      setSelectedPaths((prev) => {
        const next = new Set(prev);
        if (next.has(clip.path)) {
          next.delete(clip.path);
        } else {
          next.add(clip.path);
        }
        return next;
      });
      lastSelectedIdxRef.current = index;
      return;
    }

    setSelectedPaths(new Set([clip.path]));
    lastSelectedIdxRef.current = index;
  };

  const handleCardContextMenu = (
    e: React.MouseEvent,
    clip: ClipItem,
    index: number
  ) => {
    e.preventDefault();
    e.stopPropagation();

    if (!selectedPaths.has(clip.path)) {
      setSelectedPaths(new Set([clip.path]));
      lastSelectedIdxRef.current = index;
    }

    const x = e.clientX;
    const y = e.clientY;
    closeFolderSubmenuImmediate();
    openContextMenu({ kind: "clip", x, y, clip });
  };

  const handleFolderContextMenu = (e: React.MouseEvent, folder: LibraryFolder) => {
    e.preventDefault();
    e.stopPropagation();
    closeFolderSubmenuImmediate();
    openContextMenu({ kind: "folder", x: e.clientX, y: e.clientY, folder });
  };

  const handleEmptyContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    closeFolderSubmenuImmediate();
    openContextMenu({ kind: "empty", x: e.clientX, y: e.clientY });
  };

  const openCreateFolderModal = (assignPaths?: string[]) => {
    closeContextMenu();
    closeFolderSubmenu();
    setFolderNameInput("");
    setFolderModalError(null);
    setFolderModal({ mode: "create", assignPaths });
  };

  const openRenameFolderModal = (folder: LibraryFolder) => {
    closeContextMenu();
    setFolderNameInput(folder.name);
    setFolderModalError(null);
    setFolderModal({ mode: "rename", folderId: folder.id });
  };

  const submitFolderModal = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!folderModal) return;
    const trimmed = folderNameInput.trim();
    if (!trimmed) {
      setFolderModalError("Please enter a folder name.");
      return;
    }
    setSavingFolder(true);
    setFolderModalError(null);
    try {
      if (folderModal.mode === "create") {
        const beforeIds = new Set(clipFolders.map((f) => f.id));
        await onCreateFolder(trimmed);
        if (folderModal.assignPaths && folderModal.assignPaths.length > 0) {
          const fresh = await invoke<LibraryMeta>("get_library_meta");
          const created = fresh.folders.find(
            (f) => f.kind === "clips" && !beforeIds.has(f.id)
          );
          if (created) {
            await onAssignToFolder(folderModal.assignPaths, created.id, created.name);
          }
        }
      } else if (folderModal.folderId) {
        await onRenameFolder(folderModal.folderId, trimmed);
      }
      setFolderModal(null);
    } catch (err) {
      setFolderModalError(String(err));
    } finally {
      setSavingFolder(false);
    }
  };

  const handleOpenFile = async (path: string) => {
    closeContextMenu();
    try {
      await invoke("open_clip_file", { path });
    } catch {
      // Handled silently if opener fails
    }
  };

  const handleShowInFiles = async (path: string) => {
    closeContextMenu();
    try {
      await invoke("show_clip_in_files", { path });
    } catch {
      // Handled silently if Explorer fails
    }
  };

  const handleOpenDetails = async (path: string) => {
    closeContextMenu();
    setLoadingDetails(true);
    try {
      const details = await invoke<ClipDetails>("get_clip_details", { path });
      setDetailsClip(details);
    } finally {
      setLoadingDetails(false);
    }
  };

  const requestDelete = (targets: string[]) => {
    closeContextMenu();
    if (targets.length > 0) {
      setPendingDeletePaths(targets);
    }
  };

  const confirmDelete = async () => {
    if (pendingDeletePaths.length === 0) return;
    setDeleting(true);
    try {
      await onDeleteClips(pendingDeletePaths, useRecycleBin);
      setSelectedPaths(new Set());
      setPendingDeletePaths([]);
    } finally {
      setDeleting(false);
    }
  };

  const handleContextDelete = (fallbackClip: ClipItem) => {
    const targets = selectedPaths.has(fallbackClip.path)
      ? [...selectedPaths]
      : [fallbackClip.path];
    requestDelete(targets);
  };

  const selectedCount = selectedPaths.size;

  const getBookmarksForPath = (path: string): number[] => {
    const map = libraryMeta.bookmarks;
    if (!map) return [];
    if (map[path]) return map[path];
    const lower = path.toLowerCase();
    const key = Object.keys(map).find((k) => k.toLowerCase() === lower);
    return key ? map[key] : [];
  };

  if (playingClip) {
    const activeBookmarks = getBookmarksForPath(playingClip.path);
    const isRestored = restoredClipMeta?.path === playingClip.path;
    return (
      <div className="clips-view clips-editor-mode">
        <VideoPlayer
          clip={playingClip}
          bookmarks={activeBookmarks}
          initialTime={isRestored ? restoredClipMeta.time : undefined}
          initialPaused={isRestored}
          onPlaybackTimeChange={onPlayingClipTimeChange}
          onBusyChange={onEditorBusyChange}
          onUpdateBookmarks={
            onSetClipBookmarks
              ? (next) => {
                  onSetClipBookmarks(playingClip.path, next);
                }
              : undefined
          }
          onCopyClip={
            onCopyClipToClipboard
              ? () => {
                  onCopyClipToClipboard(playingClip.path, playingClip.name);
                }
              : undefined
          }
          onExported={onClipExported}
          onClose={() => {
            setRestoredClipMeta(null);
            setPlayingClip(null);
          }}
          onTrimmed={onClipTrimmed}
        />
      </div>
    );
  }

  return (
    <div
      className="clips-view"
      onMouseDown={handleMarqueeMouseDown}
      onContextMenu={handleEmptyContextMenu}
      onClick={() => {
        if (justDraggedRef.current) return;
        setSelectedPaths(new Set());
        closeContextMenu();
        closeFolderSubmenu();
      }}
    >
      {marquee && (
        <div
          className="marquee-select-box"
          style={{
            left: marquee.left,
            top: marquee.top,
            width: marquee.width,
            height: marquee.height,
          }}
        />
      )}
      {(!toolsReady || actionError || status.last_error) && (
        <section className="capture-bar" onClick={(e) => e.stopPropagation()}>
          {!toolsReady && (
            <div className="capture-status">
              <span className="warn-pill">
                <AlertCircle size={13} /> Clip tools missing — install in Settings → Advanced
              </span>
            </div>
          )}
          {(actionError || status.last_error) && (() => {
            const errMsg = actionError ?? status.last_error ?? "";
            const isAlreadyActive = errMsg.toLowerCase().includes("already active");
            return (
              <div className="error-inline">
                <span>{errMsg}</span>
                {isAlreadyActive && (
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    disabled={busy}
                    onClick={() => runAction(onRestartRecorder)}
                  >
                    <RefreshCw size={13} className={busy ? "spin" : ""} /> Restart Recorder
                  </button>
                )}
              </div>
            );
          })()}
        </section>
      )}

      {/* Clips Library */}
      <section className="library-section">
        <div
          className="library-header"
          onClick={(e) => e.stopPropagation()}
        >
          <div>
            <h2>{activeFolder ? activeFolder.name : "Clips"}</h2>
            <span className="library-count">
              {selectedCount > 0 ? (
                <>
                  <strong>{selectedCount} selected</strong> •{" "}
                </>
              ) : null}
              {visibleClips.length} {visibleClips.length === 1 ? "clip" : "clips"}
              {activeFolder ? (
                <> in folder</>
              ) : activeView === "favorites" ? (
                <> favorited</>
              ) : activeGame ? (
                <> from {activeGame}</>
              ) : (
                <>
                  {" "}
                  in <code>{report?.clips_dir ?? "Videos/Moment"}</code>
                </>
              )}
              {Math.max(clips.length, totalClipsCaptured) > 0 && (
                <> • {Math.max(clips.length, totalClipsCaptured).toLocaleString()} captured total</>
              )}
            </span>
          </div>
          <div className="library-actions">
            {selectedCount > 0 && (
              <>
                <button
                  className="btn btn-secondary"
                  onClick={() => {
                    const targets = [...selectedPaths];
                    const allFav = targets.every((p) => favoriteSet.has(p));
                    onToggleFavorite(targets, !allFav);
                  }}
                >
                  <Star
                    size={14}
                    fill={[...selectedPaths].every((p) => favoriteSet.has(p)) ? "currentColor" : "none"}
                  />{" "}
                  {[...selectedPaths].every((p) => favoriteSet.has(p)) ? "Unfavorite" : "Favorite"}
                </button>
                <button
                  className="btn btn-danger"
                  onClick={() => requestDelete([...selectedPaths])}
                >
                  <Trash2 size={14} /> Delete ({selectedCount})
                </button>
                <button
                  className="btn btn-ghost"
                  onClick={() => setSelectedPaths(new Set())}
                >
                  Clear
                </button>
              </>
            )}
            <button
              className="btn btn-secondary"
              onClick={() => openCreateFolderModal()}
            >
              <FolderPlus size={14} /> New Folder
            </button>
            <button className="btn btn-secondary" onClick={onRefreshClips}>
              <RefreshCw size={14} /> Refresh
            </button>
            <button className="btn btn-secondary" onClick={onOpenFolder}>
              <FolderOpen size={14} /> Open Folder
            </button>
          </div>
        </div>

        {/* Filter Pills / Folder Breadcrumb */}
        <div className="library-filter-bar" onClick={(e) => e.stopPropagation()}>
          {activeFolder ? (
            <button
              type="button"
              className="filter-pill is-back"
              onClick={() => {
                setActiveView("all");
                setSelectedPaths(new Set());
              }}
            >
              <ChevronLeft size={13} /> All Clips
            </button>
          ) : (
            <>
              <button
                type="button"
                className={`filter-pill ${activeView === "all" ? "is-active" : ""}`}
                onClick={() => {
                  setActiveView("all");
                  setSelectedPaths(new Set());
                }}
              >
                All <span className="filter-pill-count">{clips.length}</span>
              </button>
              <button
                type="button"
                className={`filter-pill ${activeView === "favorites" ? "is-active" : ""}`}
                onClick={() => {
                  setActiveView("favorites");
                  setSelectedPaths(new Set());
                }}
              >
                <Star size={12} fill={activeView === "favorites" ? "currentColor" : "none"} />
                Favorites <span className="filter-pill-count">{favCount}</span>
              </button>
              {detectedGames.length > 0 && <span className="filter-bar-divider" aria-hidden="true" />}
              {detectedGames.map((game) => {
                const viewKey = `${GAME_VIEW_PREFIX}${game.name}`;
                const isActive = activeView === viewKey;
                return (
                  <button
                    key={game.name}
                    type="button"
                    className={`filter-pill filter-pill-game ${isActive ? "is-active" : ""}`}
                    onClick={() => {
                      setActiveView(isActive ? "all" : viewKey);
                      setSelectedPaths(new Set());
                    }}
                  >
                    <ClipGameLogo
                      gameName={game.name}
                      iconPath={game.iconPath}
                      compact
                    />
                    <span>{game.name}</span>
                    <span className="filter-pill-count">{game.count}</span>
                  </button>
                );
              })}
            </>
          )}
        </div>

        {/* Custom Folders Row (shown in All view) */}
        {activeView === "all" && clipFolders.length > 0 && (
          <div className="folders-grid" onClick={(e) => e.stopPropagation()}>
            {clipFolders.map((folder) => {
              const count = folderCounts.get(folder.id) ?? 0;
              const isDropTarget = dragOverFolderId === folder.id;
              return (
                <div
                  key={folder.id}
                  className={`folder-card ${isDropTarget ? "is-drop-target" : ""}`}
                  onClick={() => {
                    setActiveView(folder.id);
                    setSelectedPaths(new Set());
                  }}
                  onContextMenu={(e) => handleFolderContextMenu(e, folder)}
                  onDragOver={(e) => {
                    e.preventDefault();
                    e.dataTransfer.dropEffect = "move";
                    if (dragOverFolderId !== folder.id) setDragOverFolderId(folder.id);
                  }}
                  onDragLeave={() => {
                    if (dragOverFolderId === folder.id) setDragOverFolderId(null);
                  }}
                  onDrop={(e) => {
                    e.preventDefault();
                    setDragOverFolderId(null);
                    const raw = e.dataTransfer.getData("application/x-moment-paths");
                    if (!raw) return;
                    try {
                      const paths: string[] = JSON.parse(raw);
                      if (paths.length > 0) {
                        onAssignToFolder(paths, folder.id, folder.name);
                      }
                    } catch {
                      // ignore
                    }
                  }}
                >
                  <div className="folder-card-icon">
                    <Folder size={18} />
                  </div>
                  <div className="folder-card-info">
                    <div
                      className="folder-card-name"
                      data-tooltip={folder.name}
                      data-tooltip-variant="compact"
                    >
                      {folder.name}
                    </div>
                    <div className="folder-card-count">
                      {count} {count === 1 ? "clip" : "clips"}
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        )}

        {visibleClips.length === 0 ? (
          <div className="empty-clips">
            {activeView === "favorites" ? (
              <>
                <Star size={32} />
                <h3>No favorite clips yet</h3>
                <p>
                  Click the star on any clip or right-click a clip and select{" "}
                  <strong>Favorite</strong> to pin your best moments here.
                </p>
              </>
            ) : activeFolder ? (
              <>
                <Folder size={32} />
                <h3>This folder is empty</h3>
                <p>
                  Right-click any clip and choose <strong>Add to Folder → {activeFolder.name}</strong>,
                  or drag clips onto this folder from <strong>All Clips</strong>.
                </p>
              </>
            ) : (
              <>
                <Film size={32} />
                <h3>No clips yet</h3>
                <p>
                  Capture instant replays or recordings with your global shortcuts
                  to see them here.
                </p>
              </>
            )}
          </div>
        ) : (
          <>
          <div className="clips-grid" ref={gridRef}>
            {renderedClips.map((clip, index) => {
              const isSelected = selectedPaths.has(clip.path);
              const isFav = favoriteSet.has(clip.path);
              const isInView = inViewClipPaths.has(clip.path);
              const assignedFolderId = libraryMeta.folder_items[clip.path];
              const assignedFolder = assignedFolderId ? folderById.get(assignedFolderId) : undefined;
              return (
                <div
                  key={clip.path}
                  data-clip-path={clip.path}
                  draggable
                  onDragStart={(e) => {
                    const targets = selectedPaths.has(clip.path)
                      ? [...selectedPaths]
                      : [clip.path];
                    e.dataTransfer.setData("application/x-moment-paths", JSON.stringify(targets));
                    e.dataTransfer.effectAllowed = "move";
                  }}
                  onDragEnd={() => setDragOverFolderId(null)}
                  className={`clip-card ${isSelected ? "clip-selected" : ""}`}
                  onClick={(e) => handleCardClick(e, clip, index)}
                  onDoubleClick={(e) => {
                    e.stopPropagation();
                    setPlayingClip(clip);
                  }}
                  onContextMenu={(e) => handleCardContextMenu(e, clip, index)}
                >
                  <div className="clip-thumb">
                    {isInView && clip.thumbnail_path && (
                      <img
                        src={convertFileSrc(clip.thumbnail_path)}
                        alt={clip.name}
                        className="clip-thumb-img"
                        decoding="async"
                        draggable={false}
                      />
                    )}
                    <button
                      type="button"
                      className={`clip-fav-btn ${isFav ? "is-fav" : ""}`}
                      data-tooltip={isFav ? "Remove from Favorites" : "Add to Favorites"}
                      data-tooltip-variant={isFav ? "accent" : "default"}
                      onClick={(e) => {
                        e.stopPropagation();
                        onToggleFavorite([clip.path], !isFav);
                      }}
                    >
                      <Star size={13} fill={isFav ? "currentColor" : "none"} />
                    </button>
                    {!activeFolder && assignedFolder && (
                      <span
                        className="clip-folder-badge"
                        data-tooltip={`Folder: ${assignedFolder.name}`}
                        data-tooltip-variant="compact"
                      >
                        <Folder size={10} /> {assignedFolder.name}
                      </span>
                    )}
                    <button
                      type="button"
                      className="clip-play-badge"
                      data-tooltip="Play & Edit clip"
                      data-tooltip-variant="accent"
                      onMouseDown={() => prefetchClipTracks(clip.path)}
                      onClick={(e) => {
                        e.stopPropagation();
                        setPlayingClip(clip);
                      }}
                    >
                      <Play size={18} fill="currentColor" />
                    </button>
                    <span className="clip-duration">
                      {formatDuration(clip.duration_seconds)}
                    </span>
                    {(() => {
                      const bmCount = getBookmarksForPath(clip.path).length;
                      if (bmCount === 0) return null;
                      return (
                        <span
                          className="clip-bookmark-badge"
                          data-tooltip={`${bmCount} timeline ${bmCount === 1 ? "bookmark" : "bookmarks"}`}
                          data-tooltip-kbd={bookmarkShortcut || undefined}
                          data-tooltip-variant="info"
                        >
                          <Bookmark size={10} fill="currentColor" /> {bmCount}
                        </span>
                      );
                    })()}
                  </div>
                  <div className="clip-meta">
                    <div
                      className={`clip-name ${clip.game_name ? "has-game-logo" : ""}`}
                      data-tooltip={
                        clip.game_name
                          ? `${clip.game_name} — ${clip.name}`
                          : clip.name
                      }
                      data-tooltip-variant="compact"
                    >
                      {clip.game_name && (
                        <ClipGameLogo
                          gameName={clip.game_name}
                          iconPath={clip.game_icon_path}
                        />
                      )}
                      <span className="clip-name-text">{clip.name}</span>
                    </div>
                    <div className="clip-sub">
                      <span>{clip.created_at}</span>
                      <span>{formatBytes(clip.size_bytes)}</span>
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
          {hasMoreClips && (
            <div ref={loadMoreRef} className="library-load-more">
              <span>
                Showing {renderedClips.length.toLocaleString()} of{" "}
                {visibleClips.length.toLocaleString()} clips
              </span>
              <button
                type="button"
                className="btn btn-secondary btn-sm"
                onClick={(e) => {
                  e.stopPropagation();
                  setRenderCount((prev) =>
                    Math.min(prev + RENDER_BATCH_STEP, visibleClips.length)
                  );
                }}
              >
                Load more
              </button>
            </div>
          )}
          </>
        )}
      </section>

      {/* Custom Right-Click Context Menu */}
      {contextMenuState && contextMenu && (
        <div
          ref={contextMenuRef}
          key={contextMenuState.key}
          className={`context-menu ${contextMenuState.closing ? "is-closing" : ""}`}
          style={{ left: contextMenu.x, top: contextMenu.y }}
          onClick={(e) => e.stopPropagation()}
          onContextMenu={(e) => {
            e.preventDefault();
            e.stopPropagation();
          }}
        >
          {contextMenu.kind === "empty" && (
            <>
              <button
                type="button"
                className="context-item"
                onClick={() => openCreateFolderModal()}
              >
                <FolderPlus size={14} />
                <span>Create Folder</span>
              </button>
              <button
                type="button"
                className="context-item"
                onClick={() => {
                  closeContextMenu();
                  onRefreshClips();
                }}
              >
                <RefreshCw size={14} />
                <span>Refresh</span>
              </button>
              <div className="context-divider" />
              <button
                type="button"
                className="context-item"
                onClick={() => {
                  closeContextMenu();
                  onOpenFolder();
                }}
              >
                <FolderOpen size={14} />
                <span>Open Storage Folder</span>
              </button>
            </>
          )}

          {contextMenu.kind === "folder" && (
            <>
              <button
                type="button"
                className="context-item"
                onClick={() => {
                  setActiveView(contextMenu.folder.id);
                  setSelectedPaths(new Set());
                  closeContextMenu();
                }}
              >
                <FolderOpen size={14} />
                <span>Open Folder</span>
              </button>
              <button
                type="button"
                className="context-item"
                onClick={() => openRenameFolderModal(contextMenu.folder)}
              >
                <Pencil size={14} />
                <span>Rename Folder</span>
              </button>
              <div className="context-divider" />
              <button
                type="button"
                className="context-item context-danger"
                onClick={() => {
                  const f = contextMenu.folder;
                  closeContextMenu();
                  setDeleteFolderFiles(false);
                  setPendingDeleteFolder(f);
                }}
              >
                <Trash2 size={14} />
                <span>Delete Folder</span>
              </button>
            </>
          )}

          {contextMenu.kind === "clip" && (() => {
            const c = contextMenu.clip;
            const targets = selectedPaths.has(c.path) ? [...selectedPaths] : [c.path];
            const allFav = targets.every((p) => favoriteSet.has(p));
            const currentFolderId =
              targets.length === 1 ? libraryMeta.folder_items[c.path] : undefined;
            const anyInFolder = targets.some((p) => Boolean(libraryMeta.folder_items[p]));
            const submenuActive = Boolean(folderSubmenuState && !folderSubmenuState.closing);
            const discordSubActive = Boolean(discordSubmenuState && !discordSubmenuState.closing);
            return (
              <>
                <button
                  type="button"
                  className="context-item"
                  onClick={() => handleOpenFile(c.path)}
                >
                  <ExternalLink size={14} />
                  <span>Open</span>
                </button>
                <button
                  type="button"
                  className="context-item"
                  onClick={() => {
                    setPlayingClip(c);
                    closeContextMenu();
                  }}
                >
                  <Pencil size={14} />
                  <span>Open In Editor</span>
                </button>
                {onCopyClipToClipboard && (
                  <button
                    type="button"
                    className="context-item"
                    onClick={() => {
                      closeContextMenu();
                      onCopyClipToClipboard(c.path, c.name);
                    }}
                  >
                    <Copy size={14} />
                    <span>Copy Video File</span>
                  </button>
                )}
                {onExportClipForDiscord && (
                  <div
                    className="context-submenu-wrap"
                    onMouseEnter={() => {
                      closeFolderSubmenuImmediate();
                      openDiscordSubmenu(true);
                    }}
                    onMouseLeave={() => closeDiscordSubmenu()}
                  >
                    <button
                      type="button"
                      className={`context-item context-item-sub ${discordSubActive ? "is-open" : ""}`}
                      onClick={() =>
                        discordSubActive ? closeDiscordSubmenu() : openDiscordSubmenu(true)
                      }
                    >
                      <Share2 size={14} />
                      <span>Export for Discord</span>
                      <ChevronRight size={13} style={{ marginLeft: "auto" }} />
                    </button>
                    {discordSubmenuState && (
                      <div
                        ref={discordSubmenuRef}
                        key={discordSubmenuState.key}
                        className={`context-menu context-submenu ${
                          discordSubmenuState.closing ? "is-closing" : ""
                        }`}
                      >
                        {[
                          { mb: 10, tag: "Free" },
                          { mb: 25, tag: "Basic" },
                          { mb: 50, tag: "Nitro" },
                        ].map((preset) => (
                          <button
                            key={preset.mb}
                            type="button"
                            className="context-item"
                            onClick={() => {
                              closeContextMenu();
                              closeDiscordSubmenuImmediate();
                              onExportClipForDiscord(c.path, preset.mb, c.name);
                            }}
                          >
                            <Share2 size={13} />
                            <span>Discord {preset.mb} MB</span>
                            <span className="menu-pill-tag" style={{ marginLeft: "auto" }}>
                              {preset.tag}
                            </span>
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                )}
                <button
                  type="button"
                  className="context-item"
                  onClick={() => {
                    closeContextMenu();
                    onToggleFavorite(targets, !allFav);
                  }}
                >
                  <Star size={14} fill={allFav ? "currentColor" : "none"} />
                  <span>
                    {allFav ? "Unfavorite" : "Favorite"}
                    {targets.length > 1 ? ` (${targets.length})` : ""}
                  </span>
                </button>
                <div
                  className="context-submenu-wrap"
                  onMouseEnter={() => {
                    closeDiscordSubmenuImmediate();
                    openFolderSubmenu(true);
                  }}
                  onMouseLeave={() => closeFolderSubmenu()}
                >
                  <button
                    type="button"
                    className={`context-item context-item-sub ${submenuActive ? "is-open" : ""}`}
                    onClick={() =>
                      submenuActive ? closeFolderSubmenu() : openFolderSubmenu(true)
                    }
                  >
                    <Folder size={14} />
                    <span>Add to Folder</span>
                    <ChevronRight size={13} style={{ marginLeft: "auto" }} />
                  </button>
                  {folderSubmenuState && (
                    <div
                      ref={folderSubmenuRef}
                      key={folderSubmenuState.key}
                      className={`context-menu context-submenu ${
                        folderSubmenuState.closing ? "is-closing" : ""
                      }`}
                    >
                      {clipFolders.map((f) => {
                        const isAssigned = currentFolderId === f.id;
                        return (
                          <button
                            key={f.id}
                            type="button"
                            className="context-item"
                            onClick={() => {
                              closeContextMenu();
                              closeFolderSubmenu();
                              onAssignToFolder(targets, f.id, f.name);
                            }}
                          >
                            {isAssigned ? <Check size={13} /> : <Folder size={13} />}
                            <span>{f.name}</span>
                          </button>
                        );
                      })}
                      {clipFolders.length > 0 && <div className="context-divider" />}
                      <button
                        type="button"
                        className="context-item"
                        onClick={() => openCreateFolderModal(targets)}
                      >
                        <FolderPlus size={13} />
                        <span>New Folder…</span>
                      </button>
                    </div>
                  )}
                </div>
                {anyInFolder && (
                  <button
                    type="button"
                    className="context-item"
                    onClick={() => {
                      closeContextMenu();
                      closeFolderSubmenu();
                      onAssignToFolder(targets, null);
                    }}
                  >
                    <FolderMinus size={14} />
                    <span>Remove from Folder</span>
                  </button>
                )}
                <button
                  type="button"
                  className="context-item"
                  onClick={() => handleShowInFiles(c.path)}
                >
                  <FolderOpen size={14} />
                  <span>Show In Files</span>
                </button>
                <button
                  type="button"
                  className="context-item"
                  onClick={() => handleOpenDetails(c.path)}
                >
                  <Info size={14} />
                  <span>Details</span>
                </button>
                <div className="context-divider" />
                <button
                  type="button"
                  className="context-item context-danger"
                  onClick={() => handleContextDelete(c)}
                >
                  <Trash2 size={14} />
                  <span>
                    Delete
                    {selectedCount > 1 && selectedPaths.has(c.path)
                      ? ` (${selectedCount})`
                      : ""}
                  </span>
                </button>
              </>
            );
          })()}
        </div>
      )}

      {/* Create / Rename Folder Modal */}
      {folderModal && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label={folderModal.mode === "create" ? "Create folder" : "Rename folder"}
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) {
              e.stopPropagation();
              if (!savingFolder) setFolderModal(null);
            }
          }}
        >
          <div className="modal-card" onMouseDown={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <div className="modal-title-group">
                <span className="modal-icon-badge">
                  <FolderPlus size={15} />
                </span>
                <h3>
                  {folderModal.mode === "create" ? "Create Folder" : "Rename Folder"}
                </h3>
              </div>
              <button
                type="button"
                className="modal-close-btn"
                aria-label="Close"
                disabled={savingFolder}
                onClick={() => setFolderModal(null)}
              >
                <X size={15} />
              </button>
            </div>
            <form autoComplete="off" onSubmit={submitFolderModal}>
              <div className="modal-body">
                <label className="modal-field-label" htmlFor="clip-folder-name-input">
                  Folder name
                </label>
                <input
                  id="clip-folder-name-input"
                  type="text"
                  className="folder-name-input"
                  autoComplete="off"
                  spellCheck={false}
                  placeholder="e.g. Best Plays, Funny Moments..."
                  value={folderNameInput}
                  autoFocus
                  maxLength={60}
                  onChange={(e) => {
                    setFolderNameInput(e.target.value);
                    setFolderModalError(null);
                  }}
                />
                {folderModalError && (
                  <div className="error-inline">{folderModalError}</div>
                )}
              </div>
              <div className="modal-actions">
                <button
                  type="button"
                  className="btn btn-secondary"
                  disabled={savingFolder}
                  onClick={() => setFolderModal(null)}
                >
                  Cancel
                </button>
                <button
                  type="submit"
                  className="btn btn-primary"
                  disabled={savingFolder || !folderNameInput.trim()}
                >
                  {folderModal.mode === "create" ? "Create Folder" : "Save Name"}
                </button>
              </div>
            </form>
          </div>
        </div>
      )}

      {/* Clip Details Modal */}
      {(detailsClip || loadingDetails) && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Clip details"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) {
              e.stopPropagation();
              setDetailsClip(null);
            }
          }}
        >
          <div className="modal-card" onMouseDown={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <div className="modal-title-group">
                <span className="modal-icon-badge">
                  <Info size={15} />
                </span>
                <h3>Clip Details</h3>
              </div>
              <button
                type="button"
                className="modal-close-btn"
                aria-label="Close"
                onClick={() => setDetailsClip(null)}
              >
                <X size={15} />
              </button>
            </div>
            <div className="modal-body">
              {loadingDetails || !detailsClip ? (
                <div className="loading-state">Loading metadata...</div>
              ) : (
                <div className="details-grid">
                  <div className="detail-row">
                    <span>File</span>
                    <strong>{detailsClip.name}</strong>
                  </div>
                  <div className="detail-row">
                    <span>Duration</span>
                    <strong>{formatDuration(detailsClip.duration_seconds)}</strong>
                  </div>
                  <div className="detail-row">
                    <span>Size</span>
                    <strong>{formatBytes(detailsClip.size_bytes)}</strong>
                  </div>
                  <div className="detail-row">
                    <span>Created</span>
                    <strong>{detailsClip.created_at}</strong>
                  </div>
                  <div className="detail-row">
                    <span>Resolution</span>
                    <strong>{detailsClip.resolution ?? "Unknown"}</strong>
                  </div>
                  <div className="detail-row">
                    <span>Frame Rate</span>
                    <strong>{detailsClip.fps ?? "Unknown"}</strong>
                  </div>
                  <div className="detail-row">
                    <span>Video Codec</span>
                    <strong>{detailsClip.video_codec ?? "Unknown"}</strong>
                  </div>
                  <div className="detail-row">
                    <span>Audio Codec</span>
                    <strong>{detailsClip.audio_codec ?? "None"}</strong>
                  </div>
                  <div className="detail-row detail-path">
                    <span>Location</span>
                    <code>{detailsClip.path}</code>
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>
      )}
      {/* Delete Folder Confirmation Modal */}
      {pendingDeleteFolder && (() => {
        const folderItemPaths = clips
          .filter((c) => libraryMeta.folder_items[c.path] === pendingDeleteFolder.id)
          .map((c) => c.path);
        const itemCount = folderItemPaths.length;
        const willDeleteFiles = deleteFolderFiles && itemCount > 0;
        return (
          <div
            className="modal-backdrop"
            role="dialog"
            aria-modal="true"
            aria-label="Delete folder"
            onMouseDown={(e) => {
              if (e.target === e.currentTarget) {
                e.stopPropagation();
                if (!deletingFolder) setPendingDeleteFolder(null);
              }
            }}
          >
            <div className="modal-card" onMouseDown={(e) => e.stopPropagation()}>
              <div className="modal-header">
                <div className="modal-title-group">
                  <span className="modal-icon-badge is-danger">
                    <Trash2 size={15} />
                  </span>
                  <h3>Delete &ldquo;{pendingDeleteFolder.name}&rdquo;?</h3>
                </div>
                <button
                  type="button"
                  className="modal-close-btn"
                  aria-label="Close"
                  disabled={deletingFolder}
                  onClick={() => setPendingDeleteFolder(null)}
                >
                  <X size={15} />
                </button>
              </div>
              <div className="modal-body">
                <p className="modal-warn-text">
                  {willDeleteFiles ? (
                    useRecycleBin ? (
                      <>
                        This will delete the folder and move{" "}
                        <strong>
                          {itemCount} {itemCount === 1 ? "clip" : "clips"}
                        </strong>{" "}
                        inside it to the Recycle Bin.
                      </>
                    ) : (
                      <>
                        This will delete the folder and permanently remove{" "}
                        <strong>
                          {itemCount} {itemCount === 1 ? "clip" : "clips"}
                        </strong>{" "}
                        from disk. This action cannot be undone.
                      </>
                    )
                  ) : (
                    <>
                      This removes the folder from your library. Any clips inside will stay in{" "}
                      <strong>All Clips</strong>.
                    </>
                  )}
                </p>

                <button
                  type="button"
                  role="checkbox"
                  aria-checked={willDeleteFiles}
                  disabled={deletingFolder || itemCount === 0}
                  className={`modal-check-row ${willDeleteFiles ? "is-checked is-danger" : ""}`}
                  onClick={() => setDeleteFolderFiles((v) => !v)}
                >
                  <span className={`modal-checkbox ${willDeleteFiles ? "is-checked is-danger" : ""}`}>
                    {willDeleteFiles && <Check size={12} strokeWidth={3} />}
                  </span>
                  <span className="modal-check-text">
                    <span className="modal-toggle-label">Delete files in folder too</span>
                    <span className="modal-toggle-desc">
                      {itemCount > 0
                        ? `Also delete ${itemCount} ${itemCount === 1 ? "clip" : "clips"} inside this folder`
                        : "This folder has no clips"}
                    </span>
                  </span>
                </button>

                {willDeleteFiles && (
                  <div className="modal-toggle-row">
                    <div>
                      <div className="modal-toggle-label">Move to Recycle Bin</div>
                      <div className="modal-toggle-desc">
                        Recoverable from Windows Recycle Bin instead of permanent deletion
                      </div>
                    </div>
                    <button
                      type="button"
                      role="switch"
                      aria-checked={useRecycleBin}
                      disabled={deletingFolder}
                      className={`toggle-switch ${useRecycleBin ? "is-on" : ""}`}
                      onClick={() => {
                        const next = !useRecycleBin;
                        setUseRecycleBin(next);
                        localStorage.setItem("moment_use_recycle_bin", next ? "1" : "0");
                      }}
                    >
                      <span className="toggle-thumb" />
                    </button>
                  </div>
                )}
              </div>
              <div className="modal-actions">
                <button
                  type="button"
                  className="btn btn-secondary"
                  disabled={deletingFolder}
                  onClick={() => setPendingDeleteFolder(null)}
                >
                  Cancel
                </button>
                <button
                  type="button"
                  className="btn btn-danger"
                  disabled={deletingFolder}
                  onClick={async () => {
                    if (deletingFolder) return;
                    const targetFolder = pendingDeleteFolder;
                    setDeletingFolder(true);
                    try {
                      if (willDeleteFiles) {
                        await onDeleteClips(folderItemPaths, useRecycleBin);
                      }
                      await onDeleteFolder(targetFolder.id, targetFolder.name, willDeleteFiles);
                      setPendingDeleteFolder(null);
                      setDeleteFolderFiles(false);
                    } finally {
                      setDeletingFolder(false);
                    }
                  }}
                >
                  <Trash2 size={14} />{" "}
                  {deletingFolder
                    ? "Deleting..."
                    : willDeleteFiles
                    ? `Delete Folder & ${itemCount} ${itemCount === 1 ? "Clip" : "Clips"}`
                    : "Delete Folder"}
                </button>
              </div>
            </div>
          </div>
        );
      })()}

      {/* Delete Confirmation Warning Modal */}
      {pendingDeletePaths.length > 0 && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Confirm delete"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) {
              e.stopPropagation();
              if (!deleting) setPendingDeletePaths([]);
            }
          }}
        >
          <div className="modal-card" onMouseDown={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <div className="modal-title-group">
                <span className="modal-icon-badge is-danger">
                  <Trash2 size={15} />
                </span>
                <h3>
                  Delete{" "}
                  {pendingDeletePaths.length === 1
                    ? "clip"
                    : `${pendingDeletePaths.length} clips`}
                  ?
                </h3>
              </div>
              <button
                type="button"
                className="modal-close-btn"
                aria-label="Close"
                disabled={deleting}
                onClick={() => setPendingDeletePaths([])}
              >
                <X size={15} />
              </button>
            </div>
            <div className="modal-body">
              <p className="modal-warn-text">
                {useRecycleBin ? (
                  <>
                    This will move{" "}
                    {pendingDeletePaths.length === 1
                      ? "this file"
                      : `these ${pendingDeletePaths.length} files`}{" "}
                    to the Recycle Bin.
                  </>
                ) : (
                  <>
                    This will permanently remove{" "}
                    {pendingDeletePaths.length === 1
                      ? "this file"
                      : `these ${pendingDeletePaths.length} files`}{" "}
                    from disk. This action cannot be undone.
                  </>
                )}
              </p>
              <div className="delete-file-list">
                {pendingDeletePaths.slice(0, 3).map((p) => (
                  <code key={p}>{p.split(/[\\/]/).pop()}</code>
                ))}
                {pendingDeletePaths.length > 3 && (
                  <span>+{pendingDeletePaths.length - 3} more</span>
                )}
              </div>
              <div className="modal-toggle-row">
                <div>
                  <div className="modal-toggle-label">Move to Recycle Bin</div>
                  <div className="modal-toggle-desc">
                    Recoverable from Windows Recycle Bin instead of permanent deletion
                  </div>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={useRecycleBin}
                  disabled={deleting}
                  className={`toggle-switch ${useRecycleBin ? "is-on" : ""}`}
                  onClick={() => {
                    const next = !useRecycleBin;
                    setUseRecycleBin(next);
                    localStorage.setItem("moment_use_recycle_bin", next ? "1" : "0");
                  }}
                >
                  <span className="toggle-thumb" />
                </button>
              </div>
            </div>
            <div className="modal-actions">
              <button
                type="button"
                className="btn btn-secondary"
                disabled={deleting}
                onClick={() => setPendingDeletePaths([])}
              >
                Cancel
              </button>
              <button
                type="button"
                className="btn btn-danger"
                disabled={deleting}
                onClick={confirmDelete}
              >
                <Trash2 size={14} />{" "}
                {deleting
                  ? "Deleting..."
                  : useRecycleBin
                  ? "Move to Recycle Bin"
                  : "Delete Permanently"}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
});
