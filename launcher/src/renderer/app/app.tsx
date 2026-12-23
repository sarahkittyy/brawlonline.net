import React from "react";
import { Navigate, Route, Routes, useLocation } from "react-router-dom";

import { PlayersRail } from "@/app/shell/players_rail";
import type { NavItem } from "@/app/shell/sidebar";
import { Sidebar } from "@/app/shell/sidebar";
import { WindowDragStrip } from "@/app/shell/window_drag_strip";
import { AuthGuard } from "@/components/auth_guard";
import { LoginNotice } from "@/components/login_notice/login_notice";
import { RosettaInstallDialog } from "@/components/rosetta_install_dialog/rosetta_install_dialog";
import { SocialRoot } from "@/components/social/social_root";
import { ChangelogDialog } from "@/lib/changelog/changelog_dialog";
import { CooldownNoticeDialog } from "@/lib/cooldown/cooldown_notice_dialog";
import { EmissaryDialog } from "@/lib/emissary/emissary_dialog";
import { OnlineGameSync } from "@/lib/hooks/online_game_sync";
import { installPPlusBuildDialogPreview, PPlusBuildDialog } from "@/lib/pplus/pplus_build_dialog";
import { installReplayVersionDialogPreview, ReplayVersionDialog } from "@/lib/pplus/replay_version_dialog";
import { refreshPPlusVersions } from "@/lib/pplus/use_pplus_versions";
import { ProjectPunchDialog } from "@/lib/project_punch/project_punch_dialog";
import { useSettingsControllerMode } from "@/pages/settings/use_settings_controller_mode";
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
  const [controllerMode] = useSettingsControllerMode();
  const page = useLocation().pathname.split("/")[2] ?? "";
  const selfScrolling = page === "spectate" || page === "replays" || page === "leaderboard" || page === "other-games";
  const visibleItems = React.useMemo(() => menuItems.filter((item) => !item.hidden), [menuItems]);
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
  // docs/design/launcher-redesign.md §2: the sidebar, the page, the players rail.
  // In controller-focused mode, the main menu sidebar becomes a centered top pill bar inside the page column.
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
      {!controllerMode && <Sidebar items={visibleItems} />}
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
          <PageEnter tabOrder={visibleItems.map((item) => item.subpath)} controllerMode={controllerMode}>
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
              <Route path="chat/*" element={<Navigate replace={true} to="/main/play" />} />
              {defaultRoute && <Route path="*" element={<Navigate replace={true} to={`${defaultRoute.subpath}`} />} />}
            </Routes>
          </PageEnter>
        </main>
        {controllerMode && <Sidebar items={visibleItems} />}
        {/* Over the pages' top padding, under the chat's windows (after it, they win). */}
        <WindowDragStrip height={16} />
        <SocialRoot />
      </div>
      {!controllerMode && <PlayersRail />}
      <ReplayVersionDialog />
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

  return (
    <div
      key={page}
      className="ppoPageEnter"
      data-slide={controllerMode ? dirRef.current : undefined}
      style={{ flex: 1, minWidth: 0, minHeight: 0, display: "flex" }}
    >
      {children}
    </div>
  );
};
