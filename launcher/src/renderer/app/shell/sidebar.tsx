import { DISCORD_INVITE_URL, PRODUCT_NAME } from "@common/product";
import EmojiEventsRoundedIcon from "@mui/icons-material/EmojiEventsRounded";
import GamepadOutlinedIcon from "@mui/icons-material/GamepadOutlined";
import KeyboardDoubleArrowLeftRoundedIcon from "@mui/icons-material/KeyboardDoubleArrowLeftRounded";
import KeyboardDoubleArrowRightRoundedIcon from "@mui/icons-material/KeyboardDoubleArrowRightRounded";
import LoginRoundedIcon from "@mui/icons-material/LoginRounded";
import MenuRoundedIcon from "@mui/icons-material/MenuRounded";
import NotificationsOffOutlinedIcon from "@mui/icons-material/NotificationsOffOutlined";
import NotificationsOutlinedIcon from "@mui/icons-material/NotificationsOutlined";
import SettingsOutlinedIcon from "@mui/icons-material/SettingsOutlined";
import Button from "@mui/material/Button";
import ButtonBase from "@mui/material/ButtonBase";
import IconButton from "@mui/material/IconButton";
import Popover from "@mui/material/Popover";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import log from "electron-log";
import debounce from "lodash/debounce";
import React, { useLayoutEffect, useMemo, useRef, useState } from "react";
import { Link, useLocation, useMatch, useNavigate, useResolvedPath } from "react-router-dom";

import { ActivateOnlineDialog } from "@/app/header/activate_online_dialog";
import { BugReportButton } from "@/app/header/bug_report/bug_report_button";
import { HeaderMessages } from "@/app/header/header.messages";
import { useLauncherUpdate } from "@/app/header/play_button/launcher_update";
import { LauncherUpdateButton, UpdatingButton } from "@/app/header/play_button/play_button";
import { PlayButtonMessages } from "@/app/header/play_button/play_button.messages";
import { StartGameOfflineDialog } from "@/app/header/start_game_offline_dialog";
import { UserMenu } from "@/app/header/user_menu/user_menu";
import { DiscordIcon } from "@/components/discord_icon";
import { ThemeColorButton } from "@/components/theme_color_picker/theme_color_button";
import { useDolphinActions } from "@/lib/dolphin/use_dolphin_actions";
import { DolphinStatus, useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { usePlay, usePlayDialogs } from "@/lib/dolphin/use_play";
import hintStyles from "@/lib/emissary/emissary_hint.module.css";
import { useEmissary } from "@/lib/emissary/use_emissary";
import { useEmissaryHintGlows } from "@/lib/emissary/use_emissary_hint";
import { useEmissaryUpdate } from "@/lib/emissary/use_emissary_update";
import { useGames } from "@/lib/games/use_games";
import {
  findNextInDirection,
  getActiveOverlay,
  getOpenPersistentDrawers,
  getSpatialFocusables,
  getTopFocusable,
} from "@/lib/hooks/spatial_nav";
import { useAccount } from "@/lib/hooks/use_account";
import { useAppUpdate } from "@/lib/hooks/use_app_update";
import { useControllerFocus } from "@/lib/hooks/use_controller_focus";
import type { GamepadDirection } from "@/lib/hooks/use_gamepad_nav";
import { useGamepadNav } from "@/lib/hooks/use_gamepad_nav";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useLoginModal } from "@/lib/hooks/use_login_modal";
import { useRouteMemory } from "@/lib/hooks/use_route_memory";
import { useNotificationSounds, usePlayProjectPlusWith } from "@/lib/hooks/use_settings";
import { useSettingsModal } from "@/lib/hooks/use_settings_modal";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useTournamentsUrl } from "@/lib/hooks/use_tournaments_url";
import { AddonsSettingsMessages } from "@/pages/settings/addons_settings/addons_settings.messages";
import { useSettingsControllerMode } from "@/pages/settings/use_settings_controller_mode";
import { useServices } from "@/services";

import { FriendsToolButton } from "./friends_tool_button";
import logo from "./images/logo.png";
import { QueueBox } from "./queue_box";
import { clampWidth, ResizeEdge, SIDEBAR_SIZES, SIDEBAR_WIDTH_KEY } from "./resize_edge";
import { ShellMessages as Messages } from "./shell.messages";
import styles from "./sidebar.module.css";
import { LauncherUpdateRing, SetupRing } from "./update_ring";
import { WindowDragStrip } from "./window_drag_strip";

const isMac = window.launcher.bootstrap.isMac;

/** Open, or folded to its icons; remembered on this computer. */
type SidebarChoice = "open" | "folded";
const SIDEBAR_KEY = "SIDEBAR";

/** The spacer's least height between the pages and the bottom group (sidebar.module.css .spacer). */
const SPACER_MIN = 12;
/** The folded tools as a column (6 px over five 30 px buttons) less as the menu button (6 px over one). */
const TOOLS_SAVED = 4 * 30;

export type NavItem = {
  subpath: string;
  title: () => string;
  Icon: React.ComponentType<{ className?: string }>;
  /** A count after the label (Other Games' public rooms, Spectate's live games); null hides it. */
  Badge?: React.ComponentType;
};

/**
 * The launcher's left column (docs/design/launcher-redesign.md §2), in place of Slippi's header: the product name
 * (it checks for updates, as Slippi's logo does), a set-up step or a launcher update while there is one (the old
 * Play button's states), the pages with their names, the tournaments trophy while the server names a page, the
 * player's search or match (QueueBox), the player's card (their own profile) and the tools: Settings, Theme Color,
 * Report a bug, Discord and the notification sounds.
 *
 * It folds as the players rail does, to a column as wide as the folded rail (§14): the logo (the app icon's ball; it
 * still checks for updates), a ring for a set-up step or a launcher update, the pages' icons with their names in
 * tooltips, the player's stock icon in the card's box, and the tools one under another. In a window too short for
 * that column the tools are one menu button whose popup rolls up over everything with the five in it; the bottom
 * group (the arrows, the search, the card, the tools) always shows and only the pages' icons scroll, faded where they
 * are cut off (at smaller heights a menu button opens a vertical pop-up over everything with the 5 buttons).
 */
