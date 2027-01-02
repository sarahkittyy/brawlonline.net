import { DISCORD_INVITE_URL, PRODUCT_NAME } from "@common/product";
import AdminPanelSettingsRoundedIcon from "@mui/icons-material/AdminPanelSettingsRounded";
import EmojiEventsRoundedIcon from "@mui/icons-material/EmojiEventsRounded";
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
import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Link, useLocation, useMatch, useResolvedPath } from "react-router-dom";

import { ControllerToggle } from "@/app/controller/controller_toggle";
import { ActivateOnlineDialog } from "@/app/header/activate_online_dialog";
import { BugReportButton } from "@/app/header/bug_report/bug_report_button";
import { HeaderMessages } from "@/app/header/header.messages";
import { useLauncherUpdate } from "@/app/header/play_button/launcher_update";
import { LauncherUpdateButton, UpdatingButton } from "@/app/header/play_button/play_button";
import { PlayButtonMessages } from "@/app/header/play_button/play_button.messages";
import { StartGameOfflineDialog } from "@/app/header/start_game_offline_dialog";
import { UserMenu } from "@/app/header/user_menu/user_menu";
import { DiscordIcon } from "@/components/discord_icon";
import { AdminMessages } from "@/components/social/admin.messages";
import { AdminDialog } from "@/components/social/admin_dialog";
import { ThemeColorButton } from "@/components/theme_color_picker/theme_color_button";
import { useDolphinActions } from "@/lib/dolphin/use_dolphin_actions";
import { DolphinStatus, useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { usePlay, usePlayDialogs } from "@/lib/dolphin/use_play";
import hintStyles from "@/lib/emissary/emissary_hint.module.css";
import { useEmissary } from "@/lib/emissary/use_emissary";
import { useEmissaryHintGlows } from "@/lib/emissary/use_emissary_hint";
import { useEmissaryUpdate } from "@/lib/emissary/use_emissary_update";
import { useGames } from "@/lib/games/use_games";
import { useAccount, useIsAdmin } from "@/lib/hooks/use_account";
import { useAppUpdate } from "@/lib/hooks/use_app_update";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useLoginModal } from "@/lib/hooks/use_login_modal";
import { useRouteMemory } from "@/lib/hooks/use_route_memory";
import { useNotificationSounds, usePlayProjectPlusWith } from "@/lib/hooks/use_settings";
import { useSettingsModal } from "@/lib/hooks/use_settings_modal";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useTournamentsUrl } from "@/lib/hooks/use_tournaments_url";
import { useTournamentsShown } from "@/lib/tournaments/use_tournaments";
import { AddonsSettingsMessages } from "@/pages/settings/addons_settings/addons_settings.messages";
import { CalledSets } from "@/pages/tournaments/called_box";
import { useServices } from "@/services";

import logo from "./images/logo.png";
import { QueueBox } from "./queue_box";
import { type EdgeSizes, clampWidth, ResizeEdge } from "./resize_edge";
import { ShellMessages as Messages } from "./shell.messages";
import styles from "./sidebar.module.css";
import { TestAccounts } from "./test_accounts";
import { LauncherUpdateRing, SetupRing } from "./update_ring";
import { useFoldMotion } from "./use_fold_motion";
import { WindowDragStrip } from "./window_drag_strip";

const isMac = window.launcher.bootstrap.isMac;

/** Open, or folded to its icons; remembered on this computer. */
type SidebarChoice = "open" | "folded";
const SIDEBAR_KEY = "SIDEBAR";
/** The open width, dragged on its right edge (resize_edge.tsx): the width it had before is the least. */
const SIDEBAR_WIDTH_KEY = "SIDEBAR_WIDTH";
const SIDEBAR_SIZES: EdgeSizes = { min: 216, max: 360, folded: 61 };

/** The spacer's least height between the pages and the bottom group (sidebar.module.css .spacer). */
const SPACER_MIN = 12;
/** The folded tools as a column (6 px over six 30 px buttons) less as the menu button (6 px over one). */
const TOOLS_SAVED = 5 * 30;

export type NavItem = {
  subpath: string;
  title: () => string;
  Icon: React.ComponentType<{ className?: string }>;
  /** After the label: a count (Other Games' public rooms, Spectate's live games; null hides it) or the beta mark. */
  Badge?: React.ComponentType;
  /** The icon in the trophy's gold (Tournaments, as the header's trophy was). */
  gold?: boolean;
  /** Shown only while the server shows this player tournaments (`useTournamentsShown`). */
  tournaments?: boolean;
};

