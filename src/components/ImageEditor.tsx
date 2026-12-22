import { useCallback, useEffect, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import {
  ArrowLeft,
  ArrowUpRight,
  Check,
  ChevronDown,
  Circle,
  Copy,
  Crop,
  Droplets,
  Hash,
  Highlighter,
  Image as ImageIcon,
  Layers,
  Link2,
  Maximize2,
  MousePointer2,
  PanelRightClose,
  PanelRightOpen,
  Pen,
  Redo2,
  RotateCcw,
  Save,
  SlidersHorizontal,
  Square,
  Trash2,
  Type,
  Undo2,
  Unlink2,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import type { ScreenshotItem } from "../types";
import { CustomColorPicker } from "./CustomColorPicker";

interface ImageEditorProps {
  screenshot: ScreenshotItem;
  onClose: () => void;
  onSaved: (newPath: string, replaced: boolean) => void;
  onCopied: (name: string) => void;
}

type ToolId =
  | "select"
  | "arrow"
  | "rect"
  | "ellipse"
  | "pen"
  | "highlighter"
  | "text"
  | "blur"
  | "step"
  | "crop";

interface Point {
  x: number;
  y: number;
}

interface RectBox {
  x: number;
  y: number;
  w: number;
  h: number;
}

type Annotation =
  | {
      id: string;
      type: "arrow";
      x1: number;
      y1: number;
      x2: number;
      y2: number;
      color: string;
      size: number;
    }
  | {
      id: string;
      type: "rect" | "ellipse";
      x: number;
      y: number;
      w: number;
      h: number;
      color: string;
      size: number;
      filled: boolean;
    }
  | {
      id: string;
      type: "pen" | "highlighter";
      points: Point[];
      color: string;
      size: number;
    }
  | {
      id: string;
      type: "text";
      x: number;
      y: number;
      text: string;
      color: string;
      fontSize: number;
      fontFamily: string;
      textShadow: boolean;
    }
  | {
      id: string;
      type: "blur";
      x: number;
      y: number;
      w: number;
      h: number;
      mode: "pixelate" | "blur";
      strength: number;
    }
  | {
      id: string;
      type: "step";
      x: number;
      y: number;
      num: number;
      color: string;
      radius: number;
    };

interface EditorSnapshot {
  items: Annotation[];
  crop: RectBox | null;
  resize: { w: number; h: number } | null;
}

type ResizeHandleId = "tl" | "tr" | "bl" | "br" | "start" | "end" | "scale";

interface HandlePoint {
  id: ResizeHandleId;
  x: number;
  y: number;
}

const SWATCHES = [
  "#ef4444",
  "#f97316",
  "#facc15",
  "#22c55e",
  "#06b6d4",
  "#3b82f6",
  "#a855f7",
  "#ffffff",
  "#09090b",
];

let nextAnnId = 1;
const makeId = () => `ann_${nextAnnId++}_${Date.now()}`;

function normalizeRect(x1: number, y1: number, x2: number, y2: number): RectBox {
  return {
    x: Math.min(x1, x2),
    y: Math.min(y1, y2),
    w: Math.abs(x2 - x1),
    h: Math.abs(y2 - y1),
  };
}

function getAnnotationBounds(a: Annotation): RectBox {
  switch (a.type) {
    case "arrow":
      return normalizeRect(a.x1, a.y1, a.x2, a.y2);
    case "rect":
    case "ellipse":
    case "blur":
      return { x: a.x, y: a.y, w: a.w, h: a.h };
    case "pen":
    case "highlighter": {
      let minX = Infinity,
        minY = Infinity,
        maxX = -Infinity,
        maxY = -Infinity;
      for (const p of a.points) {
        if (p.x < minX) minX = p.x;
        if (p.y < minY) minY = p.y;
        if (p.x > maxX) maxX = p.x;
        if (p.y > maxY) maxY = p.y;
      }
      return {
        x: minX,
        y: minY,
        w: Math.max(10, maxX - minX),
        h: Math.max(10, maxY - minY),
      };
    }
    case "text": {
      const approxW = Math.max(40, a.text.length * a.fontSize * 0.6);
      const approxH = a.fontSize * 1.12;
      return { x: a.x, y: a.y, w: approxW, h: approxH };
    }
    case "step":
      return {
        x: a.x - a.radius,
        y: a.y - a.radius,
        w: a.radius * 2,
        h: a.radius * 2,
      };
  }
}

function rectsIntersect(a: RectBox, b: RectBox): boolean {
  return (
    a.x <= b.x + b.w &&
    a.x + a.w >= b.x &&
    a.y <= b.y + b.h &&
    a.y + a.h >= b.y
  );
}

function hitTestAnnotation(a: Annotation, pt: Point, pad: number): boolean {
  const b = getAnnotationBounds(a);
  return (
    pt.x >= b.x - pad &&
    pt.x <= b.x + b.w + pad &&
    pt.y >= b.y - pad &&
    pt.y <= b.y + b.h + pad
  );
}

function translateAnnotation(a: Annotation, dx: number, dy: number): Annotation {
  switch (a.type) {
    case "arrow":
      return { ...a, x1: a.x1 + dx, y1: a.y1 + dy, x2: a.x2 + dx, y2: a.y2 + dy };
    case "rect":
    case "ellipse":
    case "blur":
    case "text":
    case "step":
      return { ...a, x: a.x + dx, y: a.y + dy };
    case "pen":
    case "highlighter":
      return {
        ...a,
        points: a.points.map((p) => ({ x: p.x + dx, y: p.y + dy })),
      };
  }
}

function getResizeHandles(a: Annotation): HandlePoint[] {
  switch (a.type) {
    case "arrow":
      return [
        { id: "start", x: a.x1, y: a.y1 },
        { id: "end", x: a.x2, y: a.y2 },
      ];
    case "rect":
    case "ellipse":
    case "blur":
      return [
        { id: "tl", x: a.x, y: a.y },
        { id: "tr", x: a.x + a.w, y: a.y },
        { id: "bl", x: a.x, y: a.y + a.h },
        { id: "br", x: a.x + a.w, y: a.y + a.h },
      ];
    case "text":
    case "step": {
      const b = getAnnotationBounds(a);
      return [{ id: "scale", x: b.x + b.w + 6, y: b.y + b.h + 6 }];
    }
    default:
      return [];
  }
}

function resizeAnnotationWithHandle(
  orig: Annotation,
  handle: ResizeHandleId,
  pt: Point
): Annotation {
  if (orig.type === "arrow") {
    if (handle === "start") return { ...orig, x1: pt.x, y1: pt.y };
    if (handle === "end") return { ...orig, x2: pt.x, y2: pt.y };
    return orig;
  }
  if (orig.type === "rect" || orig.type === "ellipse" || orig.type === "blur") {
    const x1 = orig.x;
    const y1 = orig.y;
    const x2 = orig.x + orig.w;
    const y2 = orig.y + orig.h;
    if (handle === "tl") return { ...orig, ...normalizeRect(pt.x, pt.y, x2, y2) };
    if (handle === "tr") return { ...orig, ...normalizeRect(x1, pt.y, pt.x, y2) };
    if (handle === "bl") return { ...orig, ...normalizeRect(pt.x, y1, x2, pt.y) };
    if (handle === "br") return { ...orig, ...normalizeRect(x1, y1, pt.x, pt.y) };
    return orig;
  }
  if (orig.type === "text" && handle === "scale") {
    const nextSize = Math.round(Math.max(12, Math.min(260, pt.y - orig.y)));
    return { ...orig, fontSize: nextSize };
  }
  if (orig.type === "step" && handle === "scale") {
    const dist = Math.hypot(pt.x - orig.x, pt.y - orig.y);
    const nextRadius = Math.round(Math.max(10, Math.min(160, dist * 0.72)));
    return { ...orig, radius: nextRadius };
  }
  return orig;
}

function drawAnnotation(
  ctx: CanvasRenderingContext2D,
  sourceCanvas: HTMLCanvasElement,
  a: Annotation
) {
  ctx.save();
  if (a.type === "blur") {
    const x = Math.max(0, Math.round(a.x));
    const y = Math.max(0, Math.round(a.y));
    const w = Math.max(1, Math.round(a.w));
    const h = Math.max(1, Math.round(a.h));
    if (a.mode === "pixelate") {
      const block = Math.max(4, Math.round(a.strength));
      const sw = Math.max(1, Math.round(w / block));
      const sh = Math.max(1, Math.round(h / block));
      const tiny = document.createElement("canvas");
      tiny.width = sw;
      tiny.height = sh;
      const tCtx = tiny.getContext("2d");
      if (tCtx) {
        tCtx.imageSmoothingEnabled = true;
        tCtx.drawImage(sourceCanvas, x, y, w, h, 0, 0, sw, sh);
        ctx.imageSmoothingEnabled = false;
        ctx.drawImage(tiny, 0, 0, sw, sh, x, y, w, h);
      }
    } else {
      ctx.beginPath();
      ctx.rect(x, y, w, h);
      ctx.clip();
      ctx.filter = `blur(${Math.max(4, Math.round(a.strength * 0.85))}px)`;
      const pad = Math.round(a.strength * 2);
      ctx.drawImage(
        sourceCanvas,
        Math.max(0, x - pad),
        Math.max(0, y - pad),
        Math.min(sourceCanvas.width - Math.max(0, x - pad), w + pad * 2),
        Math.min(sourceCanvas.height - Math.max(0, y - pad), h + pad * 2),
        Math.max(0, x - pad),
        Math.max(0, y - pad),
        Math.min(sourceCanvas.width - Math.max(0, x - pad), w + pad * 2),
        Math.min(sourceCanvas.height - Math.max(0, y - pad), h + pad * 2)
      );
      ctx.filter = "none";
    }
    ctx.restore();
    return;
  }

  if (a.type === "arrow") {
    const dx = a.x2 - a.x1;
    const dy = a.y2 - a.y1;
    const len = Math.hypot(dx, dy);
    if (len < 2) {
      ctx.restore();
      return;
    }
    const angle = Math.atan2(dy, dx);
    const headLen = Math.max(14, a.size * 4.2);
    const shaftEndX = a.x2 - Math.cos(angle) * (headLen * 0.65);
    const shaftEndY = a.y2 - Math.sin(angle) * (headLen * 0.65);

    ctx.strokeStyle = a.color;
    ctx.fillStyle = a.color;
    ctx.lineWidth = a.size;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    ctx.shadowColor = "rgba(0,0,0,0.35)";
    ctx.shadowBlur = 4;

    ctx.beginPath();
    ctx.moveTo(a.x1, a.y1);
    ctx.lineTo(shaftEndX, shaftEndY);
    ctx.stroke();

    ctx.beginPath();
    ctx.moveTo(a.x2, a.y2);
    ctx.lineTo(
      a.x2 - headLen * Math.cos(angle - Math.PI / 6),
      a.y2 - headLen * Math.sin(angle - Math.PI / 6)
    );
    ctx.lineTo(
      a.x2 - headLen * Math.cos(angle + Math.PI / 6),
      a.y2 - headLen * Math.sin(angle + Math.PI / 6)
    );
    ctx.closePath();
    ctx.fill();
    ctx.restore();
    return;
  }

  if (a.type === "rect") {
    ctx.strokeStyle = a.color;
    ctx.fillStyle = a.color;
    ctx.lineWidth = a.size;
    ctx.lineJoin = "round";
    if (a.filled) {
      ctx.globalAlpha = 0.28;
      ctx.fillRect(a.x, a.y, a.w, a.h);
      ctx.globalAlpha = 1;
    }
    ctx.strokeRect(a.x, a.y, a.w, a.h);
    ctx.restore();
    return;
  }

  if (a.type === "ellipse") {
    const cx = a.x + a.w / 2;
    const cy = a.y + a.h / 2;
    const rx = Math.max(1, a.w / 2);
    const ry = Math.max(1, a.h / 2);
    ctx.strokeStyle = a.color;
    ctx.fillStyle = a.color;
    ctx.lineWidth = a.size;
    ctx.beginPath();
    ctx.ellipse(cx, cy, rx, ry, 0, 0, Math.PI * 2);
    if (a.filled) {
      ctx.globalAlpha = 0.28;
      ctx.fill();
      ctx.globalAlpha = 1;
    }
    ctx.stroke();
    ctx.restore();
    return;
  }

  if (a.type === "pen" || a.type === "highlighter") {
    if (a.points.length < 2) {
      ctx.restore();
      return;
    }
    ctx.strokeStyle = a.color;
    ctx.lineWidth = a.type === "highlighter" ? a.size * 3.8 : a.size;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    if (a.type === "highlighter") {
      ctx.globalAlpha = 0.36;
    }
    ctx.beginPath();
    ctx.moveTo(a.points[0].x, a.points[0].y);
    for (let i = 1; i < a.points.length; i++) {
      ctx.lineTo(a.points[i].x, a.points[i].y);
    }
    ctx.stroke();
    ctx.restore();
    return;
  }

  if (a.type === "text") {
    const fam = a.fontFamily || "Inter";
    ctx.font = `700 ${a.fontSize}px "${fam}", Inter, system-ui, -apple-system, sans-serif`;
    ctx.fillStyle = a.color;
    ctx.textBaseline = "top";
    if (a.textShadow !== false) {
      ctx.shadowColor = "rgba(0, 0, 0, 0.72)";
      ctx.shadowBlur = Math.max(4, a.fontSize * 0.18);
      ctx.shadowOffsetX = 0;
      ctx.shadowOffsetY = 1;
    } else {
      ctx.shadowColor = "transparent";
      ctx.shadowBlur = 0;
    }
    ctx.fillText(a.text, a.x, a.y);
    ctx.restore();
    return;
  }

  if (a.type === "step") {
    ctx.shadowColor = "rgba(0, 0, 0, 0.45)";
    ctx.shadowBlur = 6;
    ctx.fillStyle = a.color;
    ctx.beginPath();
    ctx.arc(a.x, a.y, a.radius, 0, Math.PI * 2);
    ctx.fill();

    ctx.shadowBlur = 0;
    ctx.lineWidth = Math.max(2, a.radius * 0.14);
    ctx.strokeStyle = "#ffffff";
    ctx.stroke();

    ctx.fillStyle = a.color.toLowerCase() === "#ffffff" ? "#09090b" : "#ffffff";
    ctx.font = `700 ${Math.round(a.radius * 1.15)}px Inter, system-ui, sans-serif`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText(String(a.num), a.x, a.y + 1);
    ctx.restore();
  }
}

export function ImageEditor({
  screenshot,
  onClose,
  onSaved,
  onCopied,
}: ImageEditorProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const sourceCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const [imgDims, setImgDims] = useState<{ w: number; h: number }>({
    w: screenshot.width || 1280,
    h: screenshot.height || 720,
  });
  const [loadingImg, setLoadingImg] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  // Tool & style state
  const [tool, setTool] = useState<ToolId>("arrow");
  const [color, setColor] = useState<string>("#ef4444");
  const [strokeSize, setStrokeSize] = useState<number>(5);
  const [filled, setFilled] = useState<boolean>(false);
  const [blurMode, setBlurMode] = useState<"pixelate" | "blur">("pixelate");
  const [blurStrength, setBlurStrength] = useState<number>(16);
  const [fontFamily, setFontFamily] = useState<string>("Inter");
  const [textShadow, setTextShadow] = useState<boolean>(true);
  const [systemFonts, setSystemFonts] = useState<string[]>(["Inter"]);
  const [fontMenuOpen, setFontMenuOpen] = useState(false);
  const [fontSearch, setFontSearch] = useState("");
  const fontWrapRef = useRef<HTMLDivElement>(null);

  // Zoom & middle-click pan state
  const [zoom, setZoom] = useState<number>(1);
  const [pan, setPan] = useState<Point>({ x: 0, y: 0 });
  const [isPanning, setIsPanning] = useState(false);
  const stageRef = useRef<HTMLDivElement | null>(null);
  const panCleanupRef = useRef<(() => void) | null>(null);

  // Release full-resolution offscreen/display canvas GPU buffers & active pan/resize listeners on unmount
  useEffect(() => {
    return () => {
      panCleanupRef.current?.();
      panCleanupRef.current = null;
      resizeCleanupRef.current?.();
      resizeCleanupRef.current = null;
      if (sourceCanvasRef.current) {
        sourceCanvasRef.current.width = 0;
        sourceCanvasRef.current.height = 0;
        sourceCanvasRef.current = null;
      }
      if (canvasRef.current) {
        canvasRef.current.width = 0;
        canvasRef.current.height = 0;
      }
    };
  }, []);

  // History (items + crop + resize)
  const [history, setHistory] = useState<EditorSnapshot[]>([
    { items: [], crop: null, resize: null },
  ]);
  const [historyIdx, setHistoryIdx] = useState(0);
  const current = history[historyIdx] ?? { items: [], crop: null, resize: null };

  // Inspector & inline resize state
  const [inspectorOpen, setInspectorOpen] = useState(true);
  const [inspectorWidth, setInspectorWidth] = useState<number>(() => {
    try {
      const saved = Number(localStorage.getItem("moment_image_inspector_w"));
      if (Number.isFinite(saved) && saved >= 240 && saved <= 520) return saved;
    } catch {}
    return 310;
  });
  const [resizingInspector, setResizingInspector] = useState(false);
  const workspaceRef = useRef<HTMLDivElement | null>(null);
  const resizeCleanupRef = useRef<(() => void) | null>(null);
  const [openSections, setOpenSections] = useState<{
    appearance: boolean;
    transform: boolean;
    layers: boolean;
  }>({
    appearance: true,
    transform: false,
    layers: true,
  });
  const [resizeW, setResizeW] = useState<number>(screenshot.width || 1280);
  const [resizeH, setResizeH] = useState<number>(screenshot.height || 720);
  const [resizeLock, setResizeLock] = useState(true);

  const startInspectorResize = (e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    resizeCleanupRef.current?.();
    const startX = e.clientX;
    const startW = inspectorWidth;
    const minW = 240;
    const workspaceW = workspaceRef.current?.getBoundingClientRect().width ?? 1200;
    const maxW = Math.max(minW, Math.min(520, workspaceW - 360));
    let latestW = startW;

    setResizingInspector(true);
    document.body.style.cursor = "col-resize";
    document.body.style.userSelect = "none";

    const onMove = (ev: MouseEvent) => {
      const next = Math.round(Math.max(minW, Math.min(maxW, startW - (ev.clientX - startX))));
      latestW = next;
      setInspectorWidth(next);
    };

    const cleanup = () => {
      setResizingInspector(false);
      document.body.style.cursor = "";
      document.body.style.userSelect = "";
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", cleanup);
      resizeCleanupRef.current = null;
      try {
        localStorage.setItem("moment_image_inspector_w", String(latestW));
      } catch {}
    };

    resizeCleanupRef.current = cleanup;
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", cleanup);
  };

  const resetInspectorWidth = () => {
    setInspectorWidth(310);
    try {
      localStorage.setItem("moment_image_inspector_w", "310");
    } catch {}
  };

  // Interactive draft / selection state
  const [draft, setDraft] = useState<Annotation | null>(null);
  const [draftCrop, setDraftCrop] = useState<RectBox | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [marqueeBox, setMarqueeBox] = useState<RectBox | null>(null);
  const [textInput, setTextInput] = useState<{
    id: number;
    editingAnnId?: string;
    imgX: number;
    imgY: number;
    screenX: number;
    screenY: number;
    fontSize: number;
    cssFontSize: number;
    fontFamily: string;
    textShadow: boolean;
    value: string;
  } | null>(null);
  const textInputRef = useRef<HTMLInputElement | null>(null);
  const textInputSeqRef = useRef(0);
  const dragRef = useRef<{
    startPt: Point;
    lastPt: Point;
    movingIds?: Set<string>;
    resizeId?: string;
    resizeHandle?: ResizeHandleId;
    isMarquee?: boolean;
    moved?: boolean;
    movingSnapshot?: Annotation[];
  } | null>(null);

  useEffect(() => {
    invoke<string[]>("list_system_fonts")
      .then((fonts) => {
        if (Array.isArray(fonts) && fonts.length > 0) {
          const merged = ["Inter", ...fonts.filter((f) => f !== "Inter")];
          setSystemFonts(merged);
        }
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (!fontMenuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (fontWrapRef.current && !fontWrapRef.current.contains(e.target as Node)) {
        setFontMenuOpen(false);
      }
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [fontMenuOpen]);

  const commitSnapshot = useCallback(
    (
      nextItems: Annotation[],
      nextCrop: RectBox | null,
      nextResize: { w: number; h: number } | null = current.resize
    ) => {
      setHistory((prev) => {
        let sliced = prev.slice(0, historyIdx + 1);
        sliced.push({ items: nextItems, crop: nextCrop, resize: nextResize });
        if (sliced.length > 60) {
          sliced = sliced.slice(sliced.length - 60);
        }
        setHistoryIdx(sliced.length - 1);
        return sliced;
      });
    },
    [historyIdx, current.resize]
  );

  const canUndo = historyIdx > 0;
  const canRedo = historyIdx < history.length - 1;
  const hasEdits =
    current.items.length > 0 || current.crop !== null || current.resize !== null;

  const handleUndo = useCallback(() => {
    if (!canUndo) return;
    setSelectedIds(new Set());
    setDraft(null);
    setDraftCrop(null);
    setMarqueeBox(null);
    setHistoryIdx((i) => Math.max(0, i - 1));
  }, [canUndo]);

  const handleRedo = useCallback(() => {
    if (!canRedo) return;
    setSelectedIds(new Set());
    setDraft(null);
    setDraftCrop(null);
    setMarqueeBox(null);
    setHistoryIdx((i) => Math.min(history.length - 1, i + 1));
  }, [canRedo, history.length]);

  // Load original screenshot into offscreen source canvas (zero CORS taint)
  useEffect(() => {
    let cancelled = false;
    setLoadingImg(true);
    setErrorMsg(null);
    (async () => {
      try {
        const resp = await fetch(`${convertFileSrc(screenshot.path)}?t=${Date.now()}`);
        const blob = await resp.blob();
        const bmp = await createImageBitmap(blob);
        if (cancelled) {
          bmp.close();
          return;
        }
        const off = document.createElement("canvas");
        off.width = bmp.width;
        off.height = bmp.height;
        const ctx = off.getContext("2d");
        if (ctx) ctx.drawImage(bmp, 0, 0);
        bmp.close();
        sourceCanvasRef.current = off;
        setImgDims({ w: off.width, h: off.height });
        setLoadingImg(false);
      } catch (err) {
        if (!cancelled) {
          setErrorMsg(`Failed to load screenshot: ${String(err)}`);
          setLoadingImg(false);
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [screenshot.path]);

  // Render full-resolution image + annotations onto canvas
  const renderToCanvas = useCallback(
    (
      targetCanvas: HTMLCanvasElement,
      includeOverlays: boolean,
      itemsToDraw: Annotation[],
      activeCrop: RectBox | null
    ) => {
      const src = sourceCanvasRef.current;
      if (!src) return;

      const viewX = activeCrop ? Math.round(activeCrop.x) : 0;
      const viewY = activeCrop ? Math.round(activeCrop.y) : 0;
      const viewW = activeCrop ? Math.max(1, Math.round(activeCrop.w)) : src.width;
      const viewH = activeCrop ? Math.max(1, Math.round(activeCrop.h)) : src.height;

      if (targetCanvas.width !== viewW) targetCanvas.width = viewW;
      if (targetCanvas.height !== viewH) targetCanvas.height = viewH;

      const ctx = targetCanvas.getContext("2d");
      if (!ctx) return;

      ctx.clearRect(0, 0, viewW, viewH);
      ctx.save();
      ctx.translate(-viewX, -viewY);
      ctx.drawImage(src, 0, 0);

      for (const item of itemsToDraw) {
        if (includeOverlays && textInput?.editingAnnId === item.id) continue;
        drawAnnotation(ctx, src, item);
      }

      if (includeOverlays && draft) {
        drawAnnotation(ctx, src, draft);
      }

      if (includeOverlays && selectedIds.size > 0) {
        const lw = Math.max(2, Math.round(viewW / 600));
        const r = Math.max(5, Math.round(viewW / 180));
        for (const sel of itemsToDraw) {
          if (!selectedIds.has(sel.id)) continue;
          const b = getAnnotationBounds(sel);
          ctx.save();
          ctx.strokeStyle = "#3b82f6";
          ctx.lineWidth = lw;
          ctx.setLineDash([6, 4]);
          ctx.strokeRect(b.x - 6, b.y - 6, b.w + 12, b.h + 12);
          ctx.setLineDash([]);

          // Draw resize handles when a single annotation is selected
          if (selectedIds.size === 1) {
            for (const h of getResizeHandles(sel)) {
              ctx.fillStyle = "#ffffff";
              ctx.strokeStyle = "#3b82f6";
              ctx.lineWidth = lw;
              ctx.beginPath();
              ctx.arc(h.x, h.y, r, 0, Math.PI * 2);
              ctx.fill();
              ctx.stroke();
            }
          }
          ctx.restore();
        }
      }

      if (includeOverlays && marqueeBox && (marqueeBox.w > 2 || marqueeBox.h > 2)) {
        const lw = Math.max(1.5, Math.round(viewW / 700));
        ctx.save();
        ctx.fillStyle = "rgba(59, 130, 246, 0.16)";
        ctx.strokeStyle = "#3b82f6";
        ctx.lineWidth = lw;
        ctx.fillRect(marqueeBox.x, marqueeBox.y, marqueeBox.w, marqueeBox.h);
        ctx.strokeRect(marqueeBox.x, marqueeBox.y, marqueeBox.w, marqueeBox.h);
        ctx.restore();
      }

      if (includeOverlays && draftCrop && draftCrop.w > 2 && draftCrop.h > 2) {
        ctx.save();
        ctx.fillStyle = "rgba(0, 0, 0, 0.52)";
        ctx.beginPath();
        ctx.rect(viewX, viewY, viewW, viewH);
        ctx.rect(draftCrop.x, draftCrop.y, draftCrop.w, draftCrop.h);
        ctx.fill("evenodd");
        ctx.strokeStyle = "#ffffff";
        ctx.lineWidth = Math.max(2, Math.round(viewW / 600));
        ctx.strokeRect(draftCrop.x, draftCrop.y, draftCrop.w, draftCrop.h);
        ctx.restore();
      }

      ctx.restore();
    },
    [draft, draftCrop, selectedIds, marqueeBox, textInput?.editingAnnId]
  );

  useEffect(() => {
    if (loadingImg || !canvasRef.current) return;
    renderToCanvas(canvasRef.current, true, current.items, current.crop);
  }, [loadingImg, current, draft, draftCrop, selectedIds, marqueeBox, textInput?.editingAnnId, renderToCanvas]);

  const toImagePoint = (clientX: number, clientY: number): Point | null => {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return null;
    const offsetX = current.crop ? current.crop.x : 0;
    const offsetY = current.crop ? current.crop.y : 0;
    const x = offsetX + ((clientX - rect.left) / rect.width) * canvas.width;
    const y = offsetY + ((clientY - rect.top) / rect.height) * canvas.height;
    return { x, y };
  };

  const toScreenPoint = (imgX: number, imgY: number): { x: number; y: number; scale: number } => {
    const canvas = canvasRef.current;
    if (!canvas) return { x: 0, y: 0, scale: 1 };
    const rect = canvas.getBoundingClientRect();
    const offsetX = current.crop ? current.crop.x : 0;
    const offsetY = current.crop ? current.crop.y : 0;
    // Unscaled CSS size inside .image-canvas-wrap (before wrapper's CSS scale(zoom))
    const unscaledW = zoom > 0 ? rect.width / zoom : rect.width;
    const scale = canvas.width > 0 ? unscaledW / canvas.width : 1;
    return {
      x: (imgX - offsetX) * scale,
      y: (imgY - offsetY) * scale,
      scale,
    };
  };

  // Bulk property updater for all currently selected annotations
  const applyColorChange = (nextColor: string) => {
    setColor(nextColor);
    if (selectedIds.size > 0) {
      let changed = false;
      const updated = current.items.map((a) => {
        if (!selectedIds.has(a.id) || a.type === "blur") return a;
        if (a.color === nextColor) return a;
        changed = true;
        return { ...a, color: nextColor };
      });
      if (changed) commitSnapshot(updated, current.crop);
    }
  };

  const applyFontChange = (nextFont: string) => {
    setFontFamily(nextFont);
    if (textInput) {
      setTextInput((prev) => (prev ? { ...prev, fontFamily: nextFont } : null));
    }
    if (selectedIds.size > 0) {
      let changed = false;
      const updated = current.items.map((a) => {
        if (!selectedIds.has(a.id) || a.type !== "text") return a;
        if (a.fontFamily === nextFont) return a;
        changed = true;
        return { ...a, fontFamily: nextFont };
      });
      if (changed) commitSnapshot(updated, current.crop);
    }
  };

  const applyShadowToggle = () => {
    const nextShadow = !textShadow;
    setTextShadow(nextShadow);
    if (textInput) {
      setTextInput((prev) => (prev ? { ...prev, textShadow: nextShadow } : null));
    }
    if (selectedIds.size > 0) {
      let changed = false;
      const updated = current.items.map((a) => {
        if (!selectedIds.has(a.id) || a.type !== "text") return a;
        changed = true;
        return { ...a, textShadow: nextShadow };
      });
      if (changed) commitSnapshot(updated, current.crop);
    }
  };

  const applyFillToggle = () => {
    const nextFilled = !filled;
    setFilled(nextFilled);
    if (selectedIds.size > 0) {
      let changed = false;
      const updated = current.items.map((a) => {
        if (!selectedIds.has(a.id) || (a.type !== "rect" && a.type !== "ellipse")) return a;
        changed = true;
        return { ...a, filled: nextFilled };
      });
      if (changed) commitSnapshot(updated, current.crop);
    }
  };

  const handleStageWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.14 : 1 / 1.14;
    const nextZoom = Math.max(0.25, Math.min(8, Number((zoom * factor).toFixed(3))));
    if (nextZoom === zoom) return;

    const stage = stageRef.current;
    if (stage) {
      const rect = stage.getBoundingClientRect();
      const cx = e.clientX - (rect.left + rect.width / 2);
      const cy = e.clientY - (rect.top + rect.height / 2);
      const ratio = nextZoom / zoom;
      setPan((prev) => ({
        x: cx - (cx - prev.x) * ratio,
        y: cy - (cy - prev.y) * ratio,
      }));
    }
    setZoom(nextZoom);
  };

  const handleStageMouseDown = (e: React.MouseEvent<HTMLDivElement>) => {
    if (e.button === 1) {
      e.preventDefault();
      e.stopPropagation();
      panCleanupRef.current?.();
      setIsPanning(true);
      const startX = e.clientX;
      const startY = e.clientY;
      const initPan = { ...pan };
      const onMove = (ev: MouseEvent) => {
        setPan({
          x: initPan.x + (ev.clientX - startX),
          y: initPan.y + (ev.clientY - startY),
        });
      };
      const cleanup = () => {
        setIsPanning(false);
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", cleanup);
        panCleanupRef.current = null;
      };
      panCleanupRef.current = cleanup;
      window.addEventListener("mousemove", onMove);
      window.addEventListener("mouseup", cleanup);
    }
  };

  const resetView = () => {
    setZoom(1);
    setPan({ x: 0, y: 0 });
  };

  const scaleFactor = Math.max(1, imgDims.w / 1000);

  useEffect(() => {
    if (!textInput) return;
    const id = requestAnimationFrame(() => {
      const el = textInputRef.current;
      if (el) {
        el.focus();
        el.select();
      }
    });
    return () => cancelAnimationFrame(id);
  }, [textInput?.id]);

  const commitTextInput = () => {
    if (!textInput) return;
    const val = textInput.value.trim();
    if (textInput.editingAnnId) {
      if (val) {
        commitSnapshot(
          current.items.map((a) =>
            a.id === textInput.editingAnnId && a.type === "text"
              ? {
                  ...a,
                  text: val,
                  color,
                  fontFamily: textInput.fontFamily,
                  textShadow: textInput.textShadow,
                }
              : a
          ),
          current.crop
        );
      } else {
        commitSnapshot(
          current.items.filter((a) => a.id !== textInput.editingAnnId),
          current.crop
        );
      }
    } else if (val) {
      const next: Annotation = {
        id: makeId(),
        type: "text",
        x: textInput.imgX,
        y: textInput.imgY,
        text: val,
        color,
        fontSize: textInput.fontSize,
        fontFamily: textInput.fontFamily,
        textShadow: textInput.textShadow,
      };
      commitSnapshot([...current.items, next], current.crop);
    }
    setTextInput(null);
  };

  const applyDraftCrop = () => {
    if (!draftCrop || draftCrop.w < 12 || draftCrop.h < 12) {
      setDraftCrop(null);
      return;
    }
    commitSnapshot(current.items, draftCrop, null);
    setDraftCrop(null);
    setTool("select");
  };

  const exportPngBase64 = (): string | null => {
    const src = sourceCanvasRef.current;
    if (!src) return null;
    const out = document.createElement("canvas");
    renderToCanvas(out, false, current.items, current.crop);
    if (current.resize && (current.resize.w !== out.width || current.resize.h !== out.height)) {
      const scaled = document.createElement("canvas");
      scaled.width = Math.max(1, Math.round(current.resize.w));
      scaled.height = Math.max(1, Math.round(current.resize.h));
      const sCtx = scaled.getContext("2d");
      if (sCtx) {
        sCtx.imageSmoothingEnabled = true;
        sCtx.imageSmoothingQuality = "high";
        sCtx.drawImage(out, 0, 0, scaled.width, scaled.height);
        return scaled.toDataURL("image/png");
      }
    }
    return out.toDataURL("image/png");
  };

  const handleSave = async (replace: boolean) => {
    const pngBase64 = exportPngBase64();
    if (!pngBase64) return;
    setSaving(true);
    setErrorMsg(null);
    try {
      const savedPath = await invoke<string>("save_edited_screenshot", {
        path: screenshot.path,
        pngBase64,
        replace,
      });
      onSaved(savedPath, replace);
      onClose();
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleCopyEdited = async () => {
    const pngBase64 = exportPngBase64();
    if (!pngBase64) return;
    try {
      await invoke("copy_edited_screenshot_to_clipboard", { pngBase64 });
      onCopied(screenshot.name);
    } catch (err) {
      setErrorMsg(String(err));
    }
  };

  // Keyboard shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (document.documentElement.dataset.settingsOpen === "1") return;
      if (textInput) {
        if (e.key === "Escape") {
          e.preventDefault();
          setTextInput(null);
        }
        return;
      }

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
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "c") {
        e.preventDefault();
        handleCopyEdited();
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
        e.preventDefault();
        setTool("select");
        setSelectedIds(new Set(current.items.map((a) => a.id)));
        return;
      }

      if (e.key === "Escape") {
        e.preventDefault();
        if (fontMenuOpen) {
          setFontMenuOpen(false);
        } else if (draftCrop) {
          setDraftCrop(null);
        } else if (selectedIds.size > 0) {
          setSelectedIds(new Set());
        } else {
          onClose();
        }
        return;
      }

      if (e.key === "Enter" && draftCrop) {
        e.preventDefault();
        applyDraftCrop();
        return;
      }

      if ((e.key === "Delete" || e.key === "Backspace") && selectedIds.size > 0) {
        e.preventDefault();
        commitSnapshot(
          current.items.filter((a) => !selectedIds.has(a.id)),
          current.crop
        );
        setSelectedIds(new Set());
        return;
      }

      if (!e.ctrlKey && !e.metaKey && !e.altKey) {
        const keyMap: Record<string, ToolId> = {
          v: "select",
          a: "arrow",
          r: "rect",
          e: "ellipse",
          p: "pen",
          h: "highlighter",
          t: "text",
          b: "blur",
          n: "step",
          c: "crop",
        };
        const mapped = keyMap[e.key.toLowerCase()];
        if (mapped) {
          e.preventDefault();
          setTool(mapped);
          setDraftCrop(null);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });

  const handlePointerDown = (e: React.MouseEvent<HTMLCanvasElement>) => {
    if (e.button !== 0) return;
    if (textInput) {
      e.preventDefault();
      commitTextInput();
      return;
    }
    const pt = toImagePoint(e.clientX, e.clientY);
    if (!pt) return;

    if (tool === "text") {
      e.preventDefault();
      e.stopPropagation();
      const fontSize = Math.round((16 + strokeSize * 2.6) * scaleFactor);
      const sp = toScreenPoint(pt.x, pt.y);
      textInputSeqRef.current += 1;
      setTextInput({
        id: textInputSeqRef.current,
        imgX: pt.x,
        imgY: pt.y,
        screenX: sp.x,
        screenY: sp.y,
        fontSize,
        cssFontSize: Math.max(10, fontSize * sp.scale),
        fontFamily,
        textShadow,
        value: "Text...",
      });
      return;
    }

    if (tool === "step") {
      const existingNums = current.items
        .filter((a): a is Extract<Annotation, { type: "step" }> => a.type === "step")
        .map((a) => a.num);
      const nextNum = existingNums.length > 0 ? Math.max(...existingNums) + 1 : 1;
      const next: Annotation = {
        id: makeId(),
        type: "step",
        x: pt.x,
        y: pt.y,
        num: nextNum,
        color,
        radius: Math.round((13 + strokeSize * 1.4) * scaleFactor),
      };
      commitSnapshot([...current.items, next], current.crop);
      return;
    }

    if (tool === "select") {
      // Check resize handle on single selected annotation
      if (selectedIds.size === 1) {
        const onlyId = [...selectedIds][0];
        const sel = current.items.find((a) => a.id === onlyId);
        if (sel) {
          const handleHitRadius = Math.max(12, 14 * scaleFactor);
          const hitHandle = getResizeHandles(sel).find(
            (h) => Math.hypot(pt.x - h.x, pt.y - h.y) <= handleHitRadius
          );
          if (hitHandle) {
            dragRef.current = {
              startPt: pt,
              lastPt: pt,
              resizeId: sel.id,
              resizeHandle: hitHandle.id,
              moved: false,
              movingSnapshot: current.items,
            };
            return;
          }
        }
      }

      const pad = 10 * scaleFactor;
      const hit = [...current.items]
        .reverse()
        .find((a) => hitTestAnnotation(a, pt, pad));
      if (hit) {
        let nextSel: Set<string>;
        if (e.shiftKey) {
          nextSel = new Set(selectedIds);
          if (nextSel.has(hit.id)) nextSel.delete(hit.id);
          else nextSel.add(hit.id);
        } else if (selectedIds.has(hit.id)) {
          nextSel = new Set(selectedIds);
        } else {
          nextSel = new Set([hit.id]);
        }
        setSelectedIds(nextSel);
        if (nextSel.has(hit.id)) {
          dragRef.current = {
            startPt: pt,
            lastPt: pt,
            movingIds: nextSel,
            moved: false,
            movingSnapshot: current.items,
          };
        }
      } else {
        if (!e.shiftKey) setSelectedIds(new Set());
        setMarqueeBox({ x: pt.x, y: pt.y, w: 0, h: 0 });
        dragRef.current = {
          startPt: pt,
          lastPt: pt,
          isMarquee: true,
        };
      }
      return;
    }

    setSelectedIds(new Set());
    dragRef.current = { startPt: pt, lastPt: pt };

    const scaledStroke = Math.max(2, Math.round(strokeSize * scaleFactor));
    if (tool === "arrow") {
      setDraft({
        id: makeId(),
        type: "arrow",
        x1: pt.x,
        y1: pt.y,
        x2: pt.x,
        y2: pt.y,
        color,
        size: scaledStroke,
      });
    } else if (tool === "rect" || tool === "ellipse") {
      setDraft({
        id: makeId(),
        type: tool,
        x: pt.x,
        y: pt.y,
        w: 0,
        h: 0,
        color,
        size: scaledStroke,
        filled,
      });
    } else if (tool === "pen" || tool === "highlighter") {
      setDraft({
        id: makeId(),
        type: tool,
        points: [pt],
        color,
        size: scaledStroke,
      });
    } else if (tool === "blur") {
      setDraft({
        id: makeId(),
        type: "blur",
        x: pt.x,
        y: pt.y,
        w: 0,
        h: 0,
        mode: blurMode,
        strength: Math.round(blurStrength * scaleFactor),
      });
    } else if (tool === "crop") {
      setDraftCrop({ x: pt.x, y: pt.y, w: 0, h: 0 });
    }
  };

  const handlePointerMove = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const dr = dragRef.current;
    if (!dr) return;
    const pt = toImagePoint(e.clientX, e.clientY);
    if (!pt) return;

    if (tool === "select") {
      if (dr.isMarquee) {
        const box = normalizeRect(dr.startPt.x, dr.startPt.y, pt.x, pt.y);
        setMarqueeBox(box);
        const matched = new Set<string>();
        for (const item of current.items) {
          if (rectsIntersect(getAnnotationBounds(item), box)) {
            matched.add(item.id);
          }
        }
        setSelectedIds(matched);
        dr.lastPt = pt;
        return;
      }

      if (dr.resizeId && dr.resizeHandle && dr.movingSnapshot) {
        dr.moved = true;
        const updated = dr.movingSnapshot.map((a) =>
          a.id === dr.resizeId
            ? resizeAnnotationWithHandle(a, dr.resizeHandle!, pt)
            : a
        );
        setHistory((prev) => {
          const copy = [...prev];
          copy[historyIdx] = { ...copy[historyIdx], items: updated };
          return copy;
        });
        dr.lastPt = pt;
        return;
      }

      if (dr.movingIds && dr.movingIds.size > 0 && dr.movingSnapshot) {
        const dx = pt.x - dr.startPt.x;
        const dy = pt.y - dr.startPt.y;
        if (Math.abs(dx) > 1 || Math.abs(dy) > 1) {
          dr.moved = true;
          const ids = dr.movingIds;
          const updated = dr.movingSnapshot.map((a) =>
            ids.has(a.id) ? translateAnnotation(a, dx, dy) : a
          );
          setHistory((prev) => {
            const copy = [...prev];
            copy[historyIdx] = { ...copy[historyIdx], items: updated };
            return copy;
          });
        }
        dr.lastPt = pt;
        return;
      }
      return;
    }

    if (tool === "crop") {
      setDraftCrop(normalizeRect(dr.startPt.x, dr.startPt.y, pt.x, pt.y));
      return;
    }

    setDraft((prev) => {
      if (!prev) return null;
      if (prev.type === "arrow") {
        return { ...prev, x2: pt.x, y2: pt.y };
      }
      if (prev.type === "rect" || prev.type === "ellipse" || prev.type === "blur") {
        const r = normalizeRect(dr.startPt.x, dr.startPt.y, pt.x, pt.y);
        return { ...prev, ...r };
      }
      if (prev.type === "pen" || prev.type === "highlighter") {
        return { ...prev, points: [...prev.points, pt] };
      }
      return prev;
    });
    dr.lastPt = pt;
  };

  const handlePointerUp = () => {
    const dr = dragRef.current;
    if (!dr) return;
    dragRef.current = null;

    if (tool === "select") {
      if (dr.isMarquee) {
        setMarqueeBox(null);
        return;
      }
      if (dr.moved && dr.movingSnapshot) {
        // Record move/resize as an undoable step
        const finalItems = current.items;
        setHistory((prev) => {
          const copy = prev.slice(0, historyIdx + 1);
          copy[historyIdx] = { ...copy[historyIdx], items: dr.movingSnapshot! };
          copy.push({ items: finalItems, crop: current.crop, resize: current.resize });
          return copy;
        });
        setHistoryIdx((idx) => idx + 1);
      }
      return;
    }

    if (tool === "crop") {
      return;
    }

    if (draft) {
      let valid = true;
      if (draft.type === "arrow") {
        valid = Math.hypot(draft.x2 - draft.x1, draft.y2 - draft.y1) >= 4;
      } else if (
        draft.type === "rect" ||
        draft.type === "ellipse" ||
        draft.type === "blur"
      ) {
        valid = draft.w >= 4 && draft.h >= 4;
      } else if (draft.type === "pen" || draft.type === "highlighter") {
        valid = draft.points.length >= 2;
      }
      if (valid) {
        commitSnapshot([...current.items, draft], current.crop);
      }
      setDraft(null);
    }
  };

  const baseW = current.crop ? Math.round(current.crop.w) : imgDims.w;
  const baseH = current.crop ? Math.round(current.crop.h) : imgDims.h;
  const displayW = current.resize ? current.resize.w : baseW;
  const displayH = current.resize ? current.resize.h : baseH;

  useEffect(() => {
    setResizeW(displayW);
    setResizeH(displayH);
  }, [displayW, displayH]);

  const toggleSection = (key: keyof typeof openSections) => {
    setOpenSections((prev) => ({ ...prev, [key]: !prev[key] }));
  };

  const describeAnnotation = (a: Annotation): string => {
    switch (a.type) {
      case "arrow":
        return "Arrow";
      case "rect":
        return a.filled ? "Filled Rectangle" : "Rectangle";
      case "ellipse":
        return a.filled ? "Filled Ellipse" : "Ellipse";
      case "pen":
        return "Pen Stroke";
      case "highlighter":
        return "Highlighter";
      case "text":
        return a.text.trim() ? `Text: ${a.text.trim()}` : "Text";
      case "blur":
        return a.mode === "pixelate" ? "Pixelate Region" : "Blur Region";
      case "step":
        return `Step #${a.num}`;
    }
  };

  const tools: { id: ToolId; label: string; kbd: string; icon: React.ReactNode }[] = [
    { id: "select", label: "Select / Move", kbd: "V", icon: <MousePointer2 size={15} /> },
    { id: "arrow", label: "Arrow", kbd: "A", icon: <ArrowUpRight size={15} /> },
    { id: "rect", label: "Rectangle", kbd: "R", icon: <Square size={15} /> },
    { id: "ellipse", label: "Ellipse", kbd: "E", icon: <Circle size={15} /> },
    { id: "pen", label: "Pen", kbd: "P", icon: <Pen size={15} /> },
    { id: "highlighter", label: "Highlighter", kbd: "H", icon: <Highlighter size={15} /> },
    { id: "text", label: "Text", kbd: "T", icon: <Type size={15} /> },
    { id: "blur", label: "Blur / Pixelate", kbd: "B", icon: <Droplets size={15} /> },
    { id: "step", label: "Step Number", kbd: "N", icon: <Hash size={15} /> },
    { id: "crop", label: "Crop", kbd: "C", icon: <Crop size={15} /> },
  ];

  const activeToolInfo = tools.find((t) => t.id === tool);
  const showColorControls =
    tool !== "blur" && tool !== "crop" && (tool !== "select" || selectedIds.size > 0);
  const showTextControls =
    tool === "text" || current.items.some((a) => selectedIds.has(a.id) && a.type === "text");
  const showStrokeSlider =
    tool === "arrow" ||
    tool === "rect" ||
    tool === "ellipse" ||
    tool === "pen" ||
    tool === "highlighter" ||
    tool === "text" ||
    tool === "step";
  const showFillToggle =
    tool === "rect" ||
    tool === "ellipse" ||
    current.items.some((a) => selectedIds.has(a.id) && (a.type === "rect" || a.type === "ellipse"));

  return (
    <section
      className="player-panel image-editor-panel nle-editor"
      onClick={(e) => e.stopPropagation()}
    >
      {/* Top Workspace Bar */}
      <div className="editor-topbar nle-topbar">
        <button type="button" className="btn btn-secondary btn-sm" onClick={onClose}>
          <ArrowLeft size={13} /> Back to Screenshots
        </button>
        <div className="editor-title-meta">
          <h3
            data-tooltip={screenshot.name}
            data-tooltip-pos="bottom"
            data-tooltip-variant="compact"
          >
            {screenshot.name}
          </h3>
          <span className="nle-meta-pill">
            {displayW} × {displayH}
          </span>
          {current.items.length > 0 && (
            <span>
              {current.items.length} {current.items.length === 1 ? "layer" : "layers"}
            </span>
          )}
        </div>
        <div className="snip-controls">
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            disabled={!canUndo}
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
            disabled={!canRedo}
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
              onClick={() => {
                setSelectedIds(new Set());
                setDraftCrop(null);
                setMarqueeBox(null);
                commitSnapshot([], null, null);
              }}
              data-tooltip="Reset all image edits"
              data-tooltip-pos="bottom"
              data-tooltip-variant="danger"
            >
              <RotateCcw size={13} /> Reset
            </button>
          )}
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            disabled={loadingImg}
            onClick={handleCopyEdited}
            data-tooltip="Copy edited image"
            data-tooltip-kbd="Ctrl+C"
            data-tooltip-pos="bottom"
          >
            <Copy size={13} /> Copy
          </button>
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            disabled={saving || loadingImg || !hasEdits}
            onClick={() => handleSave(true)}
            data-tooltip="Overwrite the original image"
            data-tooltip-pos="bottom"
            data-tooltip-variant="danger"
          >
            <Check size={13} /> {saving ? "Saving..." : "Replace"}
          </button>
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={saving || loadingImg || !hasEdits}
            onClick={() => handleSave(false)}
            data-tooltip="Save as a new edited image"
            data-tooltip-pos="bottom"
            data-tooltip-variant="accent"
          >
            <Save size={13} /> {saving ? "Saving..." : "Save Copy"}
          </button>
        </div>
      </div>

      {errorMsg && <div className="error-inline">{errorMsg}</div>}

      {/* Premiere / Adobe Docked Studio Workspace: Tool Rail (Left) + Canvas Monitor (Center) + Properties (Right) */}
      <div className="nle-workspace nle-image-workspace" ref={workspaceRef}>
        {/* Far Left: Vertical Tool Rail */}
        <aside className="nle-panel nle-tool-rail" aria-label="Tools">
          {tools.map((t) => (
            <button
              key={t.id}
              type="button"
              className={`nle-rail-btn ${tool === t.id ? "is-active" : ""}`}
              data-tooltip={t.label}
              data-tooltip-kbd={t.kbd}
              data-tooltip-pos="right"
              data-tooltip-variant={tool === t.id ? "accent" : "default"}
              aria-label={`${t.label} (${t.kbd})`}
              onClick={() => {
                setTool(t.id);
                if (t.id !== "crop") setDraftCrop(null);
              }}
            >
              {t.icon}
              <span className="nle-rail-kbd">{t.kbd}</span>
            </button>
          ))}
        </aside>

        {/* Center: Canvas Monitor Panel */}
        <div className="nle-panel nle-monitor">
          <div className="nle-panel-header">
            <div className="nle-panel-header-left">
              <div className="nle-panel-tab is-active">
                <ImageIcon size={12} />
                <span>Canvas</span>
              </div>
              {activeToolInfo && (
                <span className="nle-panel-subtitle">
                  {activeToolInfo.label} ({activeToolInfo.kbd})
                </span>
              )}
            </div>
            <div className="nle-panel-header-right">
              {tool === "crop" && draftCrop && draftCrop.w >= 12 && draftCrop.h >= 12 && (
                <div className="image-crop-actions">
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    onClick={applyDraftCrop}
                  >
                    <Check size={12} /> Apply Crop
                  </button>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    onClick={() => setDraftCrop(null)}
                  >
                    <X size={12} /> Cancel
                  </button>
                </div>
              )}
              {!inspectorOpen && (
                <button
                  type="button"
                  className="nle-panel-icon-btn"
                  onClick={() => setInspectorOpen(true)}
                  data-tooltip="Show Properties & Layers"
                  data-tooltip-pos="left"
                  data-tooltip-variant="compact"
                >
                  <PanelRightOpen size={13} />
                </button>
              )}
            </div>
          </div>

          {/* Canvas Stage */}
          <div
            ref={stageRef}
            className={`image-editor-stage nle-monitor-stage ${isPanning ? "is-panning" : ""}`}
            onWheel={handleStageWheel}
            onMouseDown={handleStageMouseDown}
          >
            {loadingImg ? (
              <div className="loading-state">Loading screenshot...</div>
            ) : (
              <div
                className="image-canvas-wrap"
                style={{
                  transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoom})`,
                  transformOrigin: "center center",
                }}
              >
                <canvas
                  ref={canvasRef}
                  className={`image-editor-canvas tool-${tool}`}
                  onMouseDown={handlePointerDown}
                  onMouseMove={handlePointerMove}
                  onMouseUp={handlePointerUp}
                  onMouseLeave={handlePointerUp}
                  onDoubleClick={(e) => {
                    const pt = toImagePoint(e.clientX, e.clientY);
                    if (!pt) return;
                    const pad = 10 * scaleFactor;
                    const hit = [...current.items]
                      .reverse()
                      .find((a) => a.type === "text" && hitTestAnnotation(a, pt, pad));
                    if (hit && hit.type === "text") {
                      const sp = toScreenPoint(hit.x, hit.y);
                      textInputSeqRef.current += 1;
                      setSelectedIds(new Set());
                      setColor(hit.color);
                      setFontFamily(hit.fontFamily || "Inter");
                      setTextShadow(hit.textShadow !== false);
                      setTextInput({
                        id: textInputSeqRef.current,
                        editingAnnId: hit.id,
                        imgX: hit.x,
                        imgY: hit.y,
                        screenX: sp.x,
                        screenY: sp.y,
                        fontSize: hit.fontSize,
                        cssFontSize: Math.max(10, hit.fontSize * sp.scale),
                        fontFamily: hit.fontFamily || "Inter",
                        textShadow: hit.textShadow !== false,
                        value: hit.text,
                      });
                    }
                  }}
                />
                {textInput && (
                  <input
                    ref={textInputRef}
                    key={textInput.id}
                    type="text"
                    autoComplete="off"
                    className="image-floating-text-input"
                    style={{
                      left: textInput.screenX,
                      top: textInput.screenY,
                      fontSize: `${textInput.cssFontSize}px`,
                      fontFamily: `"${textInput.fontFamily}", Inter, system-ui, -apple-system, sans-serif`,
                      textShadow: textInput.textShadow
                        ? "0 1px 4px rgba(0, 0, 0, 0.72)"
                        : "none",
                      width: `${Math.max(4, textInput.value.length + 1)}ch`,
                      color,
                    }}
                    value={textInput.value}
                    onMouseDown={(e) => e.stopPropagation()}
                    onClick={(e) => e.stopPropagation()}
                    onChange={(e) =>
                      setTextInput((prev) => (prev ? { ...prev, value: e.target.value } : null))
                    }
                    onKeyDown={(e) => {
                      e.stopPropagation();
                      if (e.key === "Enter") {
                        e.preventDefault();
                        commitTextInput();
                      } else if (e.key === "Escape") {
                        e.preventDefault();
                        setTextInput(null);
                      }
                    }}
                    onBlur={commitTextInput}
                  />
                )}
              </div>
            )}
          </div>

          {/* Docked Monitor Footer with Zoom Controls */}
          <div className="nle-monitor-footer">
            <span className="nle-footer-hint">
              {displayW} × {displayH} px • Scroll to zoom • Middle-drag to pan
            </span>
            <div className="nle-zoom-controls">
              <button
                type="button"
                className="nle-tbtn"
                onClick={() => setZoom((z) => Math.max(0.25, Number((z / 1.25).toFixed(2))))}
                data-tooltip="Zoom out"
                data-tooltip-variant="compact"
              >
                <ZoomOut size={13} />
              </button>
              <button
                type="button"
                className="nle-zoom-readout"
                onClick={resetView}
                data-tooltip="Reset zoom & pan to Fit"
                data-tooltip-variant="compact"
              >
                {Math.round(zoom * 100)}%
              </button>
              <button
                type="button"
                className="nle-tbtn"
                onClick={() => setZoom((z) => Math.min(8, Number((z * 1.25).toFixed(2))))}
                data-tooltip="Zoom in"
                data-tooltip-variant="compact"
              >
                <ZoomIn size={13} />
              </button>
            </div>
          </div>
        </div>

        {/* Right: Docked Properties & Layers Inspector */}
        {inspectorOpen && (
          <>
            <div
              className={`nle-splitter ${resizingInspector ? "is-resizing" : ""}`}
              role="separator"
              aria-orientation="vertical"
              aria-label="Resize Properties panel"
              onMouseDown={startInspectorResize}
              onDoubleClick={resetInspectorWidth}
              data-tooltip="Drag to resize • Double-click to reset"
              data-tooltip-pos="left"
              data-tooltip-variant="compact"
            >
              <span className="nle-splitter-pill" />
            </div>
            <aside
              className="nle-panel nle-inspector"
              style={{ width: inspectorWidth }}
              aria-label="Properties and Layers"
            >
            <div className="nle-panel-header">
              <div className="nle-panel-tab is-active">
                <SlidersHorizontal size={12} />
                <span>Properties</span>
              </div>
              <button
                type="button"
                className="nle-panel-icon-btn"
                onClick={() => setInspectorOpen(false)}
                data-tooltip="Collapse Properties"
                data-tooltip-pos="left"
                data-tooltip-variant="compact"
              >
                <PanelRightClose size={13} />
              </button>
            </div>

            <div className="nle-inspector-body">
              {/* Section 1: Tool Appearance */}
              <div className="nle-section">
                <button
                  type="button"
                  className="nle-section-head"
                  onClick={() => toggleSection("appearance")}
                >
                  <ChevronDown
                    size={12}
                    className={`nle-chevron ${openSections.appearance ? "is-open" : ""}`}
                  />
                  <span>Appearance</span>
                  {activeToolInfo && (
                    <span className="nle-active-tag is-muted">
                      {activeToolInfo.label.split(" / ")[0]}
                    </span>
                  )}
                </button>
                {openSections.appearance && (
                  <div className="nle-section-content">
                    {showColorControls && (
                      <div className="nle-field">
                        <span className="nle-field-label">Color</span>
                        <div className="image-swatches nle-swatches-wrap">
                          {SWATCHES.map((c) => (
                            <button
                              key={c}
                              type="button"
                              className={`image-swatch ${color === c ? "is-active" : ""}`}
                              style={{ backgroundColor: c }}
                              onClick={() => applyColorChange(c)}
                              data-tooltip={selectedIds.size > 0 ? `Set selected → ${c.toUpperCase()}` : c.toUpperCase()}
                              data-tooltip-variant="swatch"
                              data-tooltip-color={c}
                            />
                          ))}
                          <CustomColorPicker
                            color={color}
                            isCustomActive={!SWATCHES.includes(color.toLowerCase())}
                            onChange={applyColorChange}
                          />
                        </div>
                      </div>
                    )}

                    {showStrokeSlider && (
                      <div className="nle-field">
                        <div className="nle-kv-row">
                          <span>{tool === "text" ? "Font Size" : "Stroke Width"}</span>
                          <strong>{strokeSize}px</strong>
                        </div>
                        <input
                          type="range"
                          className="nle-range"
                          min={2}
                          max={16}
                          step={1}
                          value={strokeSize}
                          onChange={(e) => setStrokeSize(Number(e.target.value))}
                        />
                      </div>
                    )}

                    {showFillToggle && (
                      <div className="nle-field">
                        <span className="nle-field-label">Shape Style</span>
                        <div className="nle-seg-row">
                          <button
                            type="button"
                            className={`nle-seg-btn ${!filled ? "is-active" : ""}`}
                            onClick={() => {
                              if (filled) applyFillToggle();
                            }}
                          >
                            Outline
                          </button>
                          <button
                            type="button"
                            className={`nle-seg-btn ${filled ? "is-active" : ""}`}
                            onClick={() => {
                              if (!filled) applyFillToggle();
                            }}
                          >
                            Filled
                          </button>
                        </div>
                      </div>
                    )}

                    {showTextControls && (
                      <>
                        <div className="nle-field">
                          <span className="nle-field-label">Font Family</span>
                          <div className="image-font-wrap nle-font-wrap" ref={fontWrapRef}>
                            <button
                              type="button"
                              className="btn btn-secondary btn-sm image-font-trigger nle-full-btn"
                              onClick={(e) => {
                                e.stopPropagation();
                                setFontSearch("");
                                setFontMenuOpen((v) => !v);
                              }}
                              data-tooltip="Choose text font"
                              data-tooltip-pos="left"
                              data-tooltip-variant="compact"
                            >
                              <span style={{ fontFamily: `"${fontFamily}", Inter, sans-serif` }}>
                                {fontFamily}
                              </span>
                              <ChevronDown size={12} />
                            </button>
                            {fontMenuOpen && (
                              <div
                                className="image-font-popover nle-font-popover"
                                onClick={(e) => e.stopPropagation()}
                                onMouseDown={(e) => e.stopPropagation()}
                              >
                                <input
                                  type="text"
                                  className="image-font-search"
                                  autoComplete="off"
                                  placeholder="Search computer fonts..."
                                  value={fontSearch}
                                  autoFocus
                                  onChange={(e) => setFontSearch(e.target.value)}
                                  onKeyDown={(e) => e.stopPropagation()}
                                />
                                <div className="image-font-list">
                                  {systemFonts
                                    .filter((f) =>
                                      f.toLowerCase().includes(fontSearch.trim().toLowerCase())
                                    )
                                    .slice(0, 120)
                                    .map((f) => (
                                      <button
                                        key={f}
                                        type="button"
                                        className={`context-item ${fontFamily === f ? "is-selected-font" : ""}`}
                                        style={{ fontFamily: `"${f}", Inter, sans-serif` }}
                                        onClick={() => {
                                          applyFontChange(f);
                                          setFontMenuOpen(false);
                                        }}
                                      >
                                        {fontFamily === f && <Check size={12} />}
                                        <span>{f}</span>
                                      </button>
                                    ))}
                                </div>
                              </div>
                            )}
                          </div>
                        </div>
                        <div className="nle-field">
                          <span className="nle-field-label">Text Shadow</span>
                          <div className="nle-seg-row">
                            <button
                              type="button"
                              className={`nle-seg-btn ${textShadow ? "is-active" : ""}`}
                              onClick={() => {
                                if (!textShadow) applyShadowToggle();
                              }}
                            >
                              On
                            </button>
                            <button
                              type="button"
                              className={`nle-seg-btn ${!textShadow ? "is-active" : ""}`}
                              onClick={() => {
                                if (textShadow) applyShadowToggle();
                              }}
                            >
                              Off
                            </button>
                          </div>
                        </div>
                      </>
                    )}

                    {tool === "blur" && (
                      <>
                        <div className="nle-field">
                          <span className="nle-field-label">Redaction Mode</span>
                          <div className="nle-seg-row">
                            <button
                              type="button"
                              className={`nle-seg-btn ${blurMode === "pixelate" ? "is-active" : ""}`}
                              onClick={() => setBlurMode("pixelate")}
                            >
                              Pixelate
                            </button>
                            <button
                              type="button"
                              className={`nle-seg-btn ${blurMode === "blur" ? "is-active" : ""}`}
                              onClick={() => setBlurMode("blur")}
                            >
                              Gaussian Blur
                            </button>
                          </div>
                        </div>
                        <div className="nle-field">
                          <div className="nle-kv-row">
                            <span>Strength</span>
                            <strong>{blurStrength}</strong>
                          </div>
                          <input
                            type="range"
                            className="nle-range"
                            min={6}
                            max={36}
                            step={2}
                            value={blurStrength}
                            onChange={(e) => setBlurStrength(Number(e.target.value))}
                          />
                        </div>
                      </>
                    )}

                    {tool === "crop" && (
                      <div className="nle-empty-note">
                        Drag on the canvas to select a crop region, then press <code>Enter</code> or click <strong>Apply Crop</strong>.
                      </div>
                    )}

                    {tool === "select" && selectedIds.size === 0 && (
                      <div className="nle-empty-note">
                        Click or drag-select an annotation on the canvas, or pick a layer below to edit it.
                      </div>
                    )}
                  </div>
                )}
              </div>

              {/* Section 2: Transform & Resize */}
              <div className="nle-section">
                <button
                  type="button"
                  className="nle-section-head"
                  onClick={() => toggleSection("transform")}
                >
                  <ChevronDown
                    size={12}
                    className={`nle-chevron ${openSections.transform ? "is-open" : ""}`}
                  />
                  <Maximize2 size={12} />
                  <span>Canvas &amp; Resize</span>
                  {(current.resize || current.crop) && (
                    <span className="nle-active-tag">Edited</span>
                  )}
                </button>
                {openSections.transform && (
                  <div className="nle-section-content">
                    <div className="nle-seg-row">
                      {[100, 75, 50, 25].map((pct) => (
                        <button
                          key={pct}
                          type="button"
                          className="nle-seg-btn"
                          onClick={() => {
                            setResizeW(Math.max(16, Math.round((baseW * pct) / 100)));
                            setResizeH(Math.max(16, Math.round((baseH * pct) / 100)));
                          }}
                        >
                          {pct}%
                        </button>
                      ))}
                    </div>
                    <div className="image-resize-inputs nle-resize-inputs">
                      <label>
                        <span>W</span>
                        <input
                          type="number"
                          min={16}
                          max={7680}
                          value={resizeW}
                          onChange={(e) => {
                            const w = Math.max(1, Number(e.target.value) || 1);
                            setResizeW(w);
                            if (resizeLock && baseW > 0) {
                              setResizeH(Math.max(1, Math.round((w * baseH) / baseW)));
                            }
                          }}
                        />
                      </label>
                      <button
                        type="button"
                        className={`btn btn-ghost btn-sm ${resizeLock ? "is-active-btn" : ""}`}
                        data-tooltip={resizeLock ? "Aspect ratio locked" : "Aspect ratio unlocked"}
                        data-tooltip-variant={resizeLock ? "accent" : "default"}
                        onClick={() => setResizeLock((v) => !v)}
                      >
                        {resizeLock ? <Link2 size={12} /> : <Unlink2 size={12} />}
                      </button>
                      <label>
                        <span>H</span>
                        <input
                          type="number"
                          min={16}
                          max={4320}
                          value={resizeH}
                          onChange={(e) => {
                            const h = Math.max(1, Number(e.target.value) || 1);
                            setResizeH(h);
                            if (resizeLock && baseH > 0) {
                              setResizeW(Math.max(1, Math.round((h * baseW) / baseH)));
                            }
                          }}
                        />
                      </label>
                    </div>
                    <button
                      type="button"
                      className="btn btn-primary btn-sm nle-full-btn"
                      onClick={() => {
                        const w = Math.max(16, Math.min(7680, Math.round(resizeW)));
                        const h = Math.max(16, Math.min(4320, Math.round(resizeH)));
                        const nextResize = w === baseW && h === baseH ? null : { w, h };
                        commitSnapshot(current.items, current.crop, nextResize);
                      }}
                    >
                      <Check size={12} /> Apply Dimensions
                    </button>
                    {current.crop && (
                      <button
                        type="button"
                        className="btn btn-secondary btn-sm nle-full-btn"
                        onClick={() => commitSnapshot(current.items, null, current.resize)}
                      >
                        <RotateCcw size={12} /> Clear Crop
                      </button>
                    )}
                  </div>
                )}
              </div>

              {/* Section 3: Layers / Objects */}
              <div className="nle-section">
                <button
                  type="button"
                  className="nle-section-head"
                  onClick={() => toggleSection("layers")}
                >
                  <ChevronDown
                    size={12}
                    className={`nle-chevron ${openSections.layers ? "is-open" : ""}`}
                  />
                  <Layers size={12} />
                  <span>Layers</span>
                  {current.items.length > 0 && (
                    <span className="nle-active-tag">{current.items.length}</span>
                  )}
                </button>
                {openSections.layers && (
                  <div className="nle-section-content">
                    {selectedIds.size > 0 && (
                      <button
                        type="button"
                        className="btn btn-danger btn-sm nle-full-btn"
                        onClick={() => {
                          commitSnapshot(
                            current.items.filter((a) => !selectedIds.has(a.id)),
                            current.crop
                          );
                          setSelectedIds(new Set());
                        }}
                        data-tooltip="Delete selected item(s)"
                        data-tooltip-kbd="Del"
                        data-tooltip-variant="danger"
                      >
                        <Trash2 size={12} /> Delete Selected
                        {selectedIds.size > 1 ? ` (${selectedIds.size})` : ""}
                      </button>
                    )}
                    {current.items.length === 0 ? (
                      <div className="nle-empty-note">
                        Pick a tool from the left rail to annotate your screenshot.
                      </div>
                    ) : (
                      <div className="nle-layer-list">
                        {[...current.items].reverse().map((item) => {
                          const isSel = selectedIds.has(item.id);
                          const swatchColor = item.type === "blur" ? null : item.color;
                          return (
                            <div
                              key={item.id}
                              className={`nle-layer-row ${isSel ? "is-selected" : ""}`}
                            >
                              <button
                                type="button"
                                className="nle-layer-select"
                                onClick={() => {
                                  setTool("select");
                                  setSelectedIds(new Set([item.id]));
                                }}
                              >
                                {swatchColor ? (
                                  <span
                                    className="nle-layer-dot"
                                    style={{ backgroundColor: swatchColor }}
                                  />
                                ) : (
                                  <Droplets size={11} />
                                )}
                                <span className="nle-layer-name">
                                  {describeAnnotation(item)}
                                </span>
                              </button>
                              <button
                                type="button"
                                className="nle-panel-icon-btn"
                                data-tooltip="Delete layer"
                                data-tooltip-pos="left"
                                data-tooltip-variant="danger"
                                onClick={() => {
                                  commitSnapshot(
                                    current.items.filter((a) => a.id !== item.id),
                                    current.crop
                                  );
                                  setSelectedIds((prev) => {
                                    const next = new Set(prev);
                                    next.delete(item.id);
                                    return next;
                                  });
                                }}
                              >
                                <Trash2 size={11} />
                              </button>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>
                )}
              </div>
            </div>
            <div
              className={`nle-corner-grip is-left ${resizingInspector ? "is-resizing" : ""}`}
              onMouseDown={startInspectorResize}
              onDoubleClick={resetInspectorWidth}
              data-tooltip="Drag to resize width • Double-click to reset"
              data-tooltip-pos="top"
              data-tooltip-variant="compact"
            />
          </aside>
          </>
        )}
      </div>
    </section>
  );
}
