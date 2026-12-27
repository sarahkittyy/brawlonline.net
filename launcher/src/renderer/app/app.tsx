import React from "react";
import { Navigate, Route, Routes, useLocation } from "react-router-dom";

import { ControllerHints } from "@/app/controller/controller_hints";
import { LoginDialog } from "@/app/header/login_dialog";
import { PageBar } from "@/app/shell/page_bar";
import { PlayersRail } from "@/app/shell/players_rail";
import type { NavItem } from "@/app/shell/sidebar";
import { Sidebar } from "@/app/shell/sidebar";
import { WindowButtonsRoom, WindowDragStrip } from "@/app/shell/window_drag_strip";
import { AuthGuard } from "@/components/auth_guard";
import { LoginNotice } from "@/components/login_notice/login_notice";
import { ProfileDialog } from "@/components/profile/profile_dialog";
import { RosettaInstallDialog } from "@/components/rosetta_install_dialog/rosetta_install_dialog";
import { SocialRoot } from "@/components/social/social_root";
import { ChangelogDialog } from "@/lib/changelog/changelog_dialog";
import { useControllerMode } from "@/lib/controller/use_controller_mode";
import { CooldownNoticeDialog } from "@/lib/cooldown/cooldown_notice_dialog";
import { EmissaryDialog } from "@/lib/emissary/emissary_dialog";
import { OnlineGameSync } from "@/lib/hooks/online_game_sync";
import { RatingSync } from "@/lib/hooks/rating_sync";
import { useSettingsModal } from "@/lib/hooks/use_settings_modal";
import { animationsOff } from "@/lib/motion/animations_off";
import { installPPlusBuildDialogPreview, PPlusBuildDialog } from "@/lib/pplus/pplus_build_dialog";
import { installReplayVersionDialogPreview, ReplayVersionDialog } from "@/lib/pplus/replay_version_dialog";
import { refreshPPlusVersions } from "@/lib/pplus/use_pplus_versions";
import { ProjectPunchDialog } from "@/lib/project_punch/project_punch_dialog";
import { WatchDownloadDialog } from "@/lib/spectate/watch_download_dialog";
import type { AuthUser } from "@/services/auth/types";

type MenuItem = NavItem & {
  /** A page with no sidebar entry (reached from elsewhere: a profile, the old match history address). */
  hidden?: boolean;
};

type PrivateMenuItem = MenuItem & {
  Component: React.ComponentType<{ user: AuthUser }>;
  default?: boolean;
  private: true;
};

export type MainMenuItem =
  | (MenuItem & {
      Component: React.ComponentType;
      default?: boolean;
      private?: false;
    })
  | PrivateMenuItem;

