import { useLayoutEffect, useState, type RefObject } from "react";

function parseVerticalMarginPx(rootMargin: string): number {
  const match = rootMargin.trim().match(/^(-?\d+(?:\.\d+)?)px/);
  return match ? Math.max(0, Number(match[1])) : 450;
}

function setsEqual(a: Set<string>, b: Set<string>): boolean {
  if (a.size !== b.size) return false;
  for (const item of a) {
    if (!b.has(item)) return false;
  }
  return true;
}

/**
 * Tracks which media card paths inside `gridRef` are currently within `rootMargin`
 * of the viewport using a single shared IntersectionObserver.
 * Cards that scroll outside the buffer are removed from the returned Set so their
 * `<img>` elements unmount and Chromium immediately frees decoded bitmaps/GPU textures.
 *
 * Pass `active = false` whenever the grid is temporarily unmounted (e.g. while an
 * editor view is open) so returning to the grid synchronously re-measures all visible
 * cards before paint and re-attaches the IntersectionObserver to the new DOM nodes.
 */
export function useVisibleGridPaths(
  gridRef: RefObject<HTMLElement | null>,
  itemPaths: readonly string[],
  active = true,
  rootMargin = "450px 0px"
): Set<string> {
  // Seed first 12 items so initial paint never flashes blank before layout runs.
  const [visiblePaths, setVisiblePaths] = useState<Set<string>>(
    () => new Set(itemPaths.slice(0, 12))
  );

  useLayoutEffect(() => {
    if (!active) return;
    const grid = gridRef.current;
    if (!grid) return;

    const cards = grid.querySelectorAll<HTMLElement>("[data-clip-path]");
    const marginPx = parseVerticalMarginPx(rootMargin);
    const viewHeight = window.innerHeight || 900;

    // Synchronously measure which cards are in or near the viewport before paint so
    // returning from the video/image editor never flashes blank or stuck-unloaded cards.
    const nextVisible = new Set<string>();
    let measuredAny = false;
    cards.forEach((el) => {
      const path = el.dataset.clipPath;
      if (!path) return;
      const rect = el.getBoundingClientRect();
      if (rect.width > 0 || rect.height > 0) {
        measuredAny = true;
        if (rect.bottom >= -marginPx && rect.top <= viewHeight + marginPx) {
          nextVisible.add(path);
        }
      }
    });

    if (!measuredAny || nextVisible.size === 0) {
      for (let i = 0; i < Math.min(12, itemPaths.length); i++) {
        nextVisible.add(itemPaths[i]);
      }
    }

    setVisiblePaths((prev) => (setsEqual(prev, nextVisible) ? prev : nextVisible));

    const observer = new IntersectionObserver(
      (entries) => {
        setVisiblePaths((prev) => {
          let changed = false;
          const next = new Set(prev);
          for (const entry of entries) {
            const path = (entry.target as HTMLElement).dataset.clipPath;
            if (!path) continue;
            if (entry.isIntersecting) {
              if (!next.has(path)) {
                next.add(path);
                changed = true;
              }
            } else if (next.has(path)) {
              next.delete(path);
              changed = true;
            }
          }
          return changed ? next : prev;
        });
      },
      { rootMargin }
    );

    cards.forEach((el) => observer.observe(el));

    return () => observer.disconnect();
  }, [gridRef, itemPaths, active, rootMargin]);

  return visiblePaths;
}
