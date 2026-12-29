// Which control a controller's press goes to: the nearest one in that direction, as it is drawn on the screen. New
// pages need nothing of their own as long as what can be clicked is a button, a link or a form control.
import type { PadDirection } from "./controller_pads";

const CONTROLS = [
  "button",
  "a[href]",
  "input",
  "select",
  "textarea",
  "[role=button]",
  "[role=tab]",
  "[role=menuitem]",
  "[role=menuitemradio]",
  "[role=menuitemcheckbox]",
  "[role=option]",
  "[role=combobox]",
  "[tabindex]",
]
  .map((selector) => `${selector}:not(:disabled, [aria-disabled=true], [aria-hidden=true], [type=hidden])`)
  .join(",");

/** Controls whose container moves the Tab key's stop between them: all but one have tabindex -1. */
const ROVING = /^(tab|menuitem|menuitemradio|menuitemcheckbox|option|radio)$/;

/** Inputs drawn by something around them (MUI's switch, checkbox and slider keep theirs see-through). */
const DRAWN_AROUND = ".MuiSwitch-root, .MuiCheckbox-root, .MuiRadio-root, .MuiSlider-root, .MuiInputBase-root";

/** The element a control is seen as: what the ring goes around, and where it is for the moves. */
export const boxOf = (control: Element): Element =>
  control.matches("input, textarea, [role=combobox]") ? control.closest(DRAWN_AROUND) ?? control : control;

/**
 * Whether `el` is one of the buttons of `row`, itself a control: inside it, or drawn over it by something next to it (a
 * `<button>` can hold no other: the highlights' rows, a text box's own buttons).
 */