export const App = React.memo(({ menuItems }: { menuItems: readonly MainMenuItem[] }) => {
  const defaultRoute = menuItems.find((item) => item.default);
  const { open: openSettings } = useSettingsModal();
  const controllerMode = useControllerMode((s) => s.on);
  const page = useLocation().pathname.split("/")[2] ?? "";
  const selfScrolling =
    page === "play" ||
    page === "rulesets" ||
    page === "spectate" ||
    page === "replays" ||
    page === "leaderboard" ||
    page === "other-games" ||
    page === "skins";
  const pages = React.useMemo(() => menuItems.filter((item) => !item.hidden), [menuItems]);
  const prevControllerMode = React.useRef(controllerMode);
  const lastSwipeAtRef = React.useRef(0);
  const [modeSwitch, setModeSwitch] = React.useState<"toController" | "toDesktop" | undefined>(undefined);
  React.useLayoutEffect(() => {
    if (prevControllerMode.current === controllerMode) {
      return;
    }
    prevControllerMode.current = controllerMode;
    setModeSwitch(controllerMode ? "toController" : "toDesktop");
    const timer = window.setTimeout(() => setModeSwitch(undefined), 420);
    return () => window.clearTimeout(timer);
  }, [controllerMode]);
  // Which Project+ releases' replays can play here (the replay rows' version tags).
  React.useEffect(() => {
    void refreshPPlusVersions();
    installReplayVersionDialogPreview();
    installPPlusBuildDialogPreview();
  }, []);
  React.useEffect(() => {
    document.documentElement.toggleAttribute("data-controller-mode", controllerMode);
    return () => {
      document.documentElement.removeAttribute("data-controller-mode");
    };
  }, [controllerMode]);
  useTrackpadTabSwipe(lastSwipeAtRef);
  useEscapeToSettings(openSettings);
  // docs/design/launcher-redesign.md §2: the sidebar, the page, the players rail. In controller mode the sidebar is a
  // bar under the page (docs/design/controller-mode.md).
  return (
    <div
      data-mode-switch={modeSwitch}
      style={{
        display: "flex",
        height: "100%",
        width: "100%",
        overflow: "hidden",
      }}
    >
      <OnlineGameSync />
      <RatingSync />
      {!controllerMode && <Sidebar items={pages} />}
      {/* The page, with the chat bar under it (its windows open over the page, never over the sidebar or rail). It is
          the backdrop the sidebars and the page's cards sit over (docs/design/depth-and-motion.md): what paints itself
          the page's colour in it (sticky bars, cut-out rings) takes the backdrop's. */}
      <div
        style={
          {
            position: "relative",
            flex: 1,
            minWidth: 0,
            minHeight: 0,
            overflow: "hidden",
            display: "flex",
            flexDirection: "column",
            backgroundColor: "var(--backdrop)",
            "--page": "var(--backdrop)",
          } as React.CSSProperties
        }
      >
        {controllerMode && <WindowButtonsRoom />}
        <main
          data-self-scroll={selfScrolling ? "" : undefined}
          style={{
            flex: 1,
            minWidth: 0,
            minHeight: 0,
            overflow: selfScrolling ? "hidden" : "auto",
            display: "flex",
          }}
        >
          <PageEnter
            tabOrder={pages.map((item) => item.subpath)}
            controllerMode={controllerMode}
            lastSwipeAtRef={lastSwipeAtRef}
          >
            <Routes>
              {menuItems.map((item) => {
                const element = item.private ? (
                  <AuthGuard fallback={<LoginNotice />} render={(user) => <item.Component user={user} />} />
                ) : (
                  <item.Component />
                );
                return <Route key={item.subpath} path={`${item.subpath}/*`} element={element} />;
              })}
              {/* The Home tabs' old addresses (route memory, links, page requests). */}
              <Route path="home/spectate/*" element={<Navigate replace={true} to="/main/spectate" />} />
              <Route path="home/mods/*" element={<Navigate replace={true} to="/main/other-games" />} />
              <Route path="home/*" element={<Navigate replace={true} to="/main/play" />} />
              {defaultRoute && <Route path="*" element={<Navigate replace={true} to={`${defaultRoute.subpath}`} />} />}
            </Routes>
          </PageEnter>
        </main>
        <ControllerHints />
        {controllerMode && <PageBar items={pages} />}
        {/* Over the pages' top padding, under the chat's windows (after it, they win). */}
        <WindowDragStrip height={16} />
        <SocialRoot />
      </div>
      <PlayersRail />
      <ProfileDialog />
      <LoginDialog />
      <ReplayVersionDialog />
      <WatchDownloadDialog />
      <PPlusBuildDialog />
      <ProjectPunchDialog />
      <EmissaryDialog />
      <RosettaInstallDialog />
      <ChangelogDialog />
      <CooldownNoticeDialog />
    </div>
  );
});

/**
 * The page, keyed by the sidebar page it belongs to: opening another page plays its entrance (it rises a few pixels as
 * it fades in, docs/design/depth-and-motion.md); in controller mode it slides horizontally in the direction of the tab
 * switch. Moving inside a page (a sub-tab, a filter) does not replay it.
 */
const PageEnter = ({
  children,
  tabOrder,
  controllerMode,
  lastSwipeAtRef,
}: {
  children: React.ReactNode;
  tabOrder: readonly string[];
  controllerMode: boolean;
  lastSwipeAtRef: React.MutableRefObject<number>;
}) => {
  const page = useLocation().pathname.split("/")[2] ?? "";
  const idx = tabOrder.indexOf(page);
  const prevIdxRef = React.useRef<number>(idx);
  const dirRef = React.useRef<"next" | "prev" | undefined>(undefined);
  const slideModeRef = React.useRef(false);
  const boxRef = React.useRef<HTMLDivElement>(null);

  if (idx !== prevIdxRef.current) {
    const prev = prevIdxRef.current;
    const last = tabOrder.length - 1;
    if (prev >= 0 && idx >= 0 && last > 0) {
      if (prev === last && idx === 0) {
        dirRef.current = "next";
      } else if (prev === 0 && idx === last) {
        dirRef.current = "prev";
      } else {
        dirRef.current = idx > prev ? "next" : "prev";
      }
    } else {
      dirRef.current = undefined;
    }
    slideModeRef.current = controllerMode || performance.now() - lastSwipeAtRef.current < 500;
    prevIdxRef.current = idx;
  }

  const slide = slideModeRef.current ? dirRef.current : undefined;
  React.useLayoutEffect(() => {
    const el = boxRef.current;
    if (!el || !slide || animationsOff()) {
      el?.removeAttribute("data-sliding");
      return;
    }
    el.setAttribute("data-sliding", "");
    const done = () => el.removeAttribute("data-sliding");
    const onEnd = (e: AnimationEvent) => {
      if (e.target === el) {
        done();
      }
    };
    el.addEventListener("animationend", onEnd);
    const timer = window.setTimeout(done, 400);
    return () => {
      el.removeEventListener("animationend", onEnd);
      window.clearTimeout(timer);
      done();
    };
  }, [page, slide]);

  return (
    <div
      ref={boxRef}
      key={page}
      className="ppoPageEnter"
      data-slide={slide}
      style={{ flex: 1, minWidth: 0, minHeight: 0, display: "flex" }}
    >
      {children}
    </div>
  );
};