export const Sidebar = ({ items }: { items: readonly NavItem[] }) => {
  const openLogin = useLoginModal((store) => store.openModal);
  const { open: openSettings } = useSettingsModal();
  const navigate = useNavigate();
  const location = useLocation();
  const currentUser = useAccount((store) => store.user);
  const { showError } = useToasts();
  const play = usePlay();
  const onPlay = (offlineOnly?: boolean) => void play({ offlineOnly });
  const { startGameOpen, activateOnlineOpen, setStartGameOpen, setActivateOnlineOpen } = usePlayDialogs();
  const tournamentsUrl = useTournamentsUrl();
  const [controllerMode, setControllerMode] = useSettingsControllerMode();
  const [choice, setChoice] = useLocalStorage<SidebarChoice>(SIDEBAR_KEY, "open");
  const folded = choice === "folded";
  const [storedWidth, setWidth] = useLocalStorage(SIDEBAR_WIDTH_KEY, SIDEBAR_SIZES.min);
  const width = clampWidth(storedWidth, SIDEBAR_SIZES);
  // Folded, the tools are a column: their names show beside them, not over the next one.
  const toolTip = folded ? "right" : undefined;
  const foldLabel = folded ? Messages.openSidebar() : Messages.foldSidebar();
  const fit = useFoldedFit(!controllerMode && folded);
  const { navRef, indicatorRef } = useNavIndicator(!controllerMode && folded);

  const activeIndex = useMemo(() => {
    const idx = items.findIndex((item) => location.pathname.includes(`/${item.subpath}`));
    return idx >= 0 ? idx : 0;
  }, [items, location.pathname]);
  const activeItem = items[activeIndex];

  const pendingTopFocus = React.useRef(false);

  const getPrimaryMainTarget = React.useCallback((mainEl: Element | null) => {
    if (!mainEl) {
      return null;
    }
    const queueBtn = mainEl.querySelector<HTMLElement>("[data-controller-queues] button:not(:disabled)");
    if (queueBtn && queueBtn.offsetParent !== null) {
      return queueBtn;
    }
    return getTopFocusable(mainEl);
  }, []);

  const focusTopOfMain = React.useCallback(() => {
    const mainEl = document.querySelector<HTMLElement>("main");
    if (!mainEl) {
      return;
    }
    mainEl.scrollTop = 0;
    const target = getPrimaryMainTarget(mainEl);
    if (target) {
      target.focus({ preventScroll: true });
    }
    // Re-pin the page container to the very top after focusing so L/R always starts at the top of the screen.
    mainEl.scrollTop = 0;
  }, [getPrimaryMainTarget]);

  const stepPage = React.useCallback(
    (delta: number) => {
      if (items.length === 0) {
        return;
      }
      pendingTopFocus.current = true;
      const nextIdx = (activeIndex + delta + items.length) % items.length;
      navigate(items[nextIdx].subpath);
    },
    [items, activeIndex, navigate],
  );

  const onGamepadDirection = React.useCallback(
    (dir: GamepadDirection) => {
      const el = document.activeElement instanceof HTMLElement ? document.activeElement : null;

      if (el?.hasAttribute("data-wheel-editing")) {
        el.dispatchEvent(new CustomEvent("ppo-wheel-step", { detail: dir, bubbles: false }));
        return;
      }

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
        if (el.value.length > 0 && (dir === "left" || dir === "right")) {
          const atStart = (el.selectionStart ?? 0) === 0;
          const atEnd = (el.selectionEnd ?? el.value.length) === el.value.length;
          if ((dir === "left" && !atStart) || (dir === "right" && !atEnd)) {
            return;
          }
        }
      }

      const overlay = getActiveOverlay();
      const drawers = getOpenPersistentDrawers();
      const mainEl = document.querySelector<HTMLElement>("main");
      const pillEl = document.querySelector<HTMLElement>('[data-testid="sidebar-pill"]');
      const railEl = document.querySelector<HTMLElement>(
        '[data-testid="players-rail"], [data-testid="players-rail-folded"], [data-testid="games-rail"]',
      );

      const focusTarget = (target: HTMLElement | null) => {
        if (!target) {
          return false;
        }
        target.focus({ preventScroll: true });
        target.scrollIntoView?.({ block: "nearest", behavior: "smooth" });
        return true;
      };

      // 1. Inside an open modal dialog/menu/listbox, stay trapped cleanly inside it.
      if (overlay) {
        const list = getSpatialFocusables(overlay).filter((n) => n !== overlay);
        if (!el || !overlay.contains(el) || el === overlay) {
          focusTarget(getTopFocusable(overlay) ?? list[0] ?? null);
          return;
        }
        focusTarget(findNextInDirection(el, list, dir));
        return;
      }

      // 2. If focus is lost (e.g. after switching views), jump straight to the queues (or top of <main>).
      if (!el || el === document.body) {
        focusTarget(getPrimaryMainTarget(mainEl) ?? getTopFocusable(document));
        return;
      }

      // 3. Persistent controller-mode drawers: allow smooth Left/Right movement between sidebars and center.
      const inLeftDrawer = drawers.left?.contains(el) === true;
      const inRightDrawer = drawers.right?.contains(el) === true;
      if (inLeftDrawer && drawers.left) {
        const list = getSpatialFocusables(drawers.left).filter((n) => n !== drawers.left);
        if (el === drawers.left) {
          focusTarget(getTopFocusable(drawers.left) ?? list[0] ?? null);
          return;
        }
        if (focusTarget(findNextInDirection(el, list, dir))) {
          return;
        }
        if (dir === "right" && mainEl) {
          const mainPool = railEl
            ? getSpatialFocusables(mainEl).filter((n) => !railEl.contains(n))
            : getSpatialFocusables(mainEl);
          const next = findNextInDirection(el, mainPool, "right") ?? getPrimaryMainTarget(mainEl);
          focusTarget(next);
        }
        return;
      }
      if (inRightDrawer && drawers.right) {
        const list = getSpatialFocusables(drawers.right).filter((n) => n !== drawers.right);
        if (el === drawers.right) {
          focusTarget(getTopFocusable(drawers.right) ?? list[0] ?? null);
          return;
        }
        if (focusTarget(findNextInDirection(el, list, dir))) {
          return;
        }
        if (dir === "left" && mainEl) {
          const mainPool = railEl
            ? getSpatialFocusables(mainEl).filter((n) => !railEl.contains(n))
            : getSpatialFocusables(mainEl);
          const next = findNextInDirection(el, mainPool, "left") ?? getPrimaryMainTarget(mainEl);
          focusTarget(next);
        }
        return;
      }

      // 4. Zone-aware navigation: never get trapped in right sidebars or bottom rules.
      const inRail = railEl?.contains(el) === true;
      const inMain = !inRail && mainEl?.contains(el) === true;
      const inPill = pillEl?.contains(el) === true;

      if (inRail && railEl && mainEl) {
        if (dir === "left") {
          const nextInMain =
            findNextInDirection(
              el,
              getSpatialFocusables(mainEl).filter((n) => !railEl.contains(n)),
              "left",
            ) ?? getPrimaryMainTarget(mainEl);
          if (focusTarget(nextInMain)) {
            return;
          }
        }
        const nextInRail = findNextInDirection(el, getSpatialFocusables(railEl), dir);
        if (focusTarget(nextInRail)) {
          return;
        }
        if (dir === "down" && pillEl) {
          const activeLink = pillEl.querySelector<HTMLElement>(`[aria-current="page"]`);
          if (focusTarget(activeLink ?? getTopFocusable(pillEl))) {
            return;
          }
        }
        return;
      }

      if (inMain && mainEl) {
        // From the top of the Replays tab (search/filter row, or header when logged out), Down snaps straight to the
        // first replay set's expand/collapse arrow on the right.
        if (
          dir === "down" &&
          (el.closest("[data-replays-filters]") ||
            (el.closest("[data-replays-head]") && !mainEl.querySelector("[data-replays-filters]")))
        ) {
          const firstArrow = getSpatialFocusables(mainEl).find((n) => n.hasAttribute("data-nav-default"));
          if (firstArrow && focusTarget(firstArrow)) {
            return;
          }
        }

        // From the bottom rooms/rules toolbar, pressing Up jumps cleanly straight back to the Play queues.
        if (dir === "up" && el.closest("[data-controller-rooms-bar]")) {
          const queueTarget = getPrimaryMainTarget(mainEl);
          if (queueTarget && queueTarget !== el && focusTarget(queueTarget)) {
            return;
          }
        }

        const mainPool = railEl
          ? getSpatialFocusables(mainEl).filter((n) => !railEl.contains(n))
          : getSpatialFocusables(mainEl);
        const nextInMain = findNextInDirection(el, mainPool, dir);
        if (focusTarget(nextInMain)) {
          return;
        }
        if (dir === "down" && pillEl) {
          const activeLink = pillEl.querySelector<HTMLElement>(`[aria-current="page"]`);
          if (focusTarget(activeLink ?? findNextInDirection(el, getSpatialFocusables(pillEl), dir))) {
            return;
          }
        }
        if (dir === "right" && railEl && !controllerMode) {
          if (focusTarget(findNextInDirection(el, getSpatialFocusables(railEl), dir))) {
            return;
          }
        }
        if (dir === "left" && drawers.left) {
          const leftPool = getSpatialFocusables(drawers.left).filter((n) => n !== drawers.left);
          focusTarget(findNextInDirection(el, leftPool, "left") ?? getTopFocusable(drawers.left));
          return;
        }
        if (dir === "right" && drawers.right) {
          const rightPool = getSpatialFocusables(drawers.right).filter((n) => n !== drawers.right);
          const firstPlayer = drawers.right.querySelector<HTMLElement>(
            '[data-testid^="friend-online-"], [data-testid^="friend-incoming-"], [data-testid="online-players"] [role="button"]',
          );
          focusTarget(findNextInDirection(el, rightPool, "right") ?? firstPlayer ?? getTopFocusable(drawers.right));
        }
        return;
      }

      if (inPill && pillEl) {
        if (dir === "left" || dir === "right") {
          const barEl = pillEl.querySelector<HTMLElement>('[data-testid="sidebar-pill-bar"]') ?? pillEl;
          const row = getSpatialFocusables(barEl).sort(
            (a, b) => a.getBoundingClientRect().left - b.getBoundingClientRect().left,
          );
          const idx = row.indexOf(el);
          if (idx >= 0) {
            const next = row[idx + (dir === "right" ? 1 : -1)] ?? null;
            if (next) {
              next.focus({ preventScroll: true });
              next.scrollIntoView?.({ block: "nearest", inline: "nearest", behavior: "auto" });
              return;
            }
            if (dir === "left" && drawers.left) {
              focusTarget(getTopFocusable(drawers.left));
              return;
            }
            if (dir === "right" && drawers.right) {
              const firstPlayer = drawers.right.querySelector<HTMLElement>(
                '[data-testid^="friend-online-"], [data-testid^="friend-incoming-"], [data-testid="online-players"] [role="button"]',
              );
              focusTarget(firstPlayer ?? getTopFocusable(drawers.right));
              return;
            }
            return;
          }
          focusTarget(findNextInDirection(el, row, dir));
          return;
        }
        if (dir === "up" && mainEl) {
          const target = getPrimaryMainTarget(mainEl);
          if (focusTarget(target)) {
            return;
          }
        }
        return;
      }

      // Fallback across the full document for standard sidebar / chat bar.
      focusTarget(findNextInDirection(el, getSpatialFocusables(document), dir));
    },
    [controllerMode, getPrimaryMainTarget],
  );

  const onGamepadConfirm = React.useCallback(() => {
    const el = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (el?.hasAttribute("data-color-wheel")) {
      el.dispatchEvent(new Event("ppo-wheel-toggle"));
      return;
    }
    if (el && el !== document.body) {
      el.click();
      return;
    }
    const overlay = getActiveOverlay();
    if (overlay) {
      getSpatialFocusables(overlay)[0]?.focus();
      return;
    }
    const mainEl = document.querySelector<HTMLElement>("main");
    (getPrimaryMainTarget(mainEl) ?? navRef.current?.querySelector<HTMLElement>(`[aria-current="page"]`))?.focus();
  }, [getPrimaryMainTarget, navRef]);

  const onGamepadBack = React.useCallback(() => {
    const el = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (el?.hasAttribute("data-wheel-editing")) {
      el.dispatchEvent(new Event("ppo-wheel-toggle"));
      return;
    }
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
      el.blur();
      return;
    }
    const overlay = getActiveOverlay();
    if (overlay) {
      overlay.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      return;
    }
    const mainEl = document.querySelector<HTMLElement>("main");
    const railEl = document.querySelector<HTMLElement>(
      '[data-testid="players-rail"], [data-testid="players-rail-folded"], [data-testid="games-rail"]',
    );
    if (el && railEl?.contains(el)) {
      getPrimaryMainTarget(mainEl)?.focus();
      return;
    }
    const queueBtn = mainEl?.querySelector<HTMLElement>("[data-controller-queues] button:not(:disabled)");
    if (el && mainEl?.contains(el) && queueBtn && !el.closest("[data-controller-queues]")) {
      queueBtn.focus();
      return;
    }
    const activeLink = navRef.current?.querySelector<HTMLElement>(`[aria-current="page"]`);
    activeLink?.focus();
  }, [getPrimaryMainTarget, navRef]);

  const gamepad = useGamepadNav({
    onDirection: onGamepadDirection,
    onConfirm: onGamepadConfirm,
    onBack: onGamepadBack,
    onPrevTab: () => stepPage(-1),
    onNextTab: () => stepPage(1),
  });

  React.useEffect(() => {
    document.documentElement.toggleAttribute("data-gamepad-active", gamepad.connected);
    return () => {
      document.documentElement.removeAttribute("data-gamepad-active");
    };
  }, [gamepad.connected]);

  // Switching tabs/pages with a controller jumps scroll and focus straight to the top control of the new page.
  React.useEffect(() => {
    if (!gamepad.connected && !pendingTopFocus.current) {
      return;
    }
    pendingTopFocus.current = false;
    useControllerFocus.getState().show();
    const raf = requestAnimationFrame(() => {
      window.setTimeout(focusTopOfMain, 40);
    });
    return () => cancelAnimationFrame(raf);
  }, [location.pathname, gamepad.connected, focusTopOfMain]);

  const prevLabel = gamepad.kind === "standard" ? "LB" : "L";
  const nextLabel = gamepad.kind === "standard" ? "RB" : "R";
  const friendsShortcut = !gamepad.connected
    ? "Y/-"
    : gamepad.kind === "switch"
    ? "Y/-"
    : gamepad.kind === "standard"
    ? "Y/View"
    : "Y";
  const settingsShortcut = !gamepad.connected ? "Start/+" : gamepad.kind === "switch" ? "+" : "Start";

  if (controllerMode) {
    return (
      <>
        <header className={styles.pillShell} data-testid="sidebar-pill">
          <div className={styles.pillMeta}>
            {activeItem && <span className={styles.pillLabel}>{activeItem.title()}</span>}
            <div className={styles.pillQueue}>
              <QueueBox folded={true} />
            </div>
            <span className={styles.pillHint}>
              {prevLabel}/{nextLabel}: Tab · {friendsShortcut}: Friends & Chat · {settingsShortcut}: Settings · A:
              Select · B: Back
            </span>
          </div>
          <div className={styles.pillBar} data-testid="sidebar-pill-bar">
            <div className={styles.pillLogo}>
              <LogoButton folded={true} />
              <SetupStatus onClick={() => onPlay()} folded={true} />
            </div>
            <span className={styles.pillDivider} />
            {gamepad.connected && <span className={styles.pillShoulder}>{prevLabel}</span>}
            <nav ref={navRef} className={styles.pillNav} aria-label="Main navigation">
              {items.map((item) => (
                <NavLink key={item.subpath} item={item} folded={true} pill={true} />
              ))}
              {tournamentsUrl && (
                <Tooltip title={HeaderMessages.tournaments()} placement="top" disableInteractive={true}>
                  <a
                    className={styles.pillItem}
                    href={tournamentsUrl}
                    target="_blank"
                    rel="noopener noreferrer"
                    aria-label={HeaderMessages.tournaments()}
                  >
                    <EmojiEventsRoundedIcon className={styles.navIcon} />
                  </a>
                </Tooltip>
              )}
            </nav>
            {gamepad.connected && <span className={styles.pillShoulder}>{nextLabel}</span>}
            <span className={styles.pillDivider} />
            <div className={styles.pillTools}>
              <Tooltip title="Controller Mode" placement="top" disableInteractive={true}>
                <IconButton
                  aria-label="Toggle Controller Mode"
                  aria-pressed={controllerMode}
                  onClick={() => setControllerMode(!controllerMode)}
                  data-testid="sidebar-pill-controller-mode"
                >
                  <GamepadOutlinedIcon />
                </IconButton>
              </Tooltip>
              <Tooltip title={HeaderMessages.settings()} placement="top" disableInteractive={true}>
                <IconButton
                  aria-label={HeaderMessages.settings()}
                  onClick={() => openSettings()}
                  data-testid="sidebar-pill-settings"
                >
                  <SettingsOutlinedIcon />
                </IconButton>
              </Tooltip>
              <ThemeColorButton placement="top" />
              <BugReportButton placement="top" />
              <Tooltip title={HeaderMessages.discord()} placement="top" disableInteractive={true}>
                <IconButton
                  component="a"
                  href={DISCORD_INVITE_URL}
                  target="_blank"
                  rel="noopener noreferrer"
                  aria-label={HeaderMessages.discord()}
                >
                  <DiscordIcon />
                </IconButton>
              </Tooltip>
              <SoundsToggle placement="top" />
            </div>
            <div className={styles.pillUser}>
              {currentUser ? (
                <UserMenu user={currentUser} handleError={showError} variant="folded" />
              ) : (
                <Tooltip title={HeaderMessages.logIn()} placement="top" disableInteractive={true}>
                  <IconButton
                    size="small"
                    className={styles.logInIcon}
                    aria-label={HeaderMessages.logIn()}
                    onClick={openLogin}
                  >
                    <LoginRoundedIcon />
                  </IconButton>
                </Tooltip>
              )}
            </div>
          </div>
        </header>
        <StartGameOfflineDialog
          open={startGameOpen}
          onCancel={() => setStartGameOpen(false)}
          onPlayOffline={() => onPlay(true)}
        />
        <ActivateOnlineDialog
          open={activateOnlineOpen}
          onClose={() => setActivateOnlineOpen(false)}
          onSubmit={() => onPlay()}
        />
      </>
    );
  }

  return (
    <>
      <aside
        ref={fit.asideRef}
        className={clsx(styles.side, folded && styles.folded, isMac && styles.mac)}
        style={folded ? undefined : { width }}
        data-testid="sidebar"
        data-folded={folded ? "" : undefined}
      >
        <div ref={fit.topRef} className={styles.top} data-cut={fit.cut ? "" : undefined}>
          <div ref={fit.innerRef} className={styles.group}>
            <div className={styles.logoRow} data-window-drag={isMac ? "" : undefined}>
              {/* The launcher's version under the logo, at its right (the window's corner holds the chat). */}
              <div className={styles.logoStack}>
                <LogoButton folded={folded} />
                <span className={styles.version} data-testid="sidebar-version">
                  v{__VERSION__}
                </span>
              </div>
            </div>
            <SetupStatus onClick={() => onPlay()} folded={folded} />
            <nav ref={navRef} className={styles.nav} data-indicator="">
              <span ref={indicatorRef} className={styles.indicator} aria-hidden="true" />
              {items
                .filter((item) => item.subpath !== "chat")
                .map((item) => (
                  <NavLink key={item.subpath} item={item} folded={folded} />
                ))}
              {tournamentsUrl && (
                <Tooltip title={folded ? HeaderMessages.tournaments() : ""} placement="right" disableInteractive={true}>
                  <a
                    className={clsx(styles.navItem, styles.trophy)}
                    href={tournamentsUrl}
                    target="_blank"
                    rel="noopener noreferrer"
                    aria-label={folded ? HeaderMessages.tournaments() : undefined}
                  >
                    <EmojiEventsRoundedIcon className={styles.navIcon} />
                    {!folded && <span className={styles.navLabel}>{HeaderMessages.tournaments()}</span>}
                  </a>
                </Tooltip>
              )}
            </nav>
          </div>
        </div>
        <div className={styles.spacer} data-window-drag={isMac ? "" : undefined} />
        <div ref={fit.bottomRef} className={styles.group}>
          {/* The controller mode toggle and fold arrows: at the bottom, over the search and the player's card. */}
          <div className={styles.foldRow}>
            <Tooltip title="Controller Mode" placement={folded ? "right" : "top"} disableInteractive={true}>
              <IconButton
                size="small"
                className={styles.controllerToggle}
                aria-label="Toggle Controller Mode"
                aria-pressed={controllerMode}
                data-testid="sidebar-controller-mode-toggle"
                onClick={() => setControllerMode(!controllerMode)}
              >
                <GamepadOutlinedIcon fontSize="small" />
              </IconButton>
            </Tooltip>
            {/* A new tooltip on each fold: the button moves out from under the cursor, so the old one never heard the
              mouse leave and stayed on the screen with the new label (Sarah's board). */}
            <Tooltip
              key={folded ? "folded" : "open"}
              title={foldLabel}
              placement={folded ? "right" : "top"}
              disableInteractive={true}
            >
              <IconButton
                size="small"
                className={styles.foldButton}
                aria-label={foldLabel}
                aria-expanded={!folded}
                data-testid={folded ? "sidebar-open" : "sidebar-fold"}
                onClick={() => setChoice(folded ? "open" : "folded")}
              >
                {folded ? (
                  <KeyboardDoubleArrowRightRoundedIcon fontSize="small" />
                ) : (
                  <KeyboardDoubleArrowLeftRoundedIcon fontSize="small" />
                )}
              </IconButton>
            </Tooltip>
          </div>
          <QueueBox folded={folded} />
          {currentUser ? (
            <UserMenu user={currentUser} handleError={showError} variant={folded ? "folded" : "sidebar"} />
          ) : folded ? (
            <Tooltip title={HeaderMessages.logIn()} placement="right" disableInteractive={true}>
              <IconButton className={styles.logInIcon} aria-label={HeaderMessages.logIn()} onClick={openLogin}>
                <LoginRoundedIcon />
              </IconButton>
            </Tooltip>
          ) : (
            <Button className={styles.logIn} variant="contained" onClick={openLogin}>
              {HeaderMessages.logIn()}
            </Button>
          )}
          {fit.menu ? (
            <ToolsMenu openSettings={() => openSettings()} />
          ) : (
            <div className={styles.tools}>
              <Tools placement={toolTip} openSettings={() => openSettings()} />
            </div>
          )}
        </div>
        <StartGameOfflineDialog
          open={startGameOpen}
          onCancel={() => setStartGameOpen(false)}
          onPlayOffline={() => onPlay(true)}
        />
        <ActivateOnlineDialog
          open={activateOnlineOpen}
          onClose={() => setActivateOnlineOpen(false)}
          onSubmit={() => onPlay()}
        />
        {/* The strip by the window buttons (sidebar.module.css .mac). */}
        <WindowDragStrip height={34} />
      </aside>
      <ResizeEdge
        side="left"
        width={width}
        folded={folded}
        sizes={SIDEBAR_SIZES}
        testId="sidebar-edge"
        onChange={(next) => {
          if (next === null) {
            setChoice("folded");
          } else {
            setChoice("open");
            setWidth(next);
          }
        }}
      />
    </>
  );
};

