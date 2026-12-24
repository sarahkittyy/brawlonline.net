// What a controller's presses do in the launcher: they move the focus and press what has it, with the page's own
// clicks and keys, so a page needs no code for controllers.
import type { PadAction, PadDirection } from "./controller_pads";
import { boxOf, firstControl, isTextBox, nextControl, topOverlay } from "./spatial_nav";

/** A name whose right-click menu is the player menu (UserName): the menu button opens it for the row it is in. */
const PLAYER_MENU = "[data-player-menu]";

type Place = { left: number; right: number; top: number; bottom: number };
/** The last control a press went to, and where it was: the start again when a list drew it anew or it is gone. */
let last: { el: HTMLElement; place: Place; inOverlay: boolean } | null = null;

const focused = (scope: HTMLElement): HTMLElement | null => {
  const el = document.activeElement;
  if (!(el instanceof HTMLElement) || el === document.body || !scope.contains(el)) {
    return null;
  }
  // (A dialog's or a menu's own box has the focus when it opens: nothing in it is picked yet.)
  return el.tabIndex >= 0 || el.matches("[role=menuitem], [role=option], [role=tab]") ? el : null;
};

const scrollerOf = (el: Element): HTMLElement | null => {
  for (let up = el.parentElement; up; up = up.parentElement) {
    if (up.scrollHeight > up.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(up).overflowY)) {
      return up;
    }
  }
  return null;
};

/** Sent to a list the player scrolls with the controller: its scroll is theirs, as after a wheel's turn. */
export const CONTROLLER_SCROLL = "controller-scroll";

/** Where a scrolled list shows `el` no more. */
const scrolledOut = (el: Element, list: HTMLElement): boolean => {
  const [inner, outer] = [boxOf(el).getBoundingClientRect(), list.getBoundingClientRect()];
  return inner.bottom <= outer.top || inner.top >= outer.bottom;
};

/** How far from its list's edges a control is kept, where there is room. */
const CLEAR = 64;

/** Scrolls every list `el` is in so that it is clear of their edges (sticky headers, fades). */
const keepInView = (el: Element) => {
  const box = boxOf(el);
  box.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  for (let list = scrollerOf(box); list; list = scrollerOf(list)) {
    const [inner, outer] = [box.getBoundingClientRect(), list.getBoundingClientRect()];
    const clear = Math.max(0, Math.min(CLEAR, (outer.height - inner.height) / 2));
    if (inner.top < outer.top + clear) {
      list.scrollTop -= outer.top + clear - inner.top;
    } else if (inner.bottom > outer.bottom - clear) {
      list.scrollTop += inner.bottom - (outer.bottom - clear);
    }
  }
};

const remember = (el: HTMLElement) => {
  const { left, right, top, bottom } = boxOf(el).getBoundingClientRect();
  last = { el, place: { left, right, top, bottom }, inOverlay: topOverlay() !== null };
};

const goTo = (el: HTMLElement | null) => {
  if (el) {
    el.focus({ preventScroll: true });
    keepInView(el);
    remember(el);
  }
};

/** Nothing in `scope` has the focus: where it was last, if that is just gone, or the first control. */
const start = (scope: HTMLElement, overlay: boolean) => {
  const main = document.querySelector<HTMLElement>("main");
  const near = !overlay && last && !last.inOverlay && !last.el.isConnected ? last.place : undefined;
  goTo(
    (near ? firstControl(scope, near) : null) ?? (overlay || !main ? null : firstControl(main)) ?? firstControl(scope),
  );
};

/** A key as the page's own handlers (React's, mousetrap's) read it. */
const pressKey = (target: EventTarget, key: string, code: number) => {
  const event = new KeyboardEvent("keydown", { key, code: key, bubbles: true, cancelable: true });
  // (The constructor leaves these two at 0, and mousetrap reads them.)
  Object.defineProperty(event, "keyCode", { get: () => code });
  Object.defineProperty(event, "which", { get: () => code });
  target.dispatchEvent(event);
};