/**
 * The launcher's left column (docs/design/launcher-redesign.md §2), in place of Slippi's header: the product name
 * (it checks for updates, as Slippi's logo does), a set-up step or a launcher update while there is one (the old
 * Play button's states), the pages with their names, the tournaments trophy while the server names a page, the
 * player's search or match (QueueBox), the player's card (their own profile) and the tools: Settings, Theme Color,
 * Report a bug, Discord, the notification sounds and controller mode.
 *
 * It folds as the players rail does, to a column as wide as the folded rail (§14): the logo (the app icon's ball; it
 * still checks for updates), a ring for a set-up step or a launcher update, the pages' icons with their names in
 * tooltips, the player's stock icon in the card's box, and the tools one under another. In a window too short for
 * that column the tools are one menu button whose popup rolls up over everything with the six in it; the bottom
 * group (the arrows, the search, the card, the tools) always shows and only the pages' icons scroll, faded where they
 * are cut off (at smaller heights a menu button opens a vertical pop-up over everything with the 6 buttons).
 */
export const Sidebar = ({ items }: { items: readonly NavItem[] }) => {
  const openLogin = useLoginModal((store) => store.openModal);
  const { open: openSettings } = useSettingsModal();
  const currentUser = useAccount((store) => store.user);
  const { showError } = useToasts();
  const [choice, setChoice] = useLocalStorage<SidebarChoice>(SIDEBAR_KEY, "open");
  const folded = choice === "folded";
  const [storedWidth, setWidth] = useLocalStorage(SIDEBAR_WIDTH_KEY, SIDEBAR_SIZES.min);
  const width = clampWidth(storedWidth, SIDEBAR_SIZES);
  // Folded, the tools are a column: their names show beside them, not over the next one.
  const toolTip = folded ? "right" : undefined;
  const foldLabel = folded ? Messages.openSidebar() : Messages.foldSidebar();
  const fit = useFoldedFit(folded);
  useFoldMotion(fit.asideRef, folded, { open: width, folded: SIDEBAR_SIZES.folded });
  const { navRef, indicatorRef } = useNavIndicator(folded);
  const pages = useShownPages(items);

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
            <SetupStatus folded={folded} />
            <nav ref={navRef} className={styles.nav} data-indicator="">
              <span ref={indicatorRef} className={styles.indicator} aria-hidden="true" />
              {pages.map((item) => (
                <NavLink key={item.subpath} item={item} folded={folded} />
              ))}
              <TournamentsLink folded={folded} />
              <AdminButton folded={folded} />
            </nav>
          </div>
        </div>
        <div className={styles.spacer} data-window-drag={isMac ? "" : undefined} />
        <div ref={fit.bottomRef} className={styles.group}>
          {/* The fold arrows: at the bottom, over the search and the player's card (Sarah's board). */}
          <div className={styles.foldRow}>
            {/* Test mode with a seeder's accounts (staging): one click to be another player. */}
            {!folded && <TestAccounts />}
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
          {/* The player's called tournament sets, on every page (docs/design/tournaments-ui.md §2). */}
          <CalledSets folded={folded} />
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
        <PlayDialogs />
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

/** What Play asks before it starts the game (use_play.ts), wherever it was pressed. */
export const PlayDialogs = () => {
  const play = usePlay();
  const { startGameOpen, activateOnlineOpen, setStartGameOpen, setActivateOnlineOpen } = usePlayDialogs();
  return (
    <>
      <StartGameOfflineDialog
        open={startGameOpen}
        onCancel={() => setStartGameOpen(false)}
        onPlayOffline={() => void play({ offlineOnly: true })}
      />
      <ActivateOnlineDialog
        open={activateOnlineOpen}
        onClose={() => setActivateOnlineOpen(false)}
        onSubmit={() => void play({})}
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
 * Settings, Theme Color, Report a bug, Discord, the bell and controller mode; in a column (folded, or the folded menu's
 * popup) the other way up, controller mode on top and Settings at the bottom.
 */
export const Tools = ({ placement, openSettings }: { placement?: "right"; openSettings: () => void }) => {
  // Settings glows until Add-ons has been seen, the first step of EmissaryRecomp's hint (use_emissary_hint.ts).
  const settingsGlows = useEmissaryHintGlows();
  const tools = [
    <Tooltip key="settings" title={HeaderMessages.settings()} placement={placement}>
      <IconButton
        aria-label={HeaderMessages.settings()}
        onClick={openSettings}
        className={settingsGlows ? hintStyles.glow : undefined}
      >
        <SettingsOutlinedIcon />
      </IconButton>
    </Tooltip>,
    <ThemeColorButton key="theme" placement={placement} />,
    <BugReportButton key="bug" placement={placement} />,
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
    <SoundsToggle key="sounds" placement={placement} />,
    <ControllerToggle key="controller" placement={placement} />,
  ];
  // Beside the column (tooltips at the right) = a column.
  return <>{placement === "right" ? tools.reverse() : tools}</>;
};

/**
 * The folded tools in a short window: a menu button whose popup rolls up over everything with the six in a column.
 * A pick closes it; the popup stays mounted so Report a bug's dialog (inside its button) stays open.
 */
export const ToolsMenu = ({ openSettings }: { openSettings: () => void }) => {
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

/** `inBar`: in the bottom bar (page_bar.tsx), an icon as in the folded sidebar, but the page that is open has its name. */
export const NavLink = ({ item, folded, inBar = false }: { item: NavItem; folded: boolean; inBar?: boolean }) => {
  const resolved = useResolvedPath(item.subpath);
  const match = useMatch({ path: resolved.pathname, end: false });
  const clearLastRoute = useRouteMemory((s) => s.clearLastRoute);
  const { Icon, Badge } = item;
  const iconOnly = folded && !(inBar && match != null);
  const [tipOpen, setTipOpen] = useState(false);
  useEffect(() => {
    if (!iconOnly) {
      setTipOpen(false);
    }
  }, [iconOnly]);
  // Clicking the page you're on opens its first tab (Replays > Highlights -> Replays); coming back from another page
  // still opens the tab you left it on.
  const onClick = () => {
    setTipOpen(false);
    if (match != null) {
      clearLastRoute(item.subpath);
    }
  };
  // Folded: the icon alone with its name in a tooltip (as the folded rail's friends), the count on its corner.
  return (
    <Tooltip
      title={iconOnly ? item.title() : ""}
      open={iconOnly && tipOpen}
      onOpen={() => {
        if (iconOnly) {
          setTipOpen(true);
        }
      }}
      onClose={() => setTipOpen(false)}
      placement={inBar ? "top" : "right"}
      disableInteractive={true}
      TransitionProps={inBar ? { timeout: { enter: 140, exit: 0 } } : undefined}
    >
      <Link
        to={item.subpath}
        onClick={onClick}
        onPointerDown={() => setTipOpen(false)}
        onPointerLeave={() => setTipOpen(false)}
        onBlur={() => setTipOpen(false)}
        className={clsx(styles.navItem, match != null && styles.on, item.gold && styles.trophy)}
        aria-current={match != null ? "page" : undefined}
        aria-label={iconOnly ? item.title() : undefined}
        data-testid={`nav-${item.subpath}`}
      >
        <Icon className={styles.navIcon} />
        {!iconOnly && <span className={styles.navLabel}>{item.title()}</span>}
        {Badge && <Badge />}
      </Link>
    </Tooltip>
  );
};

/** The pages this player is shown: Tournaments only while the server shows them tournaments. */
export function useShownPages(items: readonly NavItem[]): readonly NavItem[] {
  const tournamentsShown = useTournamentsShown();
  return useMemo(() => items.filter((item) => tournamentsShown || !item.tournaments), [items, tournamentsShown]);
}

/**
 * The server's trophy link (docs/trophy-button.md; it opens in the browser), while the server names a page for it and
 * the launcher's own Tournaments page is not shown.
 */
export const TournamentsLink = ({ folded, inBar = false }: { folded: boolean; inBar?: boolean }) => {
  const url = useTournamentsUrl();
  const tournamentsShown = useTournamentsShown();
  const name = HeaderMessages.tournaments();
  if (!url || tournamentsShown) {
    return null;
  }
  return (
    <Tooltip title={folded ? name : ""} placement={inBar ? "top" : "right"} disableInteractive={true}>
      <a
        className={clsx(styles.navItem, styles.trophy)}
        href={url}
        target="_blank"
        rel="noopener noreferrer"
        aria-label={folded ? name : undefined}
      >
        <EmojiEventsRoundedIcon className={styles.navIcon} />
        {!folded && <span className={styles.navLabel}>{name}</span>}
      </a>
    </Tooltip>
  );
};

/** The admin tools' box (an admin account only). */
export const AdminButton = ({ folded, inBar = false }: { folded: boolean; inBar?: boolean }) => {
  const isAdmin = useIsAdmin();
  const [open, setOpen] = useState(false);
  const name = AdminMessages.admin();
  if (!isAdmin) {
    return null;
  }
  return (
    <>
      <Tooltip title={folded ? name : ""} placement={inBar ? "top" : "right"} disableInteractive={true}>
        <button
          type="button"
          className={clsx(styles.navButton, styles.navItem)}
          aria-label={folded ? name : undefined}
          data-testid="admin-button"
          onClick={() => setOpen(true)}
        >
          <AdminPanelSettingsRoundedIcon className={styles.navIcon} />
          {!folded && <span className={styles.navLabel}>{name}</span>}
        </button>
      </Tooltip>
      <AdminDialog open={open} onClose={() => setOpen(false)} />
    </>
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
export const SetupStatus = ({ folded }: { folded: boolean }) => {
  const play = usePlay();
  const onClick = () => void play({});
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
export const LogoButton = ({ folded }: { folded: boolean }) => {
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
const SoundsToggle = ({ placement }: { placement?: "right" }) => {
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
export function useNavIndicator(folded: boolean) {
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