/**
 * Folded: whether the tools must be a menu (the page icons, the bottom group with the tools' column and the spacer
 * don't fit the sidebar's height) and whether the page icons are cut off at the bottom. The column comes back once
 * there is room for it again, so a window at the edge doesn't flip between the two.
 */
const useFoldedFit = (folded: boolean) => {
  const asideRef = useRef<HTMLElement>(null);
  const topRef = useRef<HTMLDivElement>(null);
  const innerRef = useRef<HTMLDivElement>(null);
  const bottomRef = useRef<HTMLDivElement>(null);
  const [menu, setMenu] = useState(false);
  const [cut, setCut] = useState(false);
  const menuNow = useRef(menu);
  menuNow.current = menu;

  useLayoutEffect(() => {
    const aside = asideRef.current;
    const top = topRef.current;
    const inner = innerRef.current;
    const bottom = bottomRef.current;
    if (!folded || !aside || !top || !inner || !bottom || typeof ResizeObserver === "undefined") {
      setMenu(false);
      setCut(false);
      return;
    }
    const check = () => {
      const style = getComputedStyle(aside);
      const room = aside.clientHeight - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom) - SPACER_MIN;
      const withColumn = inner.offsetHeight + bottom.offsetHeight + (menuNow.current ? TOOLS_SAVED : 0);
      setMenu(withColumn > room + 0.5);
      setCut(top.scrollTop + top.clientHeight < top.scrollHeight - 1);
    };
    check();
    const observer = new ResizeObserver(check);
    for (const el of [aside, top, inner, bottom]) {
      observer.observe(el);
    }
    top.addEventListener("scroll", check, { passive: true });
    return () => {
      observer.disconnect();
      top.removeEventListener("scroll", check);
    };
  }, [folded]);

  return { asideRef, topRef, innerRef, bottomRef, menu, cut };
};

