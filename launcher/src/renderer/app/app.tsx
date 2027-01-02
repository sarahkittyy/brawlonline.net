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
  // Which Project+ releases' replays can play here (the replay rows' version tags).
  React.useEffect(() => {
    void refreshPPlusVersions();
    installReplayVersionDialogPreview();
    installPPlusBuildDialogPreview();
  }, []);
  // docs/design/launcher-redesign.md §2: the sidebar, the page, the players rail. In controller mode the sidebar is a
  // bar under the page (docs/design/controller-mode.md).
  return (
    <div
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
          <PageEnter>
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
 * it fades in, docs/design/depth-and-motion.md); moving inside a page (a tab, a filter) does not.
 */
const PageEnter = ({ children }: { children: React.ReactNode }) => {
  const page = useLocation().pathname.split("/")[2] ?? "";
  return (
    <div key={page} className="ppoPageEnter" style={{ flex: 1, minWidth: 0, minHeight: 0, display: "flex" }}>
      {children}
    </div>
  );
};
