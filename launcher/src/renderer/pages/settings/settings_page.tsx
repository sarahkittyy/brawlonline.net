// The Settings window: every setting on one scrolling page, in two columns of groups (one where the window is narrow),
// and at the left the index of its sections, which follows the scroll and scrolls to a section when clicked. The box
// over the index searches: only the rows with its words stay, and the sections without any go grey in the index.
// "/settings/<path>" opens it scrolled to that path's part (paths.ts); with no path it opens where it was left.
import ArrowBackRoundedIcon from "@mui/icons-material/ArrowBackRounded";
import ClearRoundedIcon from "@mui/icons-material/ClearRounded";
import CloseIcon from "@mui/icons-material/Close";
import SearchRoundedIcon from "@mui/icons-material/SearchRounded";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React from "react";
import { useLocation } from "react-router-dom";

import { MenuPanelContent } from "@/app/left_menu_drawer";
import { clampWidth, ResizeEdge, SIDEBAR_SIZES, SIDEBAR_WIDTH_KEY } from "@/app/shell/resize_edge";
import { WindowDragStrip } from "@/app/shell/window_drag_strip";
import { BuildInfo } from "@/components/build_info/build_info";
import hintStyles from "@/lib/emissary/emissary_hint.module.css";
import { useEmissaryHintGlows } from "@/lib/emissary/use_emissary_hint";
import {
  findNextInDirection,
  getActiveOverlay,
  getOpenPersistentDrawers,
  getSpatialFocusables,
  getTopFocusable,
} from "@/lib/hooks/spatial_nav";
import type { GamepadDirection } from "@/lib/hooks/use_gamepad_nav";
import { useGamepadNav } from "@/lib/hooks/use_gamepad_nav";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useMousetrap } from "@/lib/hooks/use_mousetrap";
import { useSettingsModal } from "@/lib/hooks/use_settings_modal";
import { useTabMemory } from "@/lib/hooks/use_tab_memory";
import { animationsOff } from "@/lib/motion/animations_off";

import { flashesBrawlback } from "./addons_settings/paths";
import { SETTINGS_GROUP, SETTINGS_SECTION, SETTINGS_TARGETS, settingsSectionId } from "./paths";
import { searchMatches, SettingsSearchContext } from "./settings_kit";
import { SettingsPageMessages as Messages } from "./settings_page.messages";
import styles from "./settings_page.module.css";
import type { SettingsEntry, SettingsSection } from "./types";
import { isSettingsAction } from "./types";
import { useSettingsControllerMode } from "./use_settings_controller_mode";

// Optional: component tests render the page without its API (window.launcher).
const isMac = window.launcher?.bootstrap?.isMac === true;

/** How far under the page's top a section's start counts as reached (the index follows there): this part of its height. */
const FOLLOW_PART = 0.3;
/** How long a click's scroll may take before the index follows the scroll again. */
const SCROLL_HOLD_MS = 1000;
const TAB_MEMORY_KEY = "settings";

const Section = React.memo(function Section({
  section,
  query,
  hidden,
}: {
  section: SettingsSection;
  query: string;
  hidden: boolean;
}) {
  // Its name has the search's words: all of it shows.
  const showAll = query !== "" && searchMatches(section.name(), query);
  const search = React.useMemo(() => ({ query, showAll }), [query, showAll]);
  return (
    <section
      className={styles.section}
      id={settingsSectionId(section.id)}
      data-settings-section={section.id}
      hidden={hidden}
    >
      <h2 className={styles.sectionTitle}>
        {section.icon}
        {section.name()}
      </h2>
      <SettingsSearchContext.Provider value={search}>
        {section.bands.map((band, i) =>
          "full" in band ? (
            <div key={i}>{band.full}</div>
          ) : (
            <div key={i} className={styles.columns}>
              <div className={styles.column}>{band.left}</div>
              <div className={styles.column}>{band.right}</div>
            </div>
          ),
        )}
      </SettingsSearchContext.Provider>
    </section>
  );
});