/**
 * Settings, Theme Color, Report a bug, Discord and the bell; in a column (folded, or the folded menu's popup) the other
 * way up, the bell on top and Settings at the bottom.
 */
const Tools = ({
  placement,
  compact = false,
  openSettings,
  friendsShortcut = "Y",
  settingsShortcut = "Start/+",
}: {
  placement?: "right" | "top";
  compact?: boolean;
  openSettings: () => void;
  friendsShortcut?: string;
  settingsShortcut?: string;
}) => {
  // Settings glows until Add-ons has been seen, the first step of EmissaryRecomp's hint (use_emissary_hint.ts).
  const settingsGlows = useEmissaryHintGlows();
  const tools = [
    ...(compact ? [<FriendsToolButton key="friends" placement={placement} shortcutLabel={friendsShortcut} />] : []),
    <Tooltip
      key="settings"
      title={compact ? `${HeaderMessages.settings()} (${settingsShortcut})` : HeaderMessages.settings()}
      placement={placement}
    >
      <IconButton
        aria-label={HeaderMessages.settings()}
        onClick={openSettings}
        className={settingsGlows ? hintStyles.glow : undefined}
        data-testid={compact ? "pill-settings-button" : undefined}
      >
        <SettingsOutlinedIcon />
      </IconButton>
    </Tooltip>,
    <ThemeColorButton key="theme" placement={placement} />,
    <BugReportButton key="bug" placement={placement} />,
    ...(!compact
      ? [
          <Tooltip key="discord" title={HeaderMessages.discord()} placement={placement}>
            <IconButton
              component="a"
              href={DISCORD_INVITE_URL}
              target="_blank"
              rel="noopener noreferrer"
              aria-label={HeaderMessages.discord()}
            >
              <DiscordIcon />
            </IconButton>
          </Tooltip>,
        ]
      : []),
    <SoundsToggle key="sounds" placement={placement} />,
  ];
  // Beside the column (tooltips at the right) = a column.
  return <>{placement === "right" ? tools.reverse() : tools}</>;
};

