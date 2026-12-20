import type { GamepadDirection } from "./use_gamepad_nav";

const FOCUSABLE_SELECTOR = [
  "button:not(:disabled)",
  "a[href]",
  'input:not(:disabled):not([type="hidden"])',
  "select:not(:disabled)",
  "textarea:not(:disabled)",
  '[role="button"]:not([aria-disabled="true"])',
  '[role="tab"]:not([aria-disabled="true"])',
  '[role="menuitem"]:not([aria-disabled="true"])',
  '[role="option"]:not([aria-disabled="true"])',
  '[tabindex]:not([tabindex="-1"])',
].join(", ");

const isVisible = (el: HTMLElement): boolean => {
  if (el.closest("[hidden]") || el.getAttribute("aria-hidden") === "true") {
    return false;
  }
  const style = getComputedStyle(el);
  if (
    style.display === "none" ||
    style.visibility === "hidden" ||
    style.pointerEvents === "none" ||
    Number.parseFloat(style.opacity) === 0
  ) {
    return false;
  }
  const rect = el.getBoundingClientRect();
  return rect.width > 0 && rect.height > 0;
};

export const getSpatialFocusables = (root: Element | Document): HTMLElement[] =>
  Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(isVisible);

/** Returns the top-most (then left-most) visible focusable element inside `root`. */
export const getTopFocusable = (root: Element | Document): HTMLElement | null => {
  const candidates = getSpatialFocusables(root);
  if (candidates.length === 0) {
    return null;
  }
  let best = candidates[0];
  let bestRect = best.getBoundingClientRect();
  for (let i = 1; i < candidates.length; i += 1) {
    const r = candidates[i].getBoundingClientRect();
    const sameRow = Math.abs(r.top - bestRect.top) < 12;
    if (sameRow ? r.left < bestRect.left : r.top < bestRect.top) {
      best = candidates[i];
      bestRect = r;
    }
  }
  return best;
};

/** Returns the top-most open modal dialog, menu, or listbox so controller focus stays inside it. */
export const getActiveOverlay = (): HTMLElement | null => {
  const overlays = Array.from(
    document.querySelectorAll<HTMLElement>('[role="dialog"], [role="menu"], [role="listbox"]'),
  ).filter((el) => {
    if (el.getAttribute("aria-hidden") === "true") {
      return false;
    }
    const rect = el.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0;
  });
  return overlays.at(-1) ?? null;
};

/**
 * Finds the nearest visible focusable element in `dir` using overlap-aware 2D scoring
 * so straight-line moves stay locked to rows/columns like a console UI.
 */
export const findNextInDirection = (
  from: HTMLElement,
  candidates: HTMLElement[],
  dir: GamepadDirection,
): HTMLElement | null => {
  const fr = from.getBoundingClientRect();
  const fx = fr.left + fr.width / 2;
  const fy = fr.top + fr.height / 2;

  let best: HTMLElement | null = null;
  let bestScore = Number.POSITIVE_INFINITY;

  for (const el of candidates) {
    if (el === from || el.contains(from) || from.contains(el)) {
      continue;
    }
    const r = el.getBoundingClientRect();
    const cx = r.left + r.width / 2;
    const cy = r.top + r.height / 2;
    const dx = cx - fx;
    const dy = cy - fy;

    if (dir === "left" && dx >= -4) {
      continue;
    }
    if (dir === "right" && dx <= 4) {
      continue;
    }
    if (dir === "up" && dy >= -4) {
      continue;
    }
    if (dir === "down" && dy <= 4) {
      continue;
    }

    const horizontal = dir === "left" || dir === "right";
    const primary = horizontal
      ? Math.max(0, dir === "right" ? r.left - fr.right : fr.left - r.right) || Math.abs(dx)
      : Math.max(0, dir === "down" ? r.top - fr.bottom : fr.top - r.bottom) || Math.abs(dy);
    const secondary = horizontal ? Math.abs(dy) : Math.abs(dx);
    const overlaps = horizontal ? r.bottom > fr.top && r.top < fr.bottom : r.right > fr.left && r.left < fr.right;
    const weight = overlaps ? 0.35 : 2.4;
    const score = primary + secondary * weight;
    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }

  return best;
};
