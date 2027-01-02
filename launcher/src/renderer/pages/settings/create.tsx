// What is on the Settings page (settings_page.tsx), top to bottom: five sections of settings, each of two columns of
// groups, then Help, Mod Versions and Credits; the index has them and Changelog.
import { DolphinLaunchType } from "@dolphin/types";
import ArticleOutlinedIcon from "@mui/icons-material/ArticleOutlined";
import ExtensionOutlinedIcon from "@mui/icons-material/ExtensionOutlined";
import FavoriteBorderRoundedIcon from "@mui/icons-material/FavoriteBorderRounded";
import ForumOutlinedIcon from "@mui/icons-material/ForumOutlined";
import HelpOutlineRoundedIcon from "@mui/icons-material/HelpOutlineRounded";
import LayersOutlinedIcon from "@mui/icons-material/LayersOutlined";
import SlowMotionVideoIcon from "@mui/icons-material/SlowMotionVideo";
import SportsEsportsOutlinedIcon from "@mui/icons-material/SportsEsportsOutlined";
import WidgetsOutlinedIcon from "@mui/icons-material/WidgetsOutlined";
import React from "react";

import { useLatestChangelog } from "@/lib/changelog/latest_changelog";
import { useToasts } from "@/lib/hooks/use_toasts";

import { BrawlbackGroup, EmissaryGroup } from "./addons_settings/addons_settings";
import { AdvancedGroup } from "./advanced_app_settings/advanced_app_settings";
import { AppearanceGroup } from "./appearance_settings/appearance_settings";
import { ClipsGroup } from "./clips_settings/clips_settings";
import { ConnectionsGroup } from "./connections_settings/connections_settings";
import { SettingsCreateMessages as Messages } from "./create.messages";
import { CreditsPage } from "./credits_page/credits_page";
import { DolphinAdvancedGroup, PlaybackDolphinGroup } from "./dolphin_settings/dolphin_settings";
import { FoldersGroup } from "./folders_settings/folders_settings";
import { GameGroup } from "./game_settings/game_settings";
import { GeckoCodesGroup } from "./game_settings/gecko_codes_setting";
import { InputDelaySetting } from "./game_settings/input_delay_setting";
import { CommonProblems, SupportBox } from "./help_page/help_page";
import { ModVersionsMessages } from "./mod_versions/mod_versions.messages";
import { ModVersionsPage } from "./mod_versions/mod_versions_page";
import { SETTINGS_SECTION } from "./paths";
import { ReplaysGroup } from "./replay_settings/replay_settings";
import { SettingsPage } from "./settings_page";
import { ChatGroup, DiscordGroup, QuickChatGroup, SpectateGroup } from "./social_settings/social_settings";
import { TrainingSettings } from "./training_settings/training_settings";
import type { SettingsEntry } from "./types";

export function createSettingsPage(): { Page: React.ComponentType } {
  const settings = (showChangelog: () => void): SettingsEntry[] => [
    {
      id: SETTINGS_SECTION.game,
      name: () => Messages.game(),
      icon: <SportsEsportsOutlinedIcon />,
      bands: [
        {
          // The Game Dolphin's Configure is in GameGroup; its version, build and resets in App Settings.
          left: <GameGroup />,
          right: (
            <>
              <InputDelaySetting />
              <GeckoCodesGroup />
            </>
          ),
        },
      ],
    },
    {
      id: SETTINGS_SECTION.replays,
      name: () => Messages.replays(),
      icon: <SlowMotionVideoIcon />,
      bands: [
        {
          // Clips is the tallest: alone at the right, so the columns end together.
          left: (
            <>
              <ReplaysGroup />
              <PlaybackDolphinGroup />
            </>
          ),
          right: <ClipsGroup />,
        },
      ],
    },
    {
      id: SETTINGS_SECTION.social,
      name: () => Messages.social(),
      icon: <ForumOutlinedIcon />,
      bands: [
        {
          // The account's links to start.gg and parry.gg (docs/design/tournaments.md §21) under Chat, the shorter column.
          left: (
            <>
              <ChatGroup />
              <ConnectionsGroup />
            </>
          ),
          right: (
            <>
              <SpectateGroup />
              <DiscordGroup />
            </>
          ),
        },
        { full: <QuickChatGroup /> },
      ],
    },
    {
      id: SETTINGS_SECTION.addons,
      name: () => Messages.addons(),
      icon: <ExtensionOutlinedIcon />,
      bands: [
        {
          left: (
            <>
              <EmissaryGroup />
              <TrainingSettings />
            </>
          ),
          right: <BrawlbackGroup />,
        },
      ],
    },
    {
      id: SETTINGS_SECTION.app,
      name: () => Messages.appSettings(),
      icon: <WidgetsOutlinedIcon />,
      bands: [
        {
          // What most change at the left; Advanced and the Dolphins' builds and resets together at the right.
          left: (
            <>
              <AppearanceGroup />
              <FoldersGroup />
            </>
          ),
          right: (
            <>
              <AdvancedGroup />
              <DolphinAdvancedGroup dolphinType={DolphinLaunchType.NETPLAY} />
              <DolphinAdvancedGroup dolphinType={DolphinLaunchType.PLAYBACK} />
            </>
          ),
        },
      ],
    },
    {
      id: SETTINGS_SECTION.help,
      name: () => Messages.help(),
      icon: <HelpOutlineRoundedIcon />,
      aside: true,
      bands: [{ left: <SupportBox />, right: <CommonProblems /> }],
    },
    {
      // The games and releases on this computer (docs/design/mod-versions.md): after Help, as its list gets long, and
      // under the index's line with Help, so the index keeps the page's order.
      id: SETTINGS_SECTION.modVersions,
      name: () => ModVersionsMessages.title(),
      icon: <LayersOutlinedIcon />,
      aside: true,
      bands: [{ full: <ModVersionsPage /> }],
    },
    {
      id: SETTINGS_SECTION.credits,
      name: () => Messages.credits(),
      icon: <FavoriteBorderRoundedIcon />,
      aside: true,
      bands: [{ full: <CreditsPage /> }],
    },
    {
      // The newest patch notes' popup (lib/changelog/latest_changelog.tsx): not a scrolling section, so it sits at the
      // bottom as a distinct button.
      name: () => Messages.changelog(),
      icon: <ArticleOutlinedIcon />,
      onClick: showChangelog,
    },
  ];

  const Page = () => {
    const toasts = useToasts();
    const showLatest = useLatestChangelog((s) => s.showLatest);
    const entries = React.useMemo(() => settings(() => showLatest(toasts)), [showLatest, toasts]);
    return <SettingsPage entries={entries} />;
  };

  return { Page };
}