/**
 * The folded tools in a short window: a menu button whose popup rolls up over everything with the five in a column.
 * A pick closes it; the popup stays mounted so Report a bug's dialog (inside its button) stays open.
 */
const ToolsMenu = ({ openSettings }: { openSettings: () => void }) => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const close = () => setAnchor(null);
  // Settings is inside: the menu button carries its glow (Tools).
  const settingsGlows = useEmissaryHintGlows();
  return (
    <div className={styles.tools}>
      <Tooltip title={anchor ? "" : Messages.toolsMenu()} placement="right" disableInteractive={true}>
        <IconButton
          aria-label={Messages.toolsMenu()}
          aria-haspopup="true"
          aria-expanded={anchor != null}
          data-testid="sidebar-tools-menu"
          className={settingsGlows && anchor == null ? hintStyles.glow : undefined}
          onClick={(event) => setAnchor(event.currentTarget)}
        >
          <MenuRoundedIcon />
        </IconButton>
      </Tooltip>
      <Popover
        open={anchor != null}
        anchorEl={anchor}
        onClose={close}
        keepMounted={true}
        // Centred on the button: MUI's default 16 px from the window's edge pushed it 6 px right of the column.
        marginThreshold={4}
        anchorOrigin={{ vertical: "top", horizontal: "center" }}
        transformOrigin={{ vertical: "bottom", horizontal: "center" }}
        slotProps={{ paper: { className: styles.toolsPopup } }}
      >
        <div className={styles.toolsColumn} onClick={close} data-testid="sidebar-tools-popup">
          <Tools placement="right" openSettings={openSettings} />
        </div>
      </Popover>
    </div>
  );
};