/** Whether a section has something for the search: its name, a group's name, or a row. */
const sectionHasResults = (section: SettingsSection, query: string) => {
  if (searchMatches(section.name(), query)) {
    return true;
  }
  const element = document.getElementById(settingsSectionId(section.id));
  if (!element) {
    return false;
  }
  return Array.from(element.querySelectorAll("[data-setting-group-title], [data-setting-row]")).some((part) =>
    searchMatches(part.textContent, query),
  );
};

const FOCUSABLE_SELECTOR = [
  "button:not(:disabled)",
  "a[href]",
  'input:not(:disabled):not([type="hidden"])',
  "select:not(:disabled)",
  "textarea:not(:disabled)",
  '[tabindex]:not([tabindex="-1"])',
].join(", ");

const getFocusables = (root: HTMLElement | null): HTMLElement[] => {
  if (!root) {
    return [];
  }
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
    (el) => el.offsetParent !== null && !el.closest("[hidden]"),
  );
};

export const SettingsPage = React.memo(function SettingsPage({ entries }: { entries: SettingsEntry[] }) {
  const sections = React.useMemo(
    () => entries.filter((entry): entry is SettingsSection => !isSettingsAction(entry)),
    [entries],
  );
  const actions = React.useMemo(() => entries.filter(isSettingsAction), [entries]);
  const { close } = useSettingsModal();
  const location = useLocation();
  const addonsGlows = useEmissaryHintGlows();
  const setLastTab = useTabMemory((s) => s.setLastTab);
  const [controllerMode] = useSettingsControllerMode();
  const [storedSidebarWidth, setSidebarWidth] = useLocalStorage(SIDEBAR_WIDTH_KEY, SIDEBAR_SIZES.min);
  const sidebarWidth = clampWidth(storedSidebarWidth, SIDEBAR_SIZES);

  const navBox = React.useRef<HTMLElement>(null);
  const pillBox = React.useRef<HTMLElement>(null);
  const scrollBox = React.useRef<HTMLDivElement>(null);
  const searchInput = React.useRef<HTMLInputElement>(null);
  const editingSliderRef = React.useRef<HTMLInputElement | null>(null);

  const setSliderEditing = React.useCallback((input: HTMLInputElement | null) => {
    if (editingSliderRef.current && editingSliderRef.current !== input) {
      editingSliderRef.current.removeAttribute("data-slider-editing");
    }
    editingSliderRef.current = input;
    if (input) {
      input.setAttribute("data-slider-editing", "true");
    }
    document.dispatchEvent(new Event("ppo-slider-edit-change"));
  }, []);
  const [active, setActive] = React.useState(sections[0]?.id ?? "");
  const [typed, setTyped] = React.useState("");
  const query = typed.trim().toLowerCase();
  // While searching: the sections with something for it.
  const [found, setFound] = React.useState<ReadonlySet<string> | null>(null);

  // A click's (or a link's) scroll is on its way to this section: the index stays on it until the scroll ends.
  const heldFor = React.useRef<number | undefined>(undefined);
  const releaseHold = React.useCallback(() => {
    window.clearTimeout(heldFor.current);
    heldFor.current = undefined;
  }, []);

  /** The index follows the scroll: the last section whose start is at the page's top (or over it). */
  const follow = React.useCallback(() => {
    const box = scrollBox.current;
    if (!box || heldFor.current !== undefined) {
      return;
    }
    const top = box.getBoundingClientRect().top;
    const line = box.clientHeight * FOLLOW_PART;
    const atEnd = box.scrollTop > 0 && box.scrollTop + box.clientHeight >= box.scrollHeight - 2;
    let current: string | null = null;
    for (const section of sections) {
      const element = document.getElementById(settingsSectionId(section.id));
      if (!element || element.hidden) {
        continue;
      }
      // (The first one shown until the page has scrolled to another; the last one once it can scroll no further.)
      if (current === null || atEnd || (box.scrollTop > 0 && element.getBoundingClientRect().top - top <= line)) {
        current = section.id;
      }
    }
    if (current !== null) {
      setActive(current);
    }
  }, [sections]);

  /** Scrolls to a part (a section or a group, by its element's id); the index goes to its section at once. */
  const goTo = React.useCallback(
    (elementId: string, behavior: ScrollBehavior) => {
      const element = document.getElementById(elementId);
      if (!element) {
        return;
      }
      const section = element.closest<HTMLElement>("[data-settings-section]")?.dataset.settingsSection;
      if (section) {
        setActive(section);
      }
      releaseHold();
      heldFor.current = window.setTimeout(() => {
        heldFor.current = undefined;
        follow();
      }, SCROLL_HOLD_MS);
      element.scrollIntoView?.({ behavior: animationsOff() ? "auto" : behavior, block: "start" });
    },
    [follow, releaseHold],
  );

  React.useEffect(() => {
    const box = scrollBox.current;
    if (!box) {
      return;
    }
    let frame = 0;
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(follow);
    };
    const onScrollEnd = () => {
      releaseHold();
      follow();
    };
    box.addEventListener("scroll", onScroll, { passive: true });
    box.addEventListener("scrollend", onScrollEnd);
    window.addEventListener("resize", onScroll);
    return () => {
      cancelAnimationFrame(frame);
      box.removeEventListener("scroll", onScroll);
      box.removeEventListener("scrollend", onScrollEnd);
      window.removeEventListener("resize", onScroll);
    };
  }, [follow, releaseHold]);
  React.useEffect(() => releaseHold, [releaseHold]);

  // A link's part ("/settings/addons"), or the section it was left on. The parts above it may still grow as they
  // load (Add-ons' cards, Mod Versions' list), so the first time it goes there once more a moment later, unless the
  // player has scrolled by then.
  const opened = React.useRef(false);
  const touched = React.useRef(false);
  React.useLayoutEffect(() => {
    const first = !opened.current;
    opened.current = true;
    const path = location.pathname.replace(/^\/settings\/?/, "").split("/")[0];
    const lastTab = useTabMemory.getState().lastTab[TAB_MEMORY_KEY];
    const target = flashesBrawlback(location.state)
      ? SETTINGS_GROUP.brawlback
      : SETTINGS_TARGETS[path] ?? (first && lastTab ? settingsSectionId(lastTab) : undefined);
    if (!target) {
      return;
    }
    goTo(target, first ? "auto" : "smooth");
    if (!first) {
      return;
    }
    const again = window.setTimeout(() => {
      if (!touched.current) {
        goTo(target, "auto");
      }
    }, 300);
    return () => window.clearTimeout(again);
    // (location.key: a link to the part it is already at scrolls back to it.)
  }, [location.key, location.pathname, location.state, goTo]);

  React.useEffect(() => {
    if (active) {
      setLastTab(TAB_MEMORY_KEY, active);
    }
  }, [active, setLastTab]);

  // The search: which sections have something, and the page starts over at its top.
  React.useLayoutEffect(() => {
    setFound(query === "" ? null : new Set(sections.filter((s) => sectionHasResults(s, query)).map((s) => s.id)));
    if (opened.current && scrollBox.current && (query !== "" || touched.current)) {
      scrollBox.current.scrollTop = 0;
    }
  }, [query, sections]);
  React.useEffect(() => {
    releaseHold();
    follow();
  }, [found, follow, releaseHold]);

  useMousetrap("escape", close);
  useMousetrap("mod+f", (event) => {
    event.preventDefault();
    searchInput.current?.focus();
    searchInput.current?.select();
  });

  const touch = () => {
    touched.current = true;
  };

  const visibleSections = React.useMemo(
    () => (found === null ? sections : sections.filter((section) => found.has(section.id))),
    [sections, found],
  );

  const focusSectionFirst = React.useCallback((sectionId: string, scroll = true) => {
    const sectionEl = document.getElementById(settingsSectionId(sectionId));
    const target =
      getSpatialFocusables(sectionEl ?? scrollBox.current ?? document.body)[0] ?? getFocusables(sectionEl)[0];
    if (target) {
      target.focus({ preventScroll: true });
      if (scroll) {
        target.scrollIntoView?.({ behavior: animationsOff() ? "auto" : "smooth", block: "nearest" });
      }
    }
  }, []);

  const stepSection = React.useCallback(
    (delta: number) => {
      if (visibleSections.length === 0) {
        return;
      }
      const idx = visibleSections.findIndex((s) => s.id === active);
      const nextIdx = idx < 0 ? 0 : (idx + delta + visibleSections.length) % visibleSections.length;
      const nextId = visibleSections[nextIdx].id;
      touch();
      releaseHold();
      setActive(nextId);
      const box = scrollBox.current;
      const sectionEl = document.getElementById(settingsSectionId(nextId));
      if (box && sectionEl) {
        const top = sectionEl.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop - 24;
        box.scrollTop = Math.max(0, top);
      }
      heldFor.current = window.setTimeout(() => {
        heldFor.current = undefined;
        follow();
      }, 250);
      requestAnimationFrame(() => {
        focusSectionFirst(nextId, false);
      });
    },
    [visibleSections, active, follow, releaseHold, focusSectionFirst],
  );

  // When pressing Confirm on a section icon in the bottom pill, also jump its header right to the top.
  const goToSectionTop = React.useCallback(
    (sectionId: string) => {
      touch();
      releaseHold();
      setActive(sectionId);
      const box = scrollBox.current;
      const sectionEl = document.getElementById(settingsSectionId(sectionId));
      if (box && sectionEl) {
        const top = sectionEl.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop - 24;
        box.scrollTop = Math.max(0, top);
      }
      heldFor.current = window.setTimeout(() => {
        heldFor.current = undefined;
        follow();
      }, 250);
    },
    [follow, releaseHold],
  );

  const onGamepadDirection = React.useCallback(
    (dir: GamepadDirection) => {
      const el = document.activeElement instanceof HTMLElement ? document.activeElement : null;

      if (el instanceof HTMLInputElement && el.type === "range" && editingSliderRef.current === el) {
        if (dir === "left" || dir === "right") {
          const scope = el.closest<HTMLElement>('[data-focus-scope="slider"]');
          if (scope) {
            scope.dispatchEvent(
              new CustomEvent("ppo-slider-step", { detail: dir === "right" ? 1 : -1, bubbles: false }),
            );
            return;
          }
          const key = dir === "right" ? "ArrowRight" : "ArrowLeft";
          el.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
          el.dispatchEvent(new KeyboardEvent("keyup", { key, bubbles: true, cancelable: true }));
          return;
        }
        // Up/Down exits slider editing mode and moves naturally to the adjacent row.
        setSliderEditing(null);
      }

      if (el instanceof HTMLInputElement && (el.type === "text" || el.type === "search" || el.type === "")) {
        if (el.value.length > 0 && (dir === "left" || dir === "right")) {
          const atStart = (el.selectionStart ?? 0) === 0;
          const atEnd = (el.selectionEnd ?? el.value.length) === el.value.length;
          if ((dir === "left" && !atStart) || (dir === "right" && !atEnd)) {
            return;
          }
        }
      }

      const focusTarget = (target: HTMLElement | null) => {
        if (!target) {
          return false;
        }
        target.focus({ preventScroll: true });
        target.scrollIntoView?.({ behavior: animationsOff() ? "auto" : "smooth", block: "nearest", inline: "nearest" });
        return true;
      };

      const overlay = getActiveOverlay();
      if (overlay) {
        const list = getSpatialFocusables(overlay).filter((n) => n !== overlay);
        if (!el || !overlay.contains(el) || el === overlay) {
          focusTarget(getTopFocusable(overlay) ?? list[0] ?? null);
          return;
        }
        focusTarget(findNextInDirection(el, list, dir));
        return;
      }

      const drawers = getOpenPersistentDrawers();
      if (el && drawers.left?.contains(el)) {
        const list = getSpatialFocusables(drawers.left).filter((n) => n !== drawers.left);
        if (focusTarget(findNextInDirection(el, list, dir))) {
          return;
        }
        if (dir === "right" && scrollBox.current) {
          focusTarget(
            findNextInDirection(el, getSpatialFocusables(scrollBox.current), "right") ??
              getTopFocusable(scrollBox.current),
          );
        }
        return;
      }
      if (el && drawers.right?.contains(el)) {
        const list = getSpatialFocusables(drawers.right).filter((n) => n !== drawers.right);
        if (focusTarget(findNextInDirection(el, list, dir))) {
          return;
        }
        if (dir === "left" && scrollBox.current) {
          focusTarget(
            findNextInDirection(el, getSpatialFocusables(scrollBox.current), "left") ??
              getTopFocusable(scrollBox.current),
          );
        }
        return;
      }

      if (controllerMode) {
        const pillEl = pillBox.current;
        const mainEl = scrollBox.current;
        const sideEl = navBox.current;
        const inPill = el !== null && pillEl?.contains(el) === true;
        const inSide = el !== null && sideEl?.contains(el) === true;

        if (inSide && sideEl) {
          const list = getSpatialFocusables(sideEl);
          if (dir === "up" || dir === "down") {
            focusTarget(el ? findNextInDirection(el, list, dir) : list[0] ?? null);
            return;
          }
          if (dir === "right" && mainEl) {
            focusTarget(findNextInDirection(el!, getSpatialFocusables(mainEl), "right") ?? getTopFocusable(mainEl));
          }
          return;
        }

        if (inPill && pillEl) {
          if (dir === "left" || dir === "right") {
            const barEl = pillEl.querySelector<HTMLElement>('[data-testid="settings-pill-bar"]') ?? pillEl;
            const row = getSpatialFocusables(barEl).sort(
              (a, b) => a.getBoundingClientRect().left - b.getBoundingClientRect().left,
            );
            const idx = el ? row.indexOf(el) : -1;
            if (idx >= 0) {
              const next = row[idx + (dir === "right" ? 1 : -1)] ?? null;
              if (next) {
                next.focus({ preventScroll: true });
                next.scrollIntoView?.({ block: "nearest", inline: "nearest", behavior: "auto" });
                return;
              }
              if (dir === "left" && sideEl) {
                focusTarget(getTopFocusable(sideEl));
                return;
              }
              if (dir === "right" && drawers.right) {
                focusTarget(getTopFocusable(drawers.right));
                return;
              }
              return;
            }
            focusTarget(findNextInDirection(el, row, dir));
            return;
          }
          if (dir === "up") {
            focusSectionFirst(active);
          }
          return;
        }

        if (mainEl) {
          const pool = getSpatialFocusables(mainEl);
          if (!el || !mainEl.contains(el)) {
            focusTarget(getTopFocusable(mainEl) ?? pool[0] ?? null);
            return;
          }
          const next = findNextInDirection(el, pool, dir);
          if (focusTarget(next)) {
            return;
          }
          if (dir === "left" && sideEl) {
            const leftPool = getSpatialFocusables(sideEl);
            focusTarget(
              sideEl.querySelector<HTMLElement>('[data-testid="left-menu-settings"]') ??
                findNextInDirection(el, leftPool, "left") ??
                getTopFocusable(sideEl),
            );
            return;
          }
          if (dir === "right" && drawers.right) {
            const rightPool = getSpatialFocusables(drawers.right).filter((n) => n !== drawers.right);
            focusTarget(findNextInDirection(el, rightPool, "right") ?? getTopFocusable(drawers.right));
            return;
          }
          if (dir === "down" && pillEl) {
            const activePill = pillEl.querySelector<HTMLElement>('[aria-current="true"]');
            focusTarget(activePill ?? getTopFocusable(pillEl));
          }
        }
        return;
      }

      const inNav = el !== null && navBox.current?.contains(el) === true;
      const inMain = el !== null && scrollBox.current?.contains(el) === true;

      if (dir === "left" && inMain) {
        const mainPool = getSpatialFocusables(scrollBox.current!);
        const nextInMain = el ? findNextInDirection(el, mainPool, "left") : null;
        if (focusTarget(nextInMain)) {
          return;
        }
        const activeBtn = navBox.current?.querySelector<HTMLElement>(`[data-testid="settings-index-${active}"]`);
        (activeBtn ?? getFocusables(navBox.current)[0])?.focus();
        return;
      }

      if (dir === "right" && inNav) {
        focusSectionFirst(active);
        return;
      }

      if (dir === "right" && inMain && scrollBox.current) {
        const mainPool = getSpatialFocusables(scrollBox.current);
        focusTarget(el ? findNextInDirection(el, mainPool, "right") : null);
        return;
      }

      if (dir === "down" || dir === "up") {
        const container = inNav ? navBox.current : scrollBox.current;
        if (!container) {
          return;
        }
        const list = getSpatialFocusables(container);
        if (list.length === 0) {
          return;
        }
        const next = el ? findNextInDirection(el, list, dir) : list[0];
        focusTarget(next);
      }
    },
    [active, controllerMode, focusSectionFirst, setSliderEditing],
  );

  const onGamepadConfirm = React.useCallback(() => {
    const el = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (el instanceof HTMLInputElement && el.type === "range") {
      setSliderEditing(editingSliderRef.current === el ? null : el);
      return;
    }
    const drawers = getOpenPersistentDrawers();
    if (
      el &&
      (navBox.current?.contains(el) ||
        scrollBox.current?.contains(el) ||
        pillBox.current?.contains(el) ||
        drawers.left?.contains(el) ||
        drawers.right?.contains(el))
    ) {
      el.click();
      return;
    }
    focusSectionFirst(active);
  }, [active, focusSectionFirst, setSliderEditing]);

  const onGamepadBack = React.useCallback(() => {
    const el = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (editingSliderRef.current) {
      setSliderEditing(null);
      return;
    }
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
      el.blur();
      return;
    }
    close();
  }, [close, setSliderEditing]);

  const gamepad = useGamepadNav({
    onDirection: onGamepadDirection,
    onConfirm: onGamepadConfirm,
    onBack: onGamepadBack,
    onPrevTab: () => stepSection(-1),
    onNextTab: () => stepSection(1),
  });

  React.useEffect(() => {
    document.documentElement.toggleAttribute("data-gamepad-active", gamepad.connected);
    return () => {
      document.documentElement.removeAttribute("data-gamepad-active");
    };
  }, [gamepad.connected]);

  const entry = (item: SettingsEntry) => {
    if (isSettingsAction(item)) {
      return (
        <button key={item.name()} type="button" className={styles.entry} onClick={item.onClick}>
          {item.icon}
          <span className={styles.entryName}>{item.name()}</span>
        </button>
      );
    }
    const none = found !== null && !found.has(item.id);
    return (
      <button
        key={item.id}
        type="button"
        className={clsx(
          styles.entry,
          item.id === active && !none && styles.entryOn,
          none && styles.entryNone,
          addonsGlows && item.id === SETTINGS_SECTION.addons && hintStyles.glow,
        )}
        aria-current={item.id === active && !none ? "true" : undefined}
        disabled={none}
        onClick={() => {
          touch();
          goTo(settingsSectionId(item.id), "smooth");
        }}
        data-testid={`settings-index-${item.id}`}
      >
        {item.icon}
        <span className={styles.entryName}>{item.name()}</span>
      </button>
    );
  };
  const isAside = (item: SettingsEntry) => isSettingsAction(item) || item.aside === true;

  const activeSection = sections.find((s) => s.id === active);
  const prevLabel = gamepad.kind === "standard" ? "LB" : "L";
  const nextLabel = gamepad.kind === "standard" ? "RB" : "R";

  const searchBar = (
    <label className={clsx(styles.search, controllerMode && styles.controllerSearch)}>
      <SearchRoundedIcon />
      <input
        ref={searchInput}
        className={styles.searchInput}
        value={typed}
        placeholder={Messages.search()}
        aria-label={Messages.search()}
        spellCheck={false}
        onChange={(e) => {
          touch();
          setTyped(e.target.value);
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            // Esc empties the search first; with nothing typed it leaves the box (and Esc again closes Settings).
            e.stopPropagation();
            if (typed !== "") {
              setTyped("");
            } else {
              e.currentTarget.blur();
            }
          }
        }}
        data-testid="settings-search"
      />
      {typed !== "" && (
        <button
          type="button"
          className={styles.searchClear}
          aria-label={Messages.close()}
          onClick={() => {
            setTyped("");
            searchInput.current?.focus();
          }}
        >
          <ClearRoundedIcon />
        </button>
      )}
    </label>
  );

  return (
    <div
      className={clsx(styles.window, isMac && styles.mac, controllerMode && styles.controllerWindow, "ppoPageEnter")}
    >
      {controllerMode ? (
        <nav
          ref={navBox}
          className={clsx(styles.side, styles.controllerSide)}
          style={{ width: sidebarWidth }}
          id="settings-view"
        >
          <MenuPanelContent onClose={close} />
        </nav>
      ) : (
        <nav ref={navBox} className={styles.side} style={{ width: sidebarWidth }} id="settings-view">
          {searchBar}
          {entries.filter((item) => !isAside(item)).map(entry)}
          <div className={styles.fill} />
          <div className={styles.line} />
          {entries.filter((item) => !isSettingsAction(item) && item.aside === true).map(entry)}
          <div className={styles.footerRow}>
            <BuildInfo className={styles.build} enableAdvancedUserClick={true} />
            {actions.map((action) => (
              <button key={action.name()} type="button" className={styles.footerLink} onClick={action.onClick}>
                {action.name()}
              </button>
            ))}
          </div>
          {gamepad.connected && (
            <div className={styles.controllerHint}>{Messages.controllerHint(gamepad.kind !== "standard")}</div>
          )}
        </nav>
      )}
      <ResizeEdge
        side="left"
        width={sidebarWidth}
        folded={false}
        sizes={{ ...SIDEBAR_SIZES, foldSnap: 0 }}
        testId="settings-sidebar-edge"
        onChange={(next) => setSidebarWidth(next ?? SIDEBAR_SIZES.min)}
      />
      <div className={styles.controllerContent}>
        <div
          ref={scrollBox}
          className={clsx(styles.main, controllerMode && styles.controllerMain)}
          onWheel={touch}
          onPointerDown={touch}
          onKeyDown={touch}
          data-testid="settings-page"
        >
          <div className={clsx(styles.page, controllerMode && styles.controllerPage)}>
            {controllerMode && (
              <div className={styles.controllerTopBar}>
                <h1 className={styles.controllerTitle}>Settings</h1>
                <div className={styles.controllerSearchWrap}>{searchBar}</div>
              </div>
            )}
            {sections.map((section) => (
              <Section
                key={section.id}
                section={section}
                query={query}
                hidden={found !== null && !found.has(section.id)}
              />
            ))}
          </div>
        </div>
        {controllerMode && (
          <header ref={pillBox} className={styles.pillShell} data-testid="settings-pill">
            <div className={styles.pillMeta}>
              {activeSection && <span className={styles.pillLabel}>{activeSection.name()}</span>}
              <span className={styles.pillHint}>
                {prevLabel}/{nextLabel}: Section · A: Select · B: Back
              </span>
            </div>
            <div className={styles.pillBar} data-testid="settings-pill-bar">
              <Tooltip title="Back" placement="top" disableInteractive={true}>
                <button
                  type="button"
                  className={styles.pillItem}
                  aria-label="Back"
                  onClick={close}
                  data-testid="settings-pill-back"
                >
                  <ArrowBackRoundedIcon />
                </button>
              </Tooltip>
              <span className={styles.pillDivider} />
              {gamepad.connected && <span className={styles.pillShoulder}>{prevLabel}</span>}
              <div className={styles.pillNav} role="tablist" aria-label="Settings sections">
                {sections.map((section) => {
                  const none = found !== null && !found.has(section.id);
                  const on = section.id === active && !none;
                  return (
                    <Tooltip key={section.id} title={section.name()} placement="top" disableInteractive={true}>
                      <button
                        type="button"
                        role="tab"
                        className={clsx(
                          styles.pillItem,
                          on && styles.pillItemOn,
                          none && styles.entryNone,
                          addonsGlows && section.id === SETTINGS_SECTION.addons && hintStyles.glow,
                        )}
                        aria-selected={on}
                        aria-current={on ? "true" : undefined}
                        aria-label={section.name()}
                        disabled={none}
                        onClick={() => {
                          goToSectionTop(section.id);
                        }}
                        data-testid={`settings-index-${section.id}`}
                      >
                        {section.icon}
                      </button>
                    </Tooltip>
                  );
                })}
              </div>
              {gamepad.connected && <span className={styles.pillShoulder}>{nextLabel}</span>}
            </div>
          </header>
        )}
      </div>
      {!controllerMode && (
        <Tooltip title={Messages.close()}>
          <IconButton className={styles.close} onClick={close}>
            <CloseIcon />
          </IconButton>
        </Tooltip>
      )}
      <WindowDragStrip height={30} />
    </div>
  );
});
