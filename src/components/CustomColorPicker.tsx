import { useEffect, useRef, useState } from "react";

interface CustomColorPickerProps {
  color: string;
  isCustomActive: boolean;
  onChange: (hex: string) => void;
}

function clamp(n: number, min: number, max: number) {
  return Math.max(min, Math.min(max, n));
}

function hexToHsv(hex: string): { h: number; s: number; v: number } {
  const clean = hex.replace("#", "").trim();
  const full =
    clean.length === 3
      ? clean
          .split("")
          .map((c) => c + c)
          .join("")
      : clean.padEnd(6, "0").slice(0, 6);
  const r = parseInt(full.slice(0, 2), 16) / 255 || 0;
  const g = parseInt(full.slice(2, 4), 16) / 255 || 0;
  const b = parseInt(full.slice(4, 6), 16) / 255 || 0;

  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const d = max - min;
  let h = 0;
  if (d !== 0) {
    if (max === r) h = ((g - b) / d) % 6;
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
    h = Math.round(h * 60);
    if (h < 0) h += 360;
  }
  const s = max === 0 ? 0 : d / max;
  const v = max;
  return { h, s, v };
}

function hsvToHex(h: number, s: number, v: number): string {
  const c = v * s;
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = v - c;
  let r = 0,
    g = 0,
    b = 0;
  if (h < 60) [r, g, b] = [c, x, 0];
  else if (h < 120) [r, g, b] = [x, c, 0];
  else if (h < 180) [r, g, b] = [0, c, x];
  else if (h < 240) [r, g, b] = [0, x, c];
  else if (h < 300) [r, g, b] = [x, 0, c];
  else [r, g, b] = [c, 0, x];

  const toHex = (n: number) =>
    Math.round((n + m) * 255)
      .toString(16)
      .padStart(2, "0");
  return `#${toHex(r)}${toHex(g)}${toHex(b)}`;
}

export function CustomColorPicker({
  color,
  isCustomActive,
  onChange,
}: CustomColorPickerProps) {
  const [open, setOpen] = useState(false);
  const [hsv, setHsv] = useState(() => hexToHsv(color));
  const [hexDraft, setHexDraft] = useState(color.toUpperCase());
  const wrapRef = useRef<HTMLDivElement>(null);
  const svRef = useRef<HTMLDivElement>(null);
  const hueRef = useRef<HTMLDivElement>(null);
  const dragCleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    return () => {
      dragCleanupRef.current?.();
      dragCleanupRef.current = null;
    };
  }, []);

  useEffect(() => {
    setHsv(hexToHsv(color));
    setHexDraft(color.toUpperCase());
  }, [color]);

  useEffect(() => {
    if (!open) return;
    const onMouseDown = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      }
    };
    window.addEventListener("mousedown", onMouseDown);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("mousedown", onMouseDown);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open]);

  const updateSvFromPointer = (clientX: number, clientY: number) => {
    const rect = svRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0 || rect.height <= 0) return;
    const s = clamp((clientX - rect.left) / rect.width, 0, 1);
    const v = clamp(1 - (clientY - rect.top) / rect.height, 0, 1);
    const next = { ...hsv, s, v };
    setHsv(next);
    const hex = hsvToHex(next.h, next.s, next.v);
    setHexDraft(hex.toUpperCase());
    onChange(hex);
  };

  const updateHueFromPointer = (clientX: number) => {
    const rect = hueRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return;
    const h = Math.round(clamp((clientX - rect.left) / rect.width, 0, 1) * 359);
    const next = { ...hsv, h };
    setHsv(next);
    const hex = hsvToHex(next.h, next.s, next.v);
    setHexDraft(hex.toUpperCase());
    onChange(hex);
  };

  const startDrag = (
    e: React.MouseEvent,
    onMove: (clientX: number, clientY: number) => void
  ) => {
    e.preventDefault();
    dragCleanupRef.current?.();
    onMove(e.clientX, e.clientY);
    const handleMove = (ev: MouseEvent) => onMove(ev.clientX, ev.clientY);
    const handleUp = () => {
      window.removeEventListener("mousemove", handleMove);
      window.removeEventListener("mouseup", handleUp);
      dragCleanupRef.current = null;
    };
    dragCleanupRef.current = handleUp;
    window.addEventListener("mousemove", handleMove);
    window.addEventListener("mouseup", handleUp);
  };

  const pureHueHex = hsvToHex(hsv.h, 1, 1);

  return (
    <div className="custom-color-wrap" ref={wrapRef}>
      <button
        type="button"
        className={`image-swatch image-rainbow-swatch ${
          isCustomActive || open ? "is-active" : ""
        }`}
        data-tooltip="Custom color picker"
        data-tooltip-variant="swatch"
        data-tooltip-color={color}
        onClick={(e) => {
          e.stopPropagation();
          setOpen((v) => !v);
        }}
      />

      {open && (
        <div
          className="custom-color-popover"
          onClick={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
        >
          <div
            ref={svRef}
            className="ccp-sv-plane"
            style={{ backgroundColor: pureHueHex }}
            onMouseDown={(e) => startDrag(e, updateSvFromPointer)}
          >
            <div className="ccp-sv-white" />
            <div className="ccp-sv-black" />
            <div
              className="ccp-sv-thumb"
              style={{
                left: `${hsv.s * 100}%`,
                top: `${(1 - hsv.v) * 100}%`,
                backgroundColor: color,
              }}
            />
          </div>

          <div
            ref={hueRef}
            className="ccp-hue-bar"
            onMouseDown={(e) => startDrag(e, (x) => updateHueFromPointer(x))}
          >
            <div
              className="ccp-hue-thumb"
              style={{
                left: `${(hsv.h / 359) * 100}%`,
                backgroundColor: pureHueHex,
              }}
            />
          </div>

          <div className="ccp-footer">
            <span className="ccp-preview" style={{ backgroundColor: color }} />
            <input
              type="text"
              className="ccp-hex-input"
              autoComplete="off"
              value={hexDraft}
              maxLength={7}
              spellCheck={false}
              onChange={(e) => {
                const raw = e.target.value;
                setHexDraft(raw);
                const normalized = raw.startsWith("#") ? raw : `#${raw}`;
                if (/^#[0-9a-fA-F]{6}$/.test(normalized)) {
                  setHsv(hexToHsv(normalized));
                  onChange(normalized.toLowerCase());
                }
              }}
              onKeyDown={(e) => {
                e.stopPropagation();
                if (e.key === "Enter") setOpen(false);
              }}
            />
          </div>
        </div>
      )}
    </div>
  );
}