const NavLink = ({ item, folded, pill = false }: { item: NavItem; folded: boolean; pill?: boolean }) => {
  const resolved = useResolvedPath(item.subpath);
  const match = useMatch({ path: resolved.pathname, end: false });
  const clearLastRoute = useRouteMemory((s) => s.clearLastRoute);
  const { Icon, Badge } = item;
  // Clicking the page you're on opens its first tab (Replays > Highlights -> Replays); coming back from another page
  // still opens the tab you left it on.
  const onClick = () => {
    if (match != null) {
      clearLastRoute(item.subpath);
    }
  };
  // Folded: the icon alone with its name in a tooltip (as the folded rail's friends), the count on its corner.
  return (
    <Tooltip title={folded ? item.title() : ""} placement={pill ? "top" : "right"} disableInteractive={true}>
      <Link
        to={item.subpath}
        onClick={onClick}
        className={
          pill
            ? clsx(styles.pillItem, match != null && styles.pillItemOn)
            : clsx(styles.navItem, match != null && styles.on)
        }
        aria-current={match != null ? "page" : undefined}
        aria-label={folded ? item.title() : undefined}
        data-testid={`nav-${item.subpath}`}
      >
        <Icon className={styles.navIcon} />
        {!folded && <span className={styles.navLabel}>{item.title()}</span>}
        {Badge && <Badge />}
      </Link>
    </Tooltip>
  );
};

