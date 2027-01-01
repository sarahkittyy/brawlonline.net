import AlbumOutlinedIcon from "@mui/icons-material/AlbumOutlined";
import CheckroomOutlinedIcon from "@mui/icons-material/CheckroomOutlined";
import EmojiEventsRoundedIcon from "@mui/icons-material/EmojiEventsRounded";
import HistoryIcon from "@mui/icons-material/History";
import LeaderboardOutlinedIcon from "@mui/icons-material/LeaderboardOutlined";
import LiveTvIcon from "@mui/icons-material/LiveTv";
import RuleOutlinedIcon from "@mui/icons-material/RuleOutlined";
import SdCardOutlinedIcon from "@mui/icons-material/SdCardOutlined";
import SportsEsportsOutlinedIcon from "@mui/icons-material/SportsEsportsOutlined";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import React from "react";
import { HashRouter as Router, Navigate, Route, Routes } from "react-router-dom";

import { ThemeColorPicker } from "@/components/theme_color_picker/theme_color_picker";
import { LatestChangelogDialog } from "@/lib/changelog/latest_changelog";
import { useDiscordPresence } from "@/lib/discord/use_discord_activity";
import { usePlaybackOverlay } from "@/lib/dolphin/use_playback_overlay";
import { useAppStore } from "@/lib/hooks/use_app_store";
import { useLastPageTracker } from "@/lib/hooks/use_last_page";
import { usePageRequestListeners } from "@/lib/hooks/use_page_request_listeners";
import { usePageNavigationShortcuts } from "@/lib/hooks/use_shortcuts";
import { useLauncherQuietWake } from "@/lib/launcher_quiet";
import { PlayLinks, useBrawlLinks } from "@/lib/rulesets/use_brawl_links";
import { DojoPage } from "@/pages/dojo/dojo_page";
import { DojoMessages } from "@/pages/dojo/dojo_page.messages";
import { FrameDataIcon } from "@/pages/dojo/frame_data_icon";
import { ModsTab } from "@/pages/home/mods/mods_tab";
import { Spectate } from "@/pages/home/spectate/spectate";
import { LeaderboardPage } from "@/pages/leaderboard/leaderboard_page";
import { NotFoundPage } from "@/pages/not_found/not_found_page";
import { HomeLaunchButton } from "@/pages/play/launch_button";
import { PlayPage } from "@/pages/play/play_page";
import { createQuickStartPage } from "@/pages/quick_start/create";
import { useQuickStartStore } from "@/pages/quick_start/use_quick_start";
import { createReplaysPage } from "@/pages/replays/create";
import { useHighlightNavigation } from "@/pages/replays/replay_file_stats/highlights/highlight_playlist";
import { RulesetsPage } from "@/pages/rulesets/rulesets_page";
import { createSettingsPage } from "@/pages/settings/create";
import { SkinsPage } from "@/pages/skins/skins_page";
import { TournamentsBadge, TournamentsPage } from "@/pages/tournaments/tournaments_page";
import { WiiPage } from "@/pages/wii/wii_page";
import { createServiceProvider } from "@/services";
import type { Services } from "@/services/types";

import type { MainMenuItem } from "./app";
import { App as AppImpl } from "./app";
import { ControllerHost } from "./controller/controller_host";
import { CreateAppMessages as Messages } from "./create.messages";
import { HeaderMessages } from "./header/header.messages";
import { BetaBadge, OtherGamesBadge, SpectateBadge } from "./shell/nav_badges";
import { ShellMessages } from "./shell/shell.messages";

const SkinsRoute = () => <SkinsPage launch={<HomeLaunchButton />} />;