/** One step of a slider, as its arrow key does. */
const stepSlider = (slider: HTMLInputElement, up: boolean) => {
  const before = slider.value;
  if (slider.step === "any") {
    // MUI's slider that stops only at its marks: from any change it goes to the next one (stepUp throws here).
    slider.valueAsNumber += ((Number(slider.max) - Number(slider.min)) / 100) * (up ? 1 : -1);
  } else if (up) {
    slider.stepUp();
  } else {
    slider.stepDown();
  }
  const { value } = slider;
  if (value !== before) {
    // (React hears a change only of a value it did not set itself.)
    slider.value = before;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(slider, value);
    slider.dispatchEvent(new Event("input", { bubbles: true }));
    slider.dispatchEvent(new Event("change", { bubbles: true }));
  }
};

const isSlider = (el: Element): el is HTMLInputElement => el.matches("input[type=range]");

/** The right stick's speed, in the page's pixels a second. */
const SCROLL_SPEED = 1100;
/** What is left of the last step: a list scrolls by whole pixels. */
let scrollRest = 0;
/** The list the stick scrolls, from its first push until it is let go or something else is done. */
let scrolling: { list: HTMLElement; sideways: boolean; at: number } | null = null;
/** The stick scrolled since the last move: what has the focus may be off the screen. */
let scrolledAway = false;

const canScroll = (el: HTMLElement, sideways: boolean) =>
  sideways
    ? el.scrollWidth > el.clientWidth + 1 && /auto|scroll/.test(getComputedStyle(el).overflowX)
    : el.scrollHeight > el.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(el).overflowY);

/** The list around what has the focus, or else the page's largest. */
const listToScroll = (sideways: boolean): HTMLElement | null => {
  const scope = topOverlay() ?? document.body;
  const from = focused(scope);
  if (!sideways && from) {
    const chat = from.closest<HTMLElement>("[data-testid=global-chat]");
    const lines = chat?.querySelector<HTMLElement>("[data-testid=global-chat-lines]");
    if (lines && canScroll(lines, false)) {
      return lines;
    }
  }
  let list: HTMLElement | null = null;
  for (let up: HTMLElement | null = from; up && list === null && scope.contains(up); up = up.parentElement) {
    list = canScroll(up, sideways) ? up : null;
  }
  if (list === null && !sideways) {
    const main = scope === document.body ? document.querySelector<HTMLElement>("main") : null;
    // (Nothing picked yet, or the bar under the page: a page that is one long list scrolls that, not itself.)
    const root = main ?? scope;
    const lists = [root, ...Array.from(root.querySelectorAll<HTMLElement>("*"))].filter((el) => canScroll(el, false));
    list = lists.reduce<HTMLElement | null>(
      (a, b) => (a === null || b.clientHeight * b.clientWidth > a.clientHeight * a.clientWidth ? b : a),
      null,
    );
  }
  return list;
};

/** The right stick: a list scrolls; what has the focus keeps it. */
export const scroll = (dir: PadDirection, ms: number) => {
  const sideways = dir === "left" || dir === "right";
  const now = performance.now();
  if (
    scrolling === null ||
    scrolling.sideways !== sideways ||
    !scrolling.list.isConnected ||
    now - scrolling.at > 200
  ) {
    const list = listToScroll(sideways);
    scrolling = list && { list, sideways, at: now };
    scrollRest = 0;
  }
  if (scrolling === null) {
    return;
  }
  scrolling.at = now;
  scrolledAway = true;
  const by = (SCROLL_SPEED * ms) / 1000 + scrollRest;
  const whole = Math.floor(by);
  scrollRest = by - whole;
  scrolling.list[sideways ? "scrollLeft" : "scrollTop"] += dir === "down" || dir === "right" ? whole : -whole;
  scrolling.list.dispatchEvent(new Event(CONTROLLER_SCROLL));
};

/** Our own slider (the theme's colour wheel) that A took hold of: the stick moves in it until A or B lets go. */
let grabbed: HTMLElement | null = null;
const GRABBED = "data-controller-grabbed";

const letGo = () => {
  grabbed?.removeAttribute(GRABBED);
  grabbed = null;
};

const ARROWS = {
  left: ["ArrowLeft", 37],
  up: ["ArrowUp", 38],
  right: ["ArrowRight", 39],
  down: ["ArrowDown", 40],
} as const;