/** A count after a page's name. */
export const NavBadge = ({ children, live = false }: { children: React.ReactNode; live?: boolean }) => (
  <span className={styles.badge}>
    {live && <span className={styles.liveDot} />}
    {children}
  </span>
);

/**
 * The old Play button while it had something to say: a set-up step's progress, or a launcher or EmissaryRecomp update
 * to install. Folded, a ring that fills as the button does (update_ring.tsx).
 */
const SetupStatus = ({ onClick, folded }: { onClick: () => void; folded: boolean }) => {
  const installStatus = useDolphinStore((store) => store.netplayStatus);
  const installProgress = useDolphinStore((store) => store.netplayDownloadProgress);
  const launcherUpdate = useLauncherUpdate();
  const emissaryUpdate = useEmissaryUpdate();
  const fillPercent = useMemo(() => {
    if (installProgress && installProgress.total > 0) {
      return installProgress.current / installProgress.total;
    }
    return 0;
  }, [installProgress]);
  const settingUp = installStatus === DolphinStatus.DOWNLOADING && installProgress?.phase !== undefined;
  const gameJob = useSwitchedGameDownload();
  if (launcherUpdate && !settingUp) {
    return (
      <div className={styles.status}>
        {folded ? <LauncherUpdateRing update={launcherUpdate} /> : <LauncherUpdateButton {...launcherUpdate} />}
      </div>
    );
  }
  // Play's own update of it before the game starts is this button too, while it downloads.
  if (emissaryUpdate && (!settingUp || installProgress?.phase === "updateEmissary")) {
    return (
      <div className={styles.status} data-testid="emissary-update-status">
        {folded ? <LauncherUpdateRing update={emissaryUpdate} /> : <LauncherUpdateButton {...emissaryUpdate} />}
      </div>
    );
  }
  if (gameJob && !settingUp) {
    return (
      <div className={styles.status} data-testid="game-download-status">
        {folded ? (
          <SetupRing phase={undefined} fillPercent={gameJob.fill} name={gameJob.label} />
        ) : (
          <UpdatingButton onClick={onClick} fillPercent={gameJob.fill} label={gameJob.label} />
        )}
      </div>
    );
  }
  if (installStatus === DolphinStatus.READY) {
    return <EmissarySetupStatus folded={folded} />;
  }
  return (
    <div className={styles.status}>
      {folded ? (
        <SetupRing phase={installProgress?.phase} fillPercent={fillPercent} />
      ) : (
        <UpdatingButton onClick={onClick} fillPercent={fillPercent} phase={installProgress?.phase} />
      )}
    </div>
  );
};

