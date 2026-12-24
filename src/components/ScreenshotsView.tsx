import { memo, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import {
  Camera,
  Check,
  ChevronLeft,
  ChevronRight,
  Copy,
  ExternalLink,
  Folder,
  FolderMinus,
  FolderOpen,
  FolderPlus,
  Image as ImageIcon,
  Info,
  Pencil,
  RefreshCw,
  Star,
  Trash2,
  X,
} from "lucide-react";
import type {
  EnvironmentReport,
  LibraryFolder,
  LibraryMeta,
  ScreenshotItem,
} from "../types";
import { useMarqueeSelection } from "../hooks/useMarqueeSelection";
import { useVisibleGridPaths } from "../hooks/useViewportVisibility";
import { useAnimatedMenu } from "../hooks/useAnimatedMenu";
import {
  useClampedMenuRef,
  useClampedSubmenuRef,
  useDismissContextMenu,
} from "../hooks/useViewportMenu";
import { ImageEditor } from "./ImageEditor";

interface ScreenshotsViewProps {
  report: EnvironmentReport | null;
  screenshots: ScreenshotItem[];
  totalScreenshotsCaptured?: number;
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
  screenshotsDir: string;
  screenshotShortcut: string;
  colorPickerShortcut: string;
  onRefreshScreenshots: () => void;
  onRequestScreenshotPreviews?: (paths: string[]) => void;
  onTakeScreenshot: () => Promise<void>;
  onPickColor: () => Promise<void>;
  onDeleteScreenshots: (paths: string[], useRecycleBin: boolean) => Promise<void>;
  onOpenScreenshotsFolder: () => Promise<void>;
  onCopyScreenshot: (name: string) => void;
  onScreenshotEdited: (newPath: string, replaced: boolean) => void;
  actionError: string | null;
  screenshotsLoaded?: boolean;
  initialActiveView?: string;
  onActiveViewChange?: (view: string) => void;
  restoreViewingPath?: string | null;
  restoreEditingPath?: string | null;
  onViewingChange?: (path: string | null) => void;
  onEditingChange?: (path: string | null) => void;
}

type ContextMenuState =
  | { kind: "screenshot"; x: number; y: number; screenshot: ScreenshotItem }
  | { kind: "folder"; x: number; y: number; folder: LibraryFolder }
  | { kind: "empty"; x: number; y: number };

interface FolderModalState {
  mode: "create" | "rename";
  folderId?: string;
  assignPaths?: string[];
}

function formatBytes(bytes: number): string {
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/**
 * Dedicated library page for captured screenshots, supporting multi-select,
 * marquee drag selection, context menu actions, lightbox preview, and deletion.
 */
export const ScreenshotsView = memo(function ScreenshotsView({
  report,
  screenshots,
  totalScreenshotsCaptured = 0,
  libraryMeta,
  onToggleFavorite,
  onCreateFolder,
  onRenameFolder,
  onDeleteFolder,
  onAssignToFolder,
  screenshotsDir,
  onRefreshScreenshots,
  onRequestScreenshotPreviews,
  onDeleteScreenshots,
  onOpenScreenshotsFolder,
  onCopyScreenshot,
  onScreenshotEdited,
  actionError,
  screenshotsLoaded = true,
  initialActiveView = "all",
  onActiveViewChange,
  restoreViewingPath = null,
  restoreEditingPath = null,
  onViewingChange,
  onEditingChange,
}: ScreenshotsViewProps) {
  const [viewingShot, setViewingShot] = useState<ScreenshotItem | null>(null);
  const [editingShot, setEditingShot] = useState<ScreenshotItem | null>(null);
  const attemptedRestoreShotRef = useRef(false);
  const [detailsShot, setDetailsShot] = useState<ScreenshotItem | null>(null);
  const [imgCacheBust, setImgCacheBust] = useState(0);
  const [activeView, setActiveView] = useState<"all" | "favorites" | string>(
    () => initialActiveView || "all"
  );

  useEffect(() => {
    onActiveViewChange?.(activeView);
  }, [activeView, onActiveViewChange]);

  useEffect(() => {
    if (attemptedRestoreShotRef.current) return;
    if (!restoreViewingPath && !restoreEditingPath) {
      attemptedRestoreShotRef.current = true;
      return;
    }
    if (!screenshotsLoaded) return;
    attemptedRestoreShotRef.current = true;
    if (restoreEditingPath) {
      const match = screenshots.find((s) => s.path === restoreEditingPath);
      if (match) {
        setEditingShot(match);
      } else {
        onEditingChange?.(null);
      }
    } else if (restoreViewingPath) {
      const match = screenshots.find((s) => s.path === restoreViewingPath);
      if (match) {
        setViewingShot(match);
      } else {
        onViewingChange?.(null);
      }
    }
  }, [
    screenshotsLoaded,
    screenshots,
    restoreViewingPath,
    restoreEditingPath,
    onViewingChange,
    onEditingChange,
  ]);

  useEffect(() => {
    if (!attemptedRestoreShotRef.current && (restoreViewingPath || restoreEditingPath)) return;
    onViewingChange?.(viewingShot?.path ?? null);
  }, [viewingShot, restoreViewingPath, restoreEditingPath, onViewingChange]);

  useEffect(() => {
    if (!attemptedRestoreShotRef.current && (restoreViewingPath || restoreEditingPath)) return;
    onEditingChange?.(editingShot?.path ?? null);
  }, [editingShot, restoreViewingPath, restoreEditingPath, onEditingChange]);
  const [folderModal, setFolderModal] = useState<FolderModalState | null>(null);
  const [folderNameInput, setFolderNameInput] = useState("");
  const [folderModalError, setFolderModalError] = useState<string | null>(null);
  const [savingFolder, setSavingFolder] = useState(false);
  const [pendingDeleteFolder, setPendingDeleteFolder] = useState<LibraryFolder | null>(null);
  const [deleteFolderFiles, setDeleteFolderFiles] = useState(false);
  const [deletingFolder, setDeletingFolder] = useState(false);
  const [dragOverFolderId, setDragOverFolderId] = useState<string | null>(null);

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
  const contextMenu = contextMenuState?.value ?? null;
  const contextMenuRef = useClampedMenuRef(contextMenu, contextMenuState?.key);
  const folderSubmenuRef = useClampedSubmenuRef(Boolean(folderSubmenuState), folderSubmenuState?.key);
  useDismissContextMenu(Boolean(contextMenuState && !contextMenuState.closing), () => {
    closeContextMenu();
    closeFolderSubmenu();
  });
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
  const shotFolders = useMemo(
    () => libraryMeta.folders.filter((f) => f.kind === "screenshots"),
    [libraryMeta.folders]
  );
  const folderById = useMemo(() => {
    const map = new Map<string, LibraryFolder>();
    for (const f of shotFolders) map.set(f.id, f);
    return map;
  }, [shotFolders]);

  const activeFolder =
    activeView !== "all" && activeView !== "favorites"
      ? folderById.get(activeView) ?? null
      : null;

  useEffect(() => {
    if (!screenshotsLoaded) return;
    if (activeView !== "all" && activeView !== "favorites" && !folderById.has(activeView)) {
      setActiveView("all");
    }
  }, [screenshotsLoaded, activeView, folderById]);

  const favCount = useMemo(
    () => screenshots.filter((s) => favoriteSet.has(s.path)).length,
    [screenshots, favoriteSet]
  );

  const folderCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const s of screenshots) {
      const fid = libraryMeta.folder_items[s.path];
      if (fid && folderById.has(fid)) {
        counts.set(fid, (counts.get(fid) ?? 0) + 1);
      }
    }
    return counts;
  }, [screenshots, libraryMeta.folder_items, folderById]);

  const visibleShots = useMemo(() => {
    if (activeView === "favorites") {
      return screenshots.filter((s) => favoriteSet.has(s.path));
    }
    if (activeFolder) {
      return screenshots.filter(
        (s) => libraryMeta.folder_items[s.path] === activeFolder.id
      );
    }
    return screenshots;
  }, [screenshots, activeView, activeFolder, favoriteSet, libraryMeta.folder_items]);

  // Reset rendered batch when switching tabs/folders so huge screenshot folders stay instant
  useEffect(() => {
    setRenderCount(INITIAL_RENDER_BATCH);
  }, [activeView]);

  const renderedShots = useMemo(
    () => visibleShots.slice(0, renderCount),
    [visibleShots, renderCount]
  );
  const renderedShotPaths = useMemo(
    () => renderedShots.map((s) => s.path),
    [renderedShots]
  );
  const inViewShotPaths = useVisibleGridPaths(gridRef, renderedShotPaths, !editingShot);
  const hasMoreShots = renderCount < visibleShots.length;

  // Hydrate thumbnails & dimensions strictly for cards currently near the viewport
  useEffect(() => {
    if (editingShot || !onRequestScreenshotPreviews || renderedShots.length === 0) return;
    const needed = renderedShots
      .filter(
        (s) =>
          inViewShotPaths.has(s.path) &&
          (!s.thumbnail_path || s.width === 0 || s.height === 0)
      )
      .map((s) => s.path);
    if (needed.length > 0) {
      onRequestScreenshotPreviews(needed);
    }
  }, [editingShot, renderedShots, inViewShotPaths, onRequestScreenshotPreviews]);

  // Progressive infinite scroll: load the next batch smoothly before hitting the bottom
  useEffect(() => {
    if (editingShot || !hasMoreShots) return;
    const sentinel = loadMoreRef.current;
    if (!sentinel) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setRenderCount((prev) => Math.min(prev + RENDER_BATCH_STEP, visibleShots.length));
        }
      },
      { rootMargin: "600px 0px" }
    );
    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [editingShot, hasMoreShots, visibleShots.length, renderCount]);

  const { marquee, justDraggedRef, handleMarqueeMouseDown } =
    useMarqueeSelection({
      selectedPaths,
      setSelectedPaths,
      gridRef,
    });

  useEffect(() => {
    const valid = new Set(screenshots.map((s) => s.path));
    if (viewingShot && !valid.has(viewingShot.path)) {
      setViewingShot(null);
    }
    if (editingShot && !valid.has(editingShot.path)) {
      setEditingShot(null);
    }
    setSelectedPaths((prev) => {
      const next = new Set([...prev].filter((p) => valid.has(p)));
      return next.size === prev.size ? prev : next;
    });
  }, [screenshots, viewingShot, editingShot]);

  const viewingIdx = useMemo(
    () => (viewingShot ? visibleShots.findIndex((s) => s.path === viewingShot.path) : -1),
    [viewingShot, visibleShots]
  );

  const stepViewingShot = (delta: number) => {
    if (!viewingShot || visibleShots.length <= 1) return;
    const idx = visibleShots.findIndex((s) => s.path === viewingShot.path);
    if (idx === -1) return;
    const nextIdx = idx + delta;
    if (nextIdx < 0 || nextIdx >= visibleShots.length) return;
    const nextShot = visibleShots[nextIdx];
    setViewingShot(nextShot);
    setSelectedPaths(new Set([nextShot.path]));
    lastSelectedIdxRef.current = nextIdx;
  };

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
        setFolderModal(null);
        setViewingShot(null);
        setDetailsShot(null);
        setPendingDeletePaths([]);
        if (!deletingFolder) setPendingDeleteFolder(null);
        setSelectedPaths(new Set());
        return;
      }

      if (
        isTyping ||
        editingShot ||
        detailsShot ||
        folderModal ||
        pendingDeletePaths.length > 0 ||
        Boolean(pendingDeleteFolder)
      ) {
        return;
      }

      // Lightbox arrow navigation (Right = next item / older screenshot, Left = newer)
      if (viewingShot) {
        if (e.key === "ArrowRight") {
          e.preventDefault();
          stepViewingShot(1);
        } else if (e.key === "ArrowLeft") {
          e.preventDefault();
          stepViewingShot(-1);
        }
        return;
      }

      // Grid arrow navigation + Ctrl+A select all + Enter to open
      if (visibleShots.length === 0) return;
      if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "a") {
        e.preventDefault();
        closeContextMenu();
        closeFolderSubmenu();
        setSelectedPaths(new Set(visibleShots.map((s) => s.path)));
        lastSelectedIdxRef.current = visibleShots.length - 1;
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
          lastSelectedIdxRef.current < visibleShots.length &&
          selectedPaths.has(visibleShots[lastSelectedIdxRef.current].path)
            ? lastSelectedIdxRef.current
            : visibleShots.findIndex((s) => selectedPaths.has(s.path));

        let nextIdx: number;
        if (curIdx === -1) {
          nextIdx = 0;
        } else if (e.key === "ArrowRight") {
          nextIdx = Math.min(visibleShots.length - 1, curIdx + 1);
        } else if (e.key === "ArrowLeft") {
          nextIdx = Math.max(0, curIdx - 1);
        } else if (e.key === "ArrowDown") {
          nextIdx = Math.min(visibleShots.length - 1, curIdx + cols);
        } else {
          nextIdx = Math.max(0, curIdx - cols);
        }
        const nextShot = visibleShots[nextIdx];
        setSelectedPaths(new Set([nextShot.path]));
        lastSelectedIdxRef.current = nextIdx;
        const card = gridRef.current?.querySelector<HTMLElement>(
          `[data-clip-path="${CSS.escape(nextShot.path)}"]`
        );
        card?.scrollIntoView({ block: "nearest", behavior: "smooth" });
      } else if (e.key === "Enter" && selectedPaths.size === 1) {
        const onlyPath = [...selectedPaths][0];
        const match = visibleShots.find((s) => s.path === onlyPath);
        if (match) {
          e.preventDefault();
          setViewingShot(match);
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
    viewingShot,
    editingShot,
    detailsShot,
    visibleShots,
    selectedPaths,
    folderModal,
    pendingDeletePaths.length,
    pendingDeleteFolder,
    deletingFolder,
  ]);

  const handleCardClick = (
    e: React.MouseEvent,
    shot: ScreenshotItem,
    index: number
  ) => {
    e.stopPropagation();
    closeContextMenu();
    closeFolderSubmenu();

    if (e.shiftKey && lastSelectedIdxRef.current !== null) {
      const start = Math.min(lastSelectedIdxRef.current, index);
      const end = Math.max(lastSelectedIdxRef.current, index);
      const range = visibleShots.slice(start, end + 1).map((s) => s.path);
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
        if (next.has(shot.path)) {
          next.delete(shot.path);
        } else {
          next.add(shot.path);
        }
        return next;
      });
      lastSelectedIdxRef.current = index;
      return;
    }

    setSelectedPaths(new Set([shot.path]));
    lastSelectedIdxRef.current = index;
  };

  const handleCardContextMenu = (
    e: React.MouseEvent,
    screenshot: ScreenshotItem,
    index: number
  ) => {
    e.preventDefault();
    e.stopPropagation();

    if (!selectedPaths.has(screenshot.path)) {
      setSelectedPaths(new Set([screenshot.path]));
      lastSelectedIdxRef.current = index;
    }

    closeFolderSubmenuImmediate();
    openContextMenu({ kind: "screenshot", x: e.clientX, y: e.clientY, screenshot });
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
        const beforeIds = new Set(shotFolders.map((f) => f.id));
        await onCreateFolder(trimmed);
        if (folderModal.assignPaths && folderModal.assignPaths.length > 0) {
          const fresh = await invoke<LibraryMeta>("get_library_meta");
          const created = fresh.folders.find(
            (f) => f.kind === "screenshots" && !beforeIds.has(f.id)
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

  const handleCopyScreenshot = async (shot: ScreenshotItem) => {
    try {
      await invoke("copy_screenshot_to_clipboard", { path: shot.path });
      onCopyScreenshot(shot.name);
    } catch {
      // ignore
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
      await onDeleteScreenshots(pendingDeletePaths, useRecycleBin);
      setSelectedPaths(new Set());
      setPendingDeletePaths([]);
    } finally {
      setDeleting(false);
    }
  };

  const selectedCount = selectedPaths.size;

  if (editingShot) {
    return (
      <div className="clips-view clips-editor-mode">
        <ImageEditor
          screenshot={editingShot}
          onClose={() => setEditingShot(null)}
          onSaved={(newPath, replaced) => {
            if (replaced) setImgCacheBust((v) => v + 1);
            onScreenshotEdited(newPath, replaced);
          }}
          onCopied={onCopyScreenshot}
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

      {actionError && (
        <section className="capture-bar" onClick={(e) => e.stopPropagation()}>
          <div className="error-inline">{actionError}</div>
        </section>
      )}

      {/* Screenshots Library */}
      <section className="library-section">
        <div
          className="library-header"
          onClick={(e) => e.stopPropagation()}
        >
          <div>
            <h2>{activeFolder ? activeFolder.name : "Screenshots"}</h2>
            <span className="library-count">
              {selectedCount > 0 ? (
                <>
                  <strong>{selectedCount} selected</strong> •{" "}
                </>
              ) : null}
              {visibleShots.length}{" "}
              {visibleShots.length === 1 ? "screenshot" : "screenshots"}
              {activeFolder ? (
                <> in folder</>
              ) : activeView === "favorites" ? (
                <> favorited</>
              ) : (
                <>
                  {" "}
                  in{" "}
                  <code>
                    {screenshotsDir ||
                      `${report?.clips_dir ?? "Videos/Moment"}\\Screenshots`}
                  </code>
                </>
              )}
              {Math.max(screenshots.length, totalScreenshotsCaptured) > 0 && (
                <>
                  {" "}
                  •{" "}
                  {Math.max(screenshots.length, totalScreenshotsCaptured).toLocaleString()} captured
                  total
                </>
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
            <button className="btn btn-secondary" onClick={onRefreshScreenshots}>
              <RefreshCw size={14} /> Refresh
            </button>
            <button
              className="btn btn-secondary"
              onClick={onOpenScreenshotsFolder}
            >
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
              <ChevronLeft size={13} /> All Screenshots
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
                All <span className="filter-pill-count">{screenshots.length}</span>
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
            </>
          )}
        </div>

        {/* Custom Folders Row (shown in All view) */}
        {activeView === "all" && shotFolders.length > 0 && (
          <div className="folders-grid" onClick={(e) => e.stopPropagation()}>
            {shotFolders.map((folder) => {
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
                      {count} {count === 1 ? "screenshot" : "screenshots"}
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        )}

        {visibleShots.length === 0 ? (
          <div className="empty-clips">
            {activeView === "favorites" ? (
              <>
                <Star size={32} />
                <h3>No favorite screenshots yet</h3>
                <p>
                  Click the star on any screenshot or right-click one and select{" "}
                  <strong>Favorite</strong> to pin it here.
                </p>
              </>
            ) : activeFolder ? (
              <>
                <Folder size={32} />
                <h3>This folder is empty</h3>
                <p>
                  Right-click any screenshot and choose{" "}
                  <strong>Add to Folder → {activeFolder.name}</strong>, or drag screenshots
                  onto this folder from <strong>All Screenshots</strong>.
                </p>
              </>
            ) : (
              <>
                <Camera size={32} />
                <h3>No screenshots yet</h3>
                <p>
                  Capture a screenshot with your global shortcut to save it to your library.
                </p>
              </>
            )}
          </div>
        ) : (
          <>
          <div className="clips-grid" ref={gridRef}>
            {renderedShots.map((shot, idx) => {
              const isSelected = selectedPaths.has(shot.path);
              const isFav = favoriteSet.has(shot.path);
              const isInView = inViewShotPaths.has(shot.path);
              const assignedFolderId = libraryMeta.folder_items[shot.path];
              const assignedFolder = assignedFolderId ? folderById.get(assignedFolderId) : undefined;
              return (
                <div
                  key={shot.path}
                  data-clip-path={shot.path}
                  draggable
                  onDragStart={(e) => {
                    const targets = selectedPaths.has(shot.path)
                      ? [...selectedPaths]
                      : [shot.path];
                    e.dataTransfer.setData("application/x-moment-paths", JSON.stringify(targets));
                    e.dataTransfer.effectAllowed = "move";
                  }}
                  onDragEnd={() => setDragOverFolderId(null)}
                  className={`clip-card ${isSelected ? "clip-selected" : ""}`}
                  onClick={(e) => handleCardClick(e, shot, idx)}
                  onDoubleClick={(e) => {
                    e.stopPropagation();
                    setViewingShot(shot);
                  }}
                  onContextMenu={(e) => handleCardContextMenu(e, shot, idx)}
                >
                  <div className="clip-thumb">
                    {isInView && shot.thumbnail_path ? (
                      <img
                        src={`${convertFileSrc(shot.thumbnail_path)}?v=${imgCacheBust}`}
                        alt={shot.name}
                        className="clip-thumb-img"
                        decoding="async"
                        draggable={false}
                      />
                    ) : (
                      <div className="clip-thumb-placeholder">
                        <Camera size={20} />
                      </div>
                    )}
                    <button
                      type="button"
                      className={`clip-fav-btn ${isFav ? "is-fav" : ""}`}
                      data-tooltip={isFav ? "Remove from Favorites" : "Add to Favorites"}
                      data-tooltip-variant={isFav ? "accent" : "default"}
                      onClick={(e) => {
                        e.stopPropagation();
                        onToggleFavorite([shot.path], !isFav);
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
                    {shot.width > 0 && shot.height > 0 && (
                      <span className="clip-duration">
                        {shot.width}×{shot.height}
                      </span>
                    )}
                  </div>
                  <div className="clip-meta">
                    <div
                      className="clip-name"
                      data-tooltip={shot.name}
                      data-tooltip-variant="compact"
                    >
                      {shot.name}
                    </div>
                    <div className="clip-sub">
                      <span>{shot.created_at}</span>
                      <span>{formatBytes(shot.size_bytes)}</span>
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
          {hasMoreShots && (
            <div ref={loadMoreRef} className="library-load-more">
              <span>
                Showing {renderedShots.length.toLocaleString()} of{" "}
                {visibleShots.length.toLocaleString()} screenshots
              </span>
              <button
                type="button"
                className="btn btn-secondary btn-sm"
                onClick={(e) => {
                  e.stopPropagation();
                  setRenderCount((prev) =>
                    Math.min(prev + RENDER_BATCH_STEP, visibleShots.length)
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
                  onRefreshScreenshots();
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
                  onOpenScreenshotsFolder();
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

          {contextMenu.kind === "screenshot" && (() => {
            const s = contextMenu.screenshot;
            const targets = selectedPaths.has(s.path) ? [...selectedPaths] : [s.path];
            const allFav = targets.every((p) => favoriteSet.has(p));
            const currentFolderId =
              targets.length === 1 ? libraryMeta.folder_items[s.path] : undefined;
            const anyInFolder = targets.some((p) => Boolean(libraryMeta.folder_items[p]));
            const submenuActive = Boolean(folderSubmenuState && !folderSubmenuState.closing);
            return (
              <>
                <button
                  type="button"
                  className="context-item"
                  onClick={() => {
                    closeContextMenu();
                    handleCopyScreenshot(s);
                  }}
                >
                  <Copy size={14} />
                  <span>Copy to Clipboard</span>
                </button>
                <button
                  type="button"
                  className="context-item"
                  onClick={() => handleOpenFile(s.path)}
                >
                  <ExternalLink size={14} />
                  <span>Open</span>
                </button>
                <button
                  type="button"
                  className="context-item"
                  onClick={() => {
                    setViewingShot(s);
                    closeContextMenu();
                  }}
                >
                  <ImageIcon size={14} />
                  <span>Open In Viewer</span>
                </button>
                <button
                  type="button"
                  className="context-item"
                  onClick={() => {
                    setEditingShot(s);
                    closeContextMenu();
                  }}
                >
                  <Pencil size={14} />
                  <span>Open In Editor</span>
                </button>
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
                  onMouseEnter={() => openFolderSubmenu(true)}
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
                      {shotFolders.map((f) => {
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
                      {shotFolders.length > 0 && <div className="context-divider" />}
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
                  onClick={() => handleShowInFiles(s.path)}
                >
                  <FolderOpen size={14} />
                  <span>Show In Files</span>
                </button>
                <button
                  type="button"
                  className="context-item"
                  onClick={() => {
                    closeContextMenu();
                    closeFolderSubmenu();
                    setDetailsShot(s);
                  }}
                >
                  <Info size={14} />
                  <span>Details</span>
                </button>
                <div className="context-divider" />
                <button
                  type="button"
                  className="context-item context-danger"
                  onClick={() => requestDelete(targets)}
                >
                  <Trash2 size={14} />
                  <span>
                    Delete
                    {selectedCount > 1 && selectedPaths.has(s.path)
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
                <label className="modal-field-label" htmlFor="shot-folder-name-input">
                  Folder name
                </label>
                <input
                  id="shot-folder-name-input"
                  type="text"
                  className="folder-name-input"
                  autoComplete="off"
                  spellCheck={false}
                  placeholder="e.g. Wallpapers, Memes, UI Bugs..."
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

      {/* Screenshot Lightbox Modal */}
      {viewingShot && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label={viewingShot.name}
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) {
              e.stopPropagation();
              setViewingShot(null);
            }
          }}
        >
          <div
            className="modal-card screenshot-lightbox-card"
            onMouseDown={(e) => e.stopPropagation()}
          >
            <div className="modal-header">
              <div className="modal-heading-stack">
                <h3>{viewingShot.name}</h3>
                <span className="library-count">
                  {viewingIdx >= 0 && visibleShots.length > 1 && (
                    <>
                      <strong>
                        {viewingIdx + 1} / {visibleShots.length}
                      </strong>{" "}
                      •{" "}
                    </>
                  )}
                  {viewingShot.width}×{viewingShot.height} •{" "}
                  {formatBytes(viewingShot.size_bytes)}
                </span>
              </div>
              <div className="sound-controls">
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  onClick={() => handleCopyScreenshot(viewingShot)}
                >
                  <Copy size={13} /> Copy
                </button>
                <button
                  type="button"
                  className="btn btn-secondary btn-sm"
                  onClick={() => {
                    const s = viewingShot;
                    setViewingShot(null);
                    setEditingShot(s);
                  }}
                >
                  <Pencil size={13} /> Edit
                </button>
                <button
                  type="button"
                  className="btn btn-secondary btn-sm"
                  onClick={() => handleOpenFile(viewingShot.path)}
                >
                  <ExternalLink size={13} /> Open
                </button>
                <button
                  type="button"
                  className="btn btn-danger btn-sm"
                  onClick={() => {
                    const p = viewingShot.path;
                    setViewingShot(null);
                    requestDelete([p]);
                  }}
                >
                  <Trash2 size={13} /> Delete
                </button>
                <button
                  type="button"
                  className="modal-close-btn"
                  aria-label="Close"
                  onClick={() => setViewingShot(null)}
                >
                  <X size={15} />
                </button>
              </div>
            </div>
            <div className="modal-body modal-body-lightbox">
              <div className="screenshot-lightbox-img-wrap">
                {visibleShots.length > 1 && viewingIdx > 0 && (
                  <button
                    type="button"
                    className="lightbox-nav-btn lightbox-nav-prev"
                    data-tooltip="Newer screenshot"
                    data-tooltip-kbd="Left Arrow"
                    data-tooltip-pos="right"
                    onClick={() => stepViewingShot(-1)}
                  >
                    <ChevronLeft size={20} />
                  </button>
                )}
                <img
                  src={`${convertFileSrc(viewingShot.path)}?v=${imgCacheBust}`}
                  alt={viewingShot.name}
                  className="screenshot-lightbox-img"
                />
                {visibleShots.length > 1 &&
                  viewingIdx >= 0 &&
                  viewingIdx < visibleShots.length - 1 && (
                    <button
                      type="button"
                      className="lightbox-nav-btn lightbox-nav-next"
                      data-tooltip="Previous screenshot"
                      data-tooltip-kbd="Right Arrow"
                      data-tooltip-pos="left"
                      onClick={() => stepViewingShot(1)}
                    >
                      <ChevronRight size={20} />
                    </button>
                  )}
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Screenshot Details Modal */}
      {detailsShot && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Screenshot details"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) {
              e.stopPropagation();
              setDetailsShot(null);
            }
          }}
        >
          <div className="modal-card" onMouseDown={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <div className="modal-title-group">
                <span className="modal-icon-badge">
                  <Info size={15} />
                </span>
                <h3>Screenshot Details</h3>
              </div>
              <button
                type="button"
                className="modal-close-btn"
                aria-label="Close"
                onClick={() => setDetailsShot(null)}
              >
                <X size={15} />
              </button>
            </div>
            <div className="modal-body">
              <div className="details-grid">
                <div className="detail-row">
                  <span>File</span>
                  <strong>{detailsShot.name}</strong>
                </div>
                <div className="detail-row">
                  <span>Resolution</span>
                  <strong>
                    {detailsShot.width > 0 && detailsShot.height > 0
                      ? `${detailsShot.width} × ${detailsShot.height}`
                      : "Unknown"}
                  </strong>
                </div>
                {detailsShot.width > 0 && detailsShot.height > 0 && (
                  <div className="detail-row">
                    <span>Aspect Ratio</span>
                    <strong>
                      {(() => {
                        const gcd = (a: number, b: number): number => (b === 0 ? a : gcd(b, a % b));
                        const g = gcd(detailsShot.width, detailsShot.height);
                        return `${detailsShot.width / g}:${detailsShot.height / g}`;
                      })()}
                    </strong>
                  </div>
                )}
                <div className="detail-row">
                  <span>Format</span>
                  <strong>
                    {(detailsShot.name.split(".").pop() || "Unknown").toUpperCase()}
                  </strong>
                </div>
                <div className="detail-row">
                  <span>Size</span>
                  <strong>{formatBytes(detailsShot.size_bytes)}</strong>
                </div>
                <div className="detail-row">
                  <span>Created</span>
                  <strong>{detailsShot.created_at}</strong>
                </div>
                <div className="detail-row detail-path">
                  <span>Location</span>
                  <code>{detailsShot.path}</code>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Delete Folder Confirmation Modal */}
      {pendingDeleteFolder && (() => {
        const folderItemPaths = screenshots
          .filter((s) => libraryMeta.folder_items[s.path] === pendingDeleteFolder.id)
          .map((s) => s.path);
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
                          {itemCount} {itemCount === 1 ? "screenshot" : "screenshots"}
                        </strong>{" "}
                        inside it to the Recycle Bin.
                      </>
                    ) : (
                      <>
                        This will delete the folder and permanently remove{" "}
                        <strong>
                          {itemCount} {itemCount === 1 ? "screenshot" : "screenshots"}
                        </strong>{" "}
                        from disk. This action cannot be undone.
                      </>
                    )
                  ) : (
                    <>
                      This removes the folder from your library. Any screenshots inside will stay in{" "}
                      <strong>All Screenshots</strong>.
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
                        ? `Also delete ${itemCount} ${itemCount === 1 ? "screenshot" : "screenshots"} inside this folder`
                        : "This folder has no screenshots"}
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
                        await onDeleteScreenshots(folderItemPaths, useRecycleBin);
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
                    ? `Delete Folder & ${itemCount} ${itemCount === 1 ? "File" : "Files"}`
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
                    ? "screenshot"
                    : `${pendingDeletePaths.length} screenshots`}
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