const isOfRow = (row: Element, el: Element): boolean => {
  if (row === el) {
    return false;
  }
  if (row.contains(el)) {
    return true;
  }
  const after = (row.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
  if (!after || !row.parentElement?.contains(el) || boxOf(row) === boxOf(el)) {
    return false;
  }
  const [outer, inner] = [boxOf(row).getBoundingClientRect(), boxOf(el).getBoundingClientRect()];
  return (
    inner.width < outer.width &&
    inner.left >= outer.left - 1 &&
    inner.right <= outer.right + 1 &&
    inner.top >= outer.top - 1 &&
    inner.bottom <= outer.bottom + 1
  );
};

const isShown = (control: HTMLElement): boolean => {
  const box = boxOf(control);
  const { width, height } = box.getBoundingClientRect();
  if (width <= 0 || height <= 0 || control.closest("[inert]")) {
    return false;
  }
  return (
    typeof box.checkVisibility !== "function" ||
    box.checkVisibility({ opacityProperty: true, visibilityProperty: true })
  );
};

const isControl = (el: HTMLElement) => el.tabIndex >= 0 || ROVING.test(el.getAttribute("role") ?? "");

/** The controls under `root` a controller can go to. */
export const controlsIn = (root: ParentNode): HTMLElement[] =>
  Array.from(root.querySelectorAll<HTMLElement>(CONTROLS)).filter((el) => isControl(el) && isShown(el));

/** The pop-up on top (a dialog, a menu, a dropdown's list), which the moves stay inside of; null without one. */
export const topOverlay = (): HTMLElement | null => {
  const open = Array.from(
    document.querySelectorAll<HTMLElement>(".MuiModal-root, [role=dialog], [role=menu], [role=listbox]"),
  ).filter((el) => {
    // (MUI hides what is under a modal with aria-hidden; a tooltip or a kept, closed menu is not shown.)
    const { width, height } = el.getBoundingClientRect();
    return !el.closest("[aria-hidden=true]") && width > 0 && height > 0 && getComputedStyle(el).visibility !== "hidden";
  });
  const last = open.at(-1);
  // Its outermost open part: the modal a menu's list is in, the dialog a list is part of.
  return last ? open.find((el) => el.contains(last)) ?? last : null;
};

/** The launcher's columns: a move up or down stays in its own. */
const AREAS = "main, [data-testid=sidebar], [data-testid^=players-rail]";
const areaOf = (el: Element, scope: Element) => {
  const area = el.closest(AREAS);
  return area && scope.contains(area) ? area : scope;
};

/** The pages' bar under the page (page_bar.tsx): from the page it is down, never sideways. */
const BAR = "[data-testid=sidebar][data-bar]";

type Box = { left: number; right: number; top: number; bottom: number };

/** From one side to the other of two spans on the axis across the move: 0 where they overlap. */
const apart = (a0: number, a1: number, b0: number, b1: number) => Math.max(0, b0 - a1, a0 - b1);
/** How well they line up: by their starts, middles or ends, whichever fits best. */
const offLine = (a0: number, a1: number, b0: number, b1: number) =>
  Math.min(Math.abs(a0 - b0), Math.abs(a1 - b1), Math.abs(a0 + a1 - b0 - b1) / 2);

/** How far `to` is from `from` in `dir` (less is nearer), and whether they overlap across it; null when it isn't there. */
export const distance = (from: Box, to: Box, dir: PadDirection): { score: number; overlaps: boolean } | null => {
  const sideways = dir === "left" || dir === "right";
  const gap = {
    left: from.left - to.right,
    right: to.left - from.right,
    up: from.top - to.bottom,
    down: to.top - from.bottom,
  }[dir];
  // (A few pixels over each other: focus outlines, negative margins.)
  if (gap < -4) {
    return null;
  }
  const across = sideways
    ? ([from.top, from.bottom, to.top, to.bottom] as const)
    : ([from.left, from.right, to.left, to.right] as const);
  const side = apart(...across);
  return { score: Math.max(0, gap) + side * 3 + offLine(...across) * 0.2, overlaps: side === 0 };
};

const nearest = (from: Box, controls: HTMLElement[], dir: PadDirection, onlyOverlapping: boolean) => {
  let best: { el: HTMLElement; score: number } | null = null;
  for (const el of controls) {
    const found = distance(from, boxOf(el).getBoundingClientRect(), dir);
    if (found && (found.overlaps || !onlyOverlapping) && (best === null || found.score < best.score)) {
      best = { el, score: found.score };
    }
  }
  return best?.el ?? null;
};

/**
 * A row across the page that a move up or down never passes over, also where none of its controls is right above or
 * below (Home's Play buttons, at the left under a button at the right). "start": it is entered at its first control,
 * not at the nearest one (a small switch beside the button that the row is for).
 */
const BAND = "[data-controller-band]";

/** Where a move from `box`, outside of the bands, enters the first one on its way to `next`; null when none is. */
const enterBand = (box: Box, dir: "up" | "down", controls: HTMLElement[], area: Element, next: HTMLElement | null) => {
  const down = dir === "down";
  /** How far on in the move's direction an element starts. */
  const ahead = ({ top, bottom }: Box) => (down ? top - box.bottom : box.top - bottom);
  const end = next ? ahead(boxOf(next).getBoundingClientRect()) : Infinity;
  const bands = Array.from(area.querySelectorAll<HTMLElement>(BAND))
    .map((el) => ({ el, at: ahead(el.getBoundingClientRect()), inside: controls.filter((c) => el.contains(c)) }))
    .filter(({ el, at, inside }) => inside.length > 0 && at >= -4 && (at <= end || el.contains(next)))
    .sort((a, b) => a.at - b.at);
  if (bands.length === 0) {
    return null;
  }
  const [{ el, inside }] = bands;
  // Its line at the side the move comes from.
  const boxes = inside.map((control) => ({ control, at: boxOf(control).getBoundingClientRect() }));
  const edge = boxes.reduce((a, b) => (ahead(b.at) < ahead(a.at) ? b : a)).at;
  const line = boxes.filter(({ at }) => apart(edge.top, edge.bottom, at.top, at.bottom) === 0);
  return el.getAttribute("data-controller-band") === "start"
    ? line.reduce((a, b) => (b.at.left < a.at.left ? b : a)).control
    : nearest(
        box,
        line.map(({ control }) => control),
        dir,
        false,
      );
};

/** On the screen now, and not under something else or scrolled out of its list. */
const inView = (el: HTMLElement): boolean => {
  const { left, right, top, bottom } = boxOf(el).getBoundingClientRect();
  const hit = document.elementFromPoint?.((left + right) / 2, (top + bottom) / 2);
  return hit != null && (boxOf(el).contains(hit) || hit.contains(el));
};

/**
 * The control a move from `from` goes to, in `scope` (the page, or the pop-up on top). Left and right go along the row,
 * also into the buttons in or over a row that is itself a button, and past the column's end into the next column; up and
 * down stay in the column, and pass over no BAND.
 */
export const nextControl = (from: HTMLElement, dir: PadDirection, scope: HTMLElement): HTMLElement | null => {
  const all = controlsIn(scope);
  const box = boxOf(from).getBoundingClientRect();
  const row = all.find((el) => isOfRow(el, from));
  const sideways = dir === "left" || dir === "right";

  if (sideways) {
    // The row's own buttons.
    const inside = all.filter((el) => el !== from && isOfRow(row ?? from, el));
    if (row) {
      const next = nearest(box, inside, dir, true);
      if (next || dir === "left") {
        return next ?? row;
      }
    } else if (dir === "right" && inside.length > 0) {
      return inside.reduce((a, b) =>
        boxOf(b).getBoundingClientRect().left < boxOf(a).getBoundingClientRect().left ? b : a,
      );
    }
  }

  const outside = all.filter(
    (el) => el !== from && el !== row && !isOfRow(from, el) && !isOfRow(el, from) && !(row && isOfRow(row, el)),
  );
  const area = areaOf(from, scope);
  const here = outside.filter((el) => areaOf(el, scope) === area);
  const elsewhere = () => outside.filter((el) => areaOf(el, scope) !== area && inView(el));
  const bar = scope.querySelector<HTMLElement>(BAR);
  const acrossBar = (a: Element, b: Element) => (a === bar && b.matches("main")) || (b === bar && a.matches("main"));
  const start = row && sideways ? row.getBoundingClientRect() : box;
  if (sideways) {
    // (A row's inner button is part of its row: the row is what is next to this.)
    const rows = (els: HTMLElement[]) => els.filter((el) => !els.some((other) => isOfRow(other, el)));
    return (
      nearest(start, rows(here), dir, true) ??
      nearest(start, rows(elsewhere().filter((el) => !acrossBar(area, areaOf(el, scope)))), dir, false) ??
      nearest(start, rows(here), dir, false)
    );
  }
  const band = from.closest(BAND);
  let next = band
    ? nearest(
        box,
        here.filter((el) => band.contains(el)),
        dir,
        false,
      )
    : null;
  if (!next) {
    next = nearest(box, here, dir, false);
    next = enterBand(box, dir, here, area, next) ?? next;
  }
  if (!next && bar && dir === "down" && area.matches("main")) {
    // Past the page's end: the bar, at the page that is open.
    next = bar.querySelector<HTMLElement>("[aria-current=page]") ?? firstControl(bar);
  } else if (!next && area === bar && dir === "up") {
    // Back up to the page, also where nothing is right over it.
    next = nearest(
      box,
      elsewhere().filter((el) => el.closest("main")),
      dir,
      false,
    );
  }
  next ??= nearest(box, elsewhere(), dir, true);
  // From a row's button to the next row's, when that has one there too.
  const same = row && next ? here.filter((el) => isOfRow(next, el)) : [];
  return nearest(box, same, dir, true) ?? next;
};

export const isTextBox = (el: Element) =>
  el.matches("textarea, input:not([type=checkbox], [type=radio], [type=range], [type=button], [type=submit])");

/** Where the moves start in `scope`: the control nearest to `near` (where the last one was), or its first one. */
export const firstControl = (scope: ParentNode, near?: Box): HTMLElement | null => {
  const all = controlsIn(scope);
  // Not at a box to type in (Settings' search), unless there is nothing else.
  const others = all.filter((el) => !isTextBox(el));
  const controls = others.length > 0 ? others : all;
  if (near) {
    const far = (el: HTMLElement) => {
      const box = boxOf(el).getBoundingClientRect();
      return (
        apart(near.left, near.right, box.left, box.right) +
        apart(near.top, near.bottom, box.top, box.bottom) +
        Math.hypot(near.left - box.left, near.top - box.top) * 0.1
      );
    };
    return controls.reduce<HTMLElement | null>((a, b) => (a === null || far(b) < far(a) ? b : a), null);
  }
  // The top one, and the leftmost of its row.
  return controls.reduce<HTMLElement | null>((a, b) => {
    if (a === null) {
      return b;
    }
    const [x, y] = [boxOf(a).getBoundingClientRect(), boxOf(b).getBoundingClientRect()];
    const sameRow = apart(x.top, x.bottom, y.top, y.bottom) === 0;
    return (sameRow ? y.left < x.left : y.top < x.top) ? b : a;
  }, null);
};
