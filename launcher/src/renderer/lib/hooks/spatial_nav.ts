import type { GamepadDirection } from "./use_gamepad_nav";

const FOCUSABLE_SELECTOR = [
  'button:not(:disabled):not([tabindex="-1"])',
  'a[href]:not([tabindex="-1"])',
  'input:not(:disabled):not([type="hidden"]):not([tabindex="-1"])',
  'select:not(:disabled):not([tabindex="-1"])',
  'textarea:not(:disabled):not([tabindex="-1"])',
  '[role="button"]:not([aria-disabled="true"]):not([tabindex="-1"])',
  '[role="tab"]:not([aria-disabled="true"]):not([tabindex="-1"])',
  '[role="menuitem"]:not([aria-disabled="true"]):not([tabindex="-1"])',
  '[role="option"]:not([aria-disabled="true"]):not([tabindex="-1"])',
  '[tabindex]:not([tabindex="-1"])',
].join(", ");

const isVisible = (el: HTMLElement): boolean => {
  if (el.closest("[hidden]") || el.getAttribute("aria-hidden") === "true") {
    return false;
  }
  const style = getComputedStyle(el);
  if (style.display === "none" || style.visibility === "hidden" || style.pointerEvents === "none") {
    return false;
  }
  // MUI renders native inputs inside Switch/Checkbox/Radio/Slider at opacity: 0; treat them as visible if their box is.
  const isNativeControl =
    el instanceof HTMLInputElement && (el.type === "checkbox" || el.type === "radio" || el.type === "range");
  if (!isNativeControl && Number.parseFloat(style.opacity) === 0) {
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

const isShownOverlay = (el: HTMLElement): boolean => {
  if (el.getAttribute("aria-hidden") === "true") {
    return false;
  }
  const cs = getComputedStyle(el);
  if (cs.display === "none" || cs.visibility === "hidden") {
    return false;
  }
  const rect = el.getBoundingClientRect();
  return rect.width > 0 && rect.height > 0 && rect.right > 0 && rect.left < window.innerWidth;
};

/** Returns the top-most blocking modal dialog, menu, or listbox so controller focus stays inside it. */
export const getActiveOverlay = (): HTMLElement | null => {
  const overlays = Array.from(
    document.querySelectorAll<HTMLElement>('[role="dialog"], [role="menu"], [role="listbox"], .MuiDrawer-paper'),
  ).filter((el) => {
    if (el.closest('[data-testid="left-menu-drawer"], [data-testid="global-social-drawer"]')) {
      return false;
    }
    return isShownOverlay(el);
  });
  return overlays.at(-1) ?? null;
};

/** Returns currently visible persistent controller-mode sidebars so focus can cross between panels and center. */
export const getOpenPersistentDrawers = (): { left: HTMLElement | null; right: HTMLElement | null } => {
  const left = document.querySelector<HTMLElement>('[data-testid="left-menu-drawer"] .MuiDrawer-paper');
  const right = document.querySelector<HTMLElement>('[data-testid="global-social-drawer"] .MuiDrawer-paper');
  return {
    left: left && isShownOverlay(left) ? left : null,
    right: right && isShownOverlay(right) ? right : null,
  };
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
    if (el === from) {
      continue;
    }
    const r = el.getBoundingClientRect();
    const enteringRowAction = from.contains(el) && dir === "right" && r.left >= fr.left + fr.width * 0.4;
    const exitingRowAction = el.contains(from) && dir === "left" && fr.left >= r.left + r.width * 0.4;
    if ((el.contains(from) || from.contains(el)) && !enteringRowAction && !exitingRowAction) {
      continue;
    }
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
    const overlaps = horizontal ? r.bottom > fr.top && r.top < fr.bottom : r.right > fr.left && r.left < fr.right;
    // Prevent horizontal stick moves from jumping up/down to slightly offset controls in other rows.
    if (horizontal && !overlaps && Math.abs(dx) < Math.abs(dy) * 2) {
      continue;
    }
    const primary = horizontal
      ? Math.max(0, dir === "right" ? r.left - fr.right : fr.left - r.right) || Math.abs(dx)
      : Math.max(0, dir === "down" ? r.top - fr.bottom : fr.top - r.bottom) || Math.abs(dy);
    const secondary = horizontal ? Math.abs(dy) : Math.abs(dx);
    const weight = overlaps ? 0.35 : 2.4;
    const score = primary + secondary * weight;
    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }

  if (best && (dir === "down" || dir === "up")) {
    const row = best.closest<HTMLElement>("[data-nav-row]");
    if (row && !row.contains(from)) {
      const preferred = row.querySelector<HTMLElement>("[data-nav-default]");
      if (preferred && candidates.includes(preferred)) {
        return preferred;
      }
    }
  }

  return best;
};
