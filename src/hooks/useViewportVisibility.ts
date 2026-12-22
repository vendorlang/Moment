import { useEffect, useState, type RefObject } from "react";

/**
 * Tracks which media card paths inside `gridRef` are currently within `rootMargin`
 * of the viewport using a single shared IntersectionObserver.
 * Cards that scroll outside the buffer are removed from the returned Set so their
 * `<img>` elements unmount and Chromium immediately frees decoded bitmaps/GPU textures.
 */
export function useVisibleGridPaths(
  gridRef: RefObject<HTMLElement | null>,
  itemPaths: readonly string[],
  rootMargin = "350px 0px"
): Set<string> {
  // Seed first 12 items so initial paint never flashes blank before the observer fires.
  const [visiblePaths, setVisiblePaths] = useState<Set<string>>(
    () => new Set(itemPaths.slice(0, 12))
  );

  useEffect(() => {
    const grid = gridRef.current;
    if (!grid) return;

    const validSet = new Set(itemPaths);
    setVisiblePaths((prev) => {
      const next = new Set<string>();
      for (const p of prev) {
        if (validSet.has(p)) next.add(p);
      }
      if (next.size === 0) {
        for (let i = 0; i < Math.min(12, itemPaths.length); i++) {
          next.add(itemPaths[i]);
        }
      }
      return next;
    });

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

    const cards = grid.querySelectorAll<HTMLElement>("[data-clip-path]");
    cards.forEach((el) => observer.observe(el));

    return () => observer.disconnect();
  }, [gridRef, itemPaths, rootMargin]);

  return visiblePaths;
}