export const move = (dir: PadDirection) => {
  const overlay = topOverlay();
  const scope = overlay ?? document.body;
  const from = focused(scope);
  if (grabbed !== null && grabbed !== from) {
    letGo();
  }
  if (!from) {
    start(scope, overlay !== null);
    return;
  }
  const around = scrolledAway ? scrollerOf(boxOf(from)) : null;
  scrolling = null;
  scrolledAway = false;
  if (around && scrolledOut(from, around)) {
    // The right stick scrolled away from it: on from what is on the screen, at the end it left by.
    const [at, seen] = [boxOf(from).getBoundingClientRect(), around.getBoundingClientRect()];
    const edge = at.bottom <= seen.top ? seen.top + CLEAR : seen.bottom - CLEAR;
    const there = firstControl(around, { left: at.left, right: at.right, top: edge, bottom: edge });
    if (there && !scrolledOut(there, around)) {
      goTo(there);
      return;
    }
  }
  if (isSlider(from) && (dir === "left" || dir === "right")) {
    stepSlider(from, dir === "right");
    return;
  }
  if (from.matches("[role=slider]") && (grabbed === from || dir === "left" || dir === "right")) {
    // The Theme Color wheel runs its own smooth 60fps analog loop while grabbed, so skip discrete repeats.
    if (grabbed === from && from.matches("[data-color-wheel]")) {
      return;
    }
    // One of our own (the theme's colour wheel): it hears the arrow keys itself, up and down once A has hold of it.
    const [key, code] = ARROWS[dir];
    pressKey(from, key, code);
    return;
  }
  let next = nextControl(from, dir, scope);
  if (next) {
    const fromChat = from.closest<HTMLElement>("[data-testid=global-chat]");
    const nextChat = next.closest<HTMLElement>("[data-testid=global-chat]");
    if (!fromChat && nextChat) {
      const preferred = nextChat.querySelector<HTMLElement>("[data-nav-default]:not(:disabled)");
      if (preferred) {
        next = preferred;
      }
    }
  }
  if (dir === "up" || dir === "down") {
    // A long text with no control in it is scrolled through, not jumped over.
    const list = scrollerOf(boxOf(from));
    const sign = dir === "down" ? 1 : -1;
    if (list) {
      const page = list.clientHeight * 0.6;
      const [here, there] = [boxOf(from), next && list.contains(next) ? boxOf(next) : null].map(
        (el) => el?.getBoundingClientRect().top,
      );
      const room = sign > 0 ? list.scrollHeight - list.clientHeight - list.scrollTop : list.scrollTop;
      const inList = there !== undefined;
      if (room > 1 && (!inList || Math.abs(there - (here ?? there)) > list.clientHeight)) {
        list.scrollTop += sign * page;
        list.dispatchEvent(new Event(CONTROLLER_SCROLL));
        if (room > CLEAR) {
          return;
        }
        // (Just the list's last bit, next to its first or last control: that, and on to what is past it.)
      }
    }
  }
  goTo(next);
};

const confirm = (scope: HTMLElement, overlay: boolean) => {
  const el = focused(scope);
  if (!el) {
    start(scope, overlay);
  } else if (el.matches("[role=combobox]") && !el.matches("input")) {
    // MUI's dropdown opens on a press or an arrow key, not on a click.
    pressKey(el, "ArrowDown", 40);
  } else if (el.matches("[role=slider]")) {
    const held = grabbed === el;
    letGo();
    if (!held) {
      grabbed = el;
      el.setAttribute(GRABBED, "");
    }
  } else if (!isTextBox(el) && !isSlider(el)) {
    remember(el);
    const { left, top, width, height } = boxOf(el).getBoundingClientRect();
    el.dispatchEvent(
      new MouseEvent("click", {
        bubbles: true,
        cancelable: true,
        detail: 1,
        clientX: left + width / 2,
        clientY: top + height / 2,
      }),
    );
  }
  // (A text box keeps the focus: it is typed in with the keyboard.)
};

