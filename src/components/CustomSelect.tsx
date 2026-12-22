import { useEffect, useRef, useState } from "react";
import { Check, ChevronDown, Sparkles } from "lucide-react";

export interface SelectOption {
  value: string;
  label: string;
  tag?: string;
  recommended?: boolean;
}

interface CustomSelectProps {
  label: string;
  value: string;
  options: SelectOption[];
  onChange: (value: string) => void;
  disabled?: boolean;
  closeOnSelect?: boolean;
}

export function CustomSelect({
  label,
  value,
  options,
  onChange,
  disabled = false,
  closeOnSelect = true,
}: CustomSelectProps) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  const active = options.find((o) => o.value === value) ?? options[0];

  useEffect(() => {
    if (!open) return;

    const handlePointerDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setOpen(false);
      }
    };

    window.addEventListener("mousedown", handlePointerDown);
    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("mousedown", handlePointerDown);
      window.removeEventListener("keydown", handleKeyDown, true);
    };
  }, [open]);

  return (
    <div className="custom-select" ref={rootRef}>
      {label && <span className="custom-select-label">{label}</span>}
      <div className="custom-select-control">
        <button
          type="button"
          className={`custom-select-trigger ${open ? "is-open" : ""}`}
          disabled={disabled}
          aria-haspopup="listbox"
          aria-expanded={open}
          onClick={(e) => {
            e.stopPropagation();
            if (!disabled) setOpen((v) => !v);
          }}
        >
          <span className="custom-select-value">{active?.label ?? value}</span>
          {active?.tag && <span className="select-tag">{active.tag}</span>}
          <ChevronDown size={13} className="custom-select-chevron" />
        </button>

        {open && (
          <div className="custom-select-menu" role="listbox">
            {options.map((opt) => {
              const isSelected = opt.value === value;
              return (
                <button
                  key={opt.value}
                  type="button"
                  role="option"
                  aria-selected={isSelected}
                  className={`custom-select-option ${
                    isSelected ? "is-selected" : ""
                  }`}
                  onClick={(e) => {
                    e.stopPropagation();
                    onChange(opt.value);
                    if (closeOnSelect) setOpen(false);
                  }}
                >
                  <span className="option-check">
                    {isSelected && <Check size={12} strokeWidth={2.5} />}
                  </span>
                  <span className="option-label">{opt.label}</span>
                  {opt.recommended && (
                    <span className="select-tag is-recommended">
                      <Sparkles size={10} /> Recommended
                    </span>
                  )}
                  {opt.tag && <span className="select-tag">{opt.tag}</span>}
                </button>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
