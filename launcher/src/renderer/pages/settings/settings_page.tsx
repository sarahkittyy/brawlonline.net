// The Settings window: every setting on one scrolling page, in two columns of groups (one where the window is narrow),
// and at the left the index of its sections, which follows the scroll and scrolls to a section when clicked. The box
// over the index searches: only the rows with its words stay, and the sections without any go grey in the index.
// "/settings/<path>" opens it scrolled to that path's part (paths.ts); with no path it opens where it was left.
import ClearRoundedIcon from "@mui/icons-material/ClearRounded";
import CloseIcon from "@mui/icons-material/Close";
import SearchRoundedIcon from "@mui/icons-material/SearchRounded";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React from "react";
import { useLocation } from "react-router-dom";

import { WindowDragStrip } from "@/app/shell/window_drag_strip";
import { BuildInfo } from "@/components/build_info/build_info";
import hintStyles from "@/lib/emissary/emissary_hint.module.css";
import { useEmissaryHintGlows } from "@/lib/emissary/use_emissary_hint";
import type { GamepadDirection } from "@/lib/hooks/use_gamepad_nav";
import { useGamepadNav } from "@/lib/hooks/use_gamepad_nav";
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

  const navBox = React.useRef<HTMLElement>(null);
  const scrollBox = React.useRef<HTMLDivElement>(null);
  const searchInput = React.useRef<HTMLInputElement>(null);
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

  const focusSectionFirst = React.useCallback((sectionId: string) => {
    const sectionEl = document.getElementById(settingsSectionId(sectionId));
    const target = getFocusables(sectionEl)[0] ?? getFocusables(scrollBox.current)[0];
    if (target) {
      target.focus({ preventScroll: true });
      target.scrollIntoView?.({ behavior: animationsOff() ? "auto" : "smooth", block: "nearest" });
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
      goTo(settingsSectionId(nextId), "smooth");
      window.setTimeout(() => {
        focusSectionFirst(nextId);
      }, 60);
    },
    [visibleSections, active, goTo, focusSectionFirst],
  );

  const onGamepadDirection = React.useCallback(
    (dir: GamepadDirection) => {
      const el = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      const inNav = el !== null && navBox.current?.contains(el) === true;
      const inMain = el !== null && scrollBox.current?.contains(el) === true;

      if ((dir === "left" || dir === "right") && el instanceof HTMLInputElement && el.type === "range") {
        const step = Number(el.step) || 1;
        const nextVal = dir === "right" ? Number(el.value) + step : Number(el.value) - step;
        const clamped = Math.min(Number(el.max || nextVal), Math.max(Number(el.min || nextVal), nextVal));
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
        setter?.call(el, String(clamped));
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
        return;
      }

      if (el instanceof HTMLInputElement && (el.type === "text" || el.type === "search" || el.type === "")) {
        if (dir === "left" || dir === "right") {
          return;
        }
      }

      if (dir === "left" && inMain) {
        const activeBtn = navBox.current?.querySelector<HTMLElement>(`[data-testid="settings-index-${active}"]`);
        (activeBtn ?? getFocusables(navBox.current)[0])?.focus();
        return;
      }

      if (dir === "right" && inNav) {
        focusSectionFirst(active);
        return;
      }

      if (dir === "down" || dir === "up") {
        const step = dir === "down" ? 1 : -1;
        const container = inNav ? navBox.current : scrollBox.current;
        const list = getFocusables(container);
        if (list.length === 0) {
          return;
        }
        const currentIdx = el ? list.indexOf(el) : -1;
        const nextIdx =
          currentIdx < 0 ? (step > 0 ? 0 : list.length - 1) : Math.max(0, Math.min(list.length - 1, currentIdx + step));
        const target = list[nextIdx];
        target.focus({ preventScroll: true });
        target.scrollIntoView?.({ behavior: animationsOff() ? "auto" : "smooth", block: "nearest" });
      }
    },
    [active, focusSectionFirst],
  );

  const onGamepadConfirm = React.useCallback(() => {
    const el = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (el && (navBox.current?.contains(el) || scrollBox.current?.contains(el))) {
      el.click();
      return;
    }
    focusSectionFirst(active);
  }, [active, focusSectionFirst]);

  const onGamepadBack = React.useCallback(() => {
    const el = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
      el.blur();
      return;
    }
    close();
  }, [close]);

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

  return (
    <div className={clsx(styles.window, isMac && styles.mac, "ppoPageEnter")}>
      <button type="button" tabIndex={-1} aria-label={Messages.close()} className={styles.backdrop} onClick={close} />
      <div className={styles.frame}>
        <nav ref={navBox} className={styles.side} id="settings-view">
          <label className={styles.search}>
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
            <div className={styles.controllerHint}>{Messages.controllerHint(gamepad.kind === "gamecube")}</div>
          )}
        </nav>
        <div
          ref={scrollBox}
          className={styles.main}
          onWheel={touch}
          onPointerDown={touch}
          onKeyDown={touch}
          data-testid="settings-page"
        >
          <div className={styles.page}>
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
        <Tooltip title={Messages.close()}>
          <IconButton className={styles.close} onClick={close}>
            <CloseIcon />
          </IconButton>
        </Tooltip>
      </div>
      <WindowDragStrip height={24} />
    </div>
  );
});