export function createApp({ services }: { services: Services }): {
  App: React.ComponentType;
} {
  const { Page: SettingsPage } = createSettingsPage();
  const { Page: QuickStartPage } = createQuickStartPage();
  const { Page: ReplaysPage } = createReplaysPage();

  // docs/design/launcher-redesign.md §2: the sidebar's pages, in the order they're used.
  const menuItems: MainMenuItem[] = [
    {
      subpath: "play",
      title: () => ShellMessages.play(),
      Component: PlayPage,
      Icon: SportsEsportsOutlinedIcon,
      default: true,
    },
    {
      subpath: "other-games",
      title: () => ShellMessages.otherGames(),
      Component: ModsTab,
      Icon: AlbumOutlinedIcon,
      Badge: OtherGamesBadge,
    },
    {
      subpath: "spectate",
      title: () => ShellMessages.spectate(),
      Component: Spectate,
      Icon: LiveTvIcon,
      Badge: SpectateBadge,
    },
    {
      // Match history and Replays as one page (docs/design/match-history-and-replays.md); its list is MatchHistoryPage.
      subpath: "replays",
      title: () => Messages.replays(),
      Component: ReplaysPage,
      Icon: HistoryIcon,
    },
    {
      subpath: "leaderboard",
      title: () => Messages.leaderboard(),
      Component: LeaderboardPage,
      Icon: LeaderboardOutlinedIcon,
    },
    {
      subpath: "rulesets",
      title: () => Messages.rulesets(),
      Component: RulesetsPage,
      Icon: RuleOutlinedIcon,
    },
    // The trophy (docs/design/tournaments-ui.md §2): where the header's link to a tournaments page was.
    {
      subpath: "tournaments",
      title: () => HeaderMessages.tournaments(),
      Component: TournamentsPage,
      Icon: EmojiEventsRoundedIcon,
      Badge: TournamentsBadge,
      gold: true,
      tournaments: true,
    },
    {
      // docs/design/skins.md: costume previews rendered by the game, the Project+ HD textures.
      subpath: "skins",
      title: () => Messages.skins(),
      Component: SkinsRoute,
      Icon: CheckroomOutlinedIcon,
      Badge: BetaBadge,
    },
    {
      // docs/wii.md: an SD card for a real Wii.
      subpath: "wii",
      title: () => Messages.wii(),
      Component: WiiPage,
      Icon: SdCardOutlinedIcon,
    },
    {
      // Opened by the Project+ chip's frame data part on Play (game_chips_view.tsx).
      subpath: "dojo",
      title: () => DojoMessages.title(),
      Component: DojoPage,
      Icon: FrameDataIcon,
      hidden: true,
    },
  ];

  const navigationPaths = menuItems.filter((item) => !item.hidden).map((item) => item.subpath);

  const MainAppPage = React.memo(() => {
    usePageNavigationShortcuts(navigationPaths);
    // `brawlonline://room/create?ruleset=...` links (the website's /r/<code> pages).
    useBrawlLinks();
    // The player's Discord activity (Settings > Social).
    useDiscordPresence();
    // The lists the launcher stopped polling beside a game, read again once it is looked at (launcher_quiet.ts).
    useLauncherQuietWake();

    return (
      <>
        <PlayLinks />
        <AppImpl menuItems={menuItems} />
      </>
    );
  });

  // Smart root redirect that checks if quick start is needed
  const RootRedirect = () => {
    const steps = useQuickStartStore((store) => store.steps);

    // Only redirect to the landing page if we actually have quick start steps
    if (steps.length > 0) {
      return <Navigate to="/landing" replace={true} />;
    }

    // Otherwise, go to the main page
    return <Navigate to="/main" replace={true} />;
  };

  const AppRoutes = () => {
    const currentLanguage = useAppStore((state) => state.currentLanguage);

    // Track last non-settings URL for modal return navigation
    useLastPageTracker();

    // Then add the page request listeners
    usePageRequestListeners();

    // The playback Dolphin's highlight list buttons and stars (highlight_playlist.ts), with any page open.
    useHighlightNavigation();
    usePlaybackOverlay();

    return (
      <>
        <Routes key={currentLanguage}>
          <Route path="/main/*" element={<MainAppPage />} />
          <Route path="/landing" element={<QuickStartPage />} />
          <Route path="/settings/*" element={<SettingsPage />} />
          <Route path="/" element={<RootRedirect />} />
          <Route element={<NotFoundPage />} />
        </Routes>
        {/* Settings > Appearance > Theme Color's wheel, over the main page. */}
        <ThemeColorPicker />
        {/* Settings > Changelog's popup. */}
        <LatestChangelogDialog />
        {/* The menus moved with a controller, while the sidebar's button has it on. */}
        <ControllerHost />
      </>
    );
  };

  const { ServiceProvider } = createServiceProvider({ services });

  const queryClient = new QueryClient({
    defaultOptions: {
      queries: {
        refetchIntervalInBackground: false,
        refetchOnMount: false,
        refetchOnWindowFocus: false,
        refetchOnReconnect: false,
        refetchInterval: false,
        retry: false,
      },
    },
  });

  // Providers need to be initialized before the rest of the app can use them
  const withProviders = (Component: React.ComponentType) => {
    return () => (
      <QueryClientProvider client={queryClient}>
        <ServiceProvider>
          <Router
            future={{
              v7_startTransition: true,
            }}
          >
            <Component />
          </Router>
        </ServiceProvider>
      </QueryClientProvider>
    );
  };

  return { App: withProviders(AppRoutes) };
}