/**
 * The download of a catalog game running (online_game_sync.tsx's of the switched-to mod, a chip's, the Games page's):
 * its label by the catalog's short name ("Downloading Cobalt X") and how full; null while none runs. Any game's, not
 * only the switched-to one's: main runs one download at a time, and the switched game's waiting behind another
 * showed nothing at all.
 */
function useSwitchedGameDownload(): { label: string; fill: number } | null {
  const job = useGames((s) => s.state?.job ?? null);
  const name = useGames((s) => s.state?.games.find((e) => e.game.id === job?.id)?.game.name);
  if (!job) {
    return null;
  }
  const shown = name ?? job.id;
  const label =
    job.phase === "check"
      ? PlayButtonMessages.checkingGame(shown)
      : job.phase === "unpack"
      ? PlayButtonMessages.unpackingGame(shown)
      : PlayButtonMessages.downloadingGame(shown);
  return { label, fill: job.total > 0 ? Math.min(1, job.done / job.total) : 0 };
}

/**
 * EmissaryRecomp's download or its game files' extraction while Play plays with it (Settings > Game), as P+'s first
 * set-up shows (Sarah's board, 2026-11-24): the download by what comes over the network, not what it takes on disk.
 */
const EmissarySetupStatus = ({ folded }: { folded: boolean }) => {
  const [playWith] = usePlayProjectPlusWith();
  const job = useEmissary((s) => s.state?.job ?? null);
  if (playWith !== "emissary" || !job) {
    return null;
  }
  const name =
    job.phase === "gameFiles"
      ? AddonsSettingsMessages.extractingGameFiles()
      : AddonsSettingsMessages.downloadingEmissary();
  // Unpacking comes after the whole download: it stays full.
  const fill = job.phase === "unpack" ? 1 : job.total > 0 ? job.current / job.total : 0;
  return (
    <div className={styles.status} data-testid="emissary-setup-status">
      {folded ? (
        <SetupRing phase={undefined} fillPercent={fill} name={name} />
      ) : (
        <UpdatingButton fillPercent={fill} label={name} />
      )}
    </div>
  );
};

/** The product name (folded: the app icon's ball): it checks for launcher and Dolphin updates, as Slippi's logo does. */
const LogoButton = ({ folded }: { folded: boolean }) => {
  const { dolphinService } = useServices();
  const { updateDolphin } = useDolphinActions(dolphinService);
  const { checkForAppUpdates } = useAppUpdate();
  const { showInfo, showError } = useToasts();
  const [checking, setChecking] = React.useState(false);

  const check = useMemo(() => {
    const run = async () => {
      setChecking(true);
      try {
        const updateResult = await checkForAppUpdates();
        if (updateResult && !updateResult.updateAvailable) {
          showInfo(HeaderMessages.noUpdateAvailable());
        }
        await updateDolphin();
      } catch (err) {
        log.error(err);
        showError(HeaderMessages.failedToGetUpdates());
      } finally {
        setChecking(false);
      }
    };
    return debounce(run, 500);
  }, [checkForAppUpdates, updateDolphin, showInfo, showError]);

  return (
    <Tooltip
      title={checking ? HeaderMessages.checkingForUpdates() : HeaderMessages.checkForUpdates()}
      placement={folded ? "right" : "bottom"}
    >
      <ButtonBase
        className={clsx(styles.logo, folded && styles.logoIcon)}
        onClick={check}
        disabled={checking}
        aria-label={PRODUCT_NAME}
        data-testid="sidebar-logo"
      >
        {folded ? <img src={logo} alt="" width={32} height={32} draggable={false} /> : <Wordmark />}
      </ButtonBase>
    </Tooltip>
  );
};

/** The bell: chat message and invite sounds on or off. */
const SoundsToggle = ({ placement }: { placement?: "right" | "top" }) => {
  const [on, setOn] = useNotificationSounds();
  return (
    <Tooltip title={HeaderMessages.toggleNotificationSounds()} placement={placement}>
      <IconButton
        onClick={() => void setOn(!on)}
        aria-pressed={on}
        aria-label={HeaderMessages.toggleNotificationSounds()}
      >
        {on ? <NotificationsOutlinedIcon /> : <NotificationsOffOutlinedIcon />}
      </IconButton>
    </Tooltip>
  );
};

/** The product name as the logo: Brawl's title letters on a slanted box in the theme's colour (sidebar.module.css). */
const Wordmark = () => (
  <span className={styles.wordmark} aria-hidden="true">
    {PRODUCT_NAME}
  </span>
);

/**
 * The current page's highlight is one plate that slides to the page you open (and follows the sidebar folding),
 * instead of jumping from one row to the next.
 */
function useNavIndicator(folded: boolean) {
  const navRef = useRef<HTMLElement>(null);
  const indicatorRef = useRef<HTMLSpanElement>(null);
  const { pathname } = useLocation();
  const placed = useRef(false);
  useLayoutEffect(() => {
    const nav = navRef.current;
    const plate = indicatorRef.current;
    if (!nav || !plate) {
      return;
    }
    const place = (animate: boolean) => {
      const on = nav.querySelector<HTMLElement>("[aria-current=page]");
      if (!on) {
        plate.style.opacity = "0";
        placed.current = false;
        return;
      }
      plate.style.transition = animate && placed.current ? "" : "none";
      plate.style.opacity = "1";
      plate.style.transform = `translate(${on.offsetLeft}px, ${on.offsetTop}px)`;
      plate.style.width = `${on.offsetWidth}px`;
      plate.style.height = `${on.offsetHeight}px`;
      placed.current = true;
    };
    place(true);
    const resize = typeof ResizeObserver === "function" ? new ResizeObserver(() => place(false)) : null;
    resize?.observe(nav);
    return () => resize?.disconnect();
  }, [pathname, folded]);
  return { navRef, indicatorRef };
}
