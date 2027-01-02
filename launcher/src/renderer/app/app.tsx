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
import { OwnModForm } from "@/components/own_mods/own_mod_form";
import { ProfileDialog } from "@/components/profile/profile_dialog";
import { RosettaInstallDialog } from "@/components/rosetta_install_dialog/rosetta_install_dialog";
import { SocialRoot } from "@/components/social/social_root";
import { BetaPopup } from "@/components/tournament_beta/beta_popup";
import { ChangelogDialog } from "@/lib/changelog/changelog_dialog";
import { useControllerMode } from "@/lib/controller/use_controller_mode";
import { CooldownNoticeDialog } from "@/lib/cooldown/cooldown_notice_dialog";
import { EmissaryDialog } from "@/lib/emissary/emissary_dialog";
import { OnlineGameSync } from "@/lib/hooks/online_game_sync";
import { RatingSync } from "@/lib/hooks/rating_sync";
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
  const controllerMode = useControllerMode((s) => s.on);
  const pages = React.useMemo(() => menuItems.filter((item) => !item.hidden), [menuItems]);
  const prevControllerMode = React.useRef(controllerMode);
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
  // docs/design/launcher-redesign.md §2: the sidebar, the page, the players rail. In controller mode the sidebar is a
  // bar under the page (docs/design/controller-mode.md).
  return (
    <div
      data-mode-switch={modeSwitch}
      style={{
        display: "flex",
        height: "100%",
        width: "100%",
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
            display: "flex",
            flexDirection: "column",
            backgroundColor: "var(--backdrop)",
            "--page": "var(--backdrop)",
          } as React.CSSProperties
        }
      >
        {controllerMode && <WindowButtonsRoom />}
        <main style={{ flex: 1, minWidth: 0, minHeight: 0, overflow: "auto", display: "flex" }}>
          <PageEnter tabOrder={pages.map((item) => item.subpath)} controllerMode={controllerMode}>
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
        <BetaPopup />
      </div>
      <PlayersRail />
      <ProfileDialog />
      <LoginDialog />
      <ReplayVersionDialog />
      <WatchDownloadDialog />
      <OwnModForm />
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
}: {
  children: React.ReactNode;
  tabOrder: readonly string[];
  controllerMode: boolean;
}) => {
  const page = useLocation().pathname.split("/")[2] ?? "";
  const idx = tabOrder.indexOf(page);
  const prevIdxRef = React.useRef<number>(idx);
  const dirRef = React.useRef<"next" | "prev" | undefined>(undefined);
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
    prevIdxRef.current = idx;
  }

  const slide = controllerMode ? dirRef.current : undefined;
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