const back = (scope: HTMLElement, overlay: boolean) => {
  if (grabbed !== null && grabbed === focused(scope)) {
    letGo();
    return;
  }
  letGo();
  if (overlay) {
    const el = document.activeElement;
    pressKey(el && scope.contains(el) ? el : scope, "Escape", 27);
    return;
  }
  const path = window.location.hash;
  // (Escape skips the set-up on its page: not with a button that means "back".)
  if (path.startsWith("#/landing")) {
    return;
  }
  // Escape at the page, not at what has the focus: Settings' search box keeps it for itself.
  pressKey(document.body, "Escape", 27);
  if (path.startsWith("#/main")) {
    requestAnimationFrame(() => {
      // Nothing to go back from: to the pages' list.
      if (window.location.hash === path && !topOverlay()) {
        goTo(document.querySelector<HTMLElement>("[data-testid=sidebar] [aria-current=page]"));
      }
    });
  }
};

/** The right click of what has the focus: the player menu of its row, or its own menu. */
const openMenu = (scope: HTMLElement) => {
  const el = focused(scope);
  if (!el) {
    return;
  }
  remember(el);
  const target = el.closest(PLAYER_MENU) ?? el.querySelector(PLAYER_MENU) ?? el;
  const { left, bottom, height, width } = boxOf(target).getBoundingClientRect();
  target.dispatchEvent(
    new MouseEvent("contextmenu", {
      bubbles: true,
      cancelable: true,
      button: 2,
      clientX: left + Math.min(24, width / 2),
      clientY: bottom - Math.min(6, height / 2),
    }),
  );
};

/** The page before or after this one in the sidebar. */
const turnPage = (step: 1 | -1) => {
  const pages = Array.from(document.querySelectorAll<HTMLElement>("[data-testid=sidebar] [data-testid^=nav-]"));
  const now = pages.findIndex((page) => page.getAttribute("aria-current") === "page");
  pages[(now + step + pages.length) % pages.length]?.click();
  // The new page starts at its first control.
  last = null;
  if (document.activeElement instanceof HTMLElement) {
    document.activeElement.blur();
  }
};

/** The section before or after the active one in Settings' index. */
const turnSettingsSection = (step: 1 | -1) => {
  const sections = Array.from(document.querySelectorAll<HTMLElement>("[data-testid^=settings-index-]:not(:disabled)"));
  if (sections.length === 0) {
    return;
  }
  const now = sections.findIndex((el) => el.getAttribute("aria-current") === "true");
  const base = now >= 0 ? now : 0;
  const target = sections[(base + step + sections.length) % sections.length];
  if (!target) {
    return;
  }
  target.click();
  const sectionId = target.dataset.testid?.replace("settings-index-", "");
  const section = sectionId ? document.querySelector<HTMLElement>(`[data-settings-section="${sectionId}"]`) : null;
  if (section) {
    last = null;
    goTo(firstControl(section));
  }
};

/** To the players' column, or back to the page from it. */
const goToFriends = () => {
  const rail = document.querySelector<HTMLElement>("[data-testid^=players-rail]");
  const main = document.querySelector<HTMLElement>("main");
  if (rail && main) {
    const inRail = rail.contains(document.activeElement);
    goTo(firstControl(inRail ? main : rail.querySelector("ul") ?? rail) ?? firstControl(inRail ? main : rail));
  }
};

export const act = (action: PadAction, openSettings: () => void) => {
  const overlay = topOverlay();
  const scope = overlay ?? document.body;
  switch (action) {
    case "confirm":
      confirm(scope, overlay !== null);
      return;
    case "back":
      back(scope, overlay !== null);
      return;
    case "menu":
      openMenu(scope);
      return;
    default:
  }
  // The rest is of the page: nothing changes behind a pop-up.
  if (overlay) {
    return;
  }
  const path = window.location.hash;
  if (path.startsWith("#/settings")) {
    if (action === "settings") {
      pressKey(document.body, "Escape", 27);
    } else if (action === "prevPage" || action === "nextPage") {
      turnSettingsSection(action === "nextPage" ? 1 : -1);
    }
  } else if (path.startsWith("#/main")) {
    if (action === "settings") {
      last = null;
      openSettings();
    } else if (action === "friends") {
      goToFriends();
    } else {
      turnPage(action === "nextPage" ? 1 : -1);
    }
  }
};