const SWIPE_THRESHOLD = 90;
const SWIPE_GAP_MS = 160;
const SWIPE_COOLDOWN_MS = 450;

const canScrollHorizontally = (target: EventTarget | null): boolean => {
  for (let el = target instanceof Element ? target : null; el && el !== document.body; el = el.parentElement) {
    if (el.scrollWidth > el.clientWidth + 1 && /auto|scroll/.test(getComputedStyle(el).overflowX)) {
      return true;
    }
  }
  return false;
};

/** Two-finger horizontal trackpad swipes switch main tabs (both modes) and Settings sections. */
export const useTrackpadTabSwipe = (lastSwipeAtRef?: React.MutableRefObject<number>) => {
  React.useEffect(() => {
    let accumX = 0;
    let lastAt = 0;
    let lockedUntil = 0;
    const onWheel = (event: WheelEvent) => {
      const { deltaX, deltaY, target } = event;
      const now = performance.now();
      if (now < lockedUntil) {
        accumX = 0;
        return;
      }
      const inMain = window.location.hash.startsWith("#/main");
      const inSettings = window.location.hash.startsWith("#/settings");
      if (!inMain && !inSettings) {
        return;
      }
      if (target instanceof Element) {
        if (
          target.closest(
            '.MuiModal-root, [role="dialog"], [role="menu"], [role="listbox"], input, textarea, [contenteditable="true"]',
          )
        ) {
          return;
        }
        if (canScrollHorizontally(target)) {
          return;
        }
      }
      // Reset when starting a new gesture or when vertical scrolling dominates.
      if (now - lastAt > SWIPE_GAP_MS || Math.abs(deltaY) >= Math.abs(deltaX)) {
        accumX = 0;
        lastAt = now;
        return;
      }
      lastAt = now;
      if (Math.abs(deltaX) < 2) {
        return;
      }
      accumX += deltaX;
      if (Math.abs(accumX) < SWIPE_THRESHOLD) {
        return;
      }
      const step = accumX > 0 ? 1 : -1;
      accumX = 0;
      lockedUntil = now + SWIPE_COOLDOWN_MS;
      const selector = inSettings
        ? "[data-testid^=settings-index-]:not(:disabled)"
        : "[data-testid=sidebar] [data-testid^=nav-]";
      const activeAttr = inSettings ? "true" : "page";
      const tabs = Array.from(document.querySelectorAll<HTMLElement>(selector));
      if (tabs.length === 0) {
        return;
      }
      const current = tabs.findIndex((tab) => tab.getAttribute("aria-current") === activeAttr);
      const base = current >= 0 ? current : 0;
      if (lastSwipeAtRef) {
        lastSwipeAtRef.current = now;
      }
      tabs[(base + step + tabs.length) % tabs.length]?.click();
    };
    window.addEventListener("wheel", onWheel, { passive: true });
    return () => window.removeEventListener("wheel", onWheel);
  }, [lastSwipeAtRef]);
};

const OPEN_OVERLAY_SELECTOR =
  '.MuiModal-root:not([aria-hidden="true"]), [role="dialog"]:not([aria-hidden="true"]), [role="menu"]:not([aria-hidden="true"]), [role="listbox"]:not([aria-hidden="true"])';

/** Pressing Escape on the main launcher opens Settings (ignored for controller synthetic Escape, inputs, and overlays). */
const useEscapeToSettings = (openSettings: () => void) => {
  React.useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.isTrusted || event.key !== "Escape" || event.defaultPrevented || event.repeat) {
        return;
      }
      if (!window.location.hash.startsWith("#/main")) {
        return;
      }
      if (event.target instanceof Element) {
        if (event.target.closest(`${OPEN_OVERLAY_SELECTOR}, input, textarea, [contenteditable="true"]`)) {
          return;
        }
      }
      if (document.querySelector(OPEN_OVERLAY_SELECTOR)) {
        return;
      }
      openSettings();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [openSettings]);
};
