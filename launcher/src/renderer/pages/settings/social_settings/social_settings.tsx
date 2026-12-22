import ChatOutlinedIcon from "@mui/icons-material/ChatOutlined";
import LiveTvOutlinedIcon from "@mui/icons-material/LiveTvOutlined";
import VisibilityOutlinedIcon from "@mui/icons-material/VisibilityOutlined";
// Settings > Social: chat (Show Chat, the Chat Key, the sounds' volume, the ignored players); Quick Chat's D-pad
// messages (docs/design/quick-chat.md); who can watch the player's games (the Spectate tab, their Twitch account when
// logged in on a server that can connect one, docs/design/twitch-live.md); their Discord activity
// (renderer/lib/discord), and its two parts; their Discord account when logged in on a server that can connect one
// (docs/design/coins-backend.md).
import React from "react";

import { DiscordIcon } from "@/components/discord_icon";
import { TwitchConnection } from "@/components/twitch/twitch";
import { TwitchMessages } from "@/components/twitch/twitch.messages";
import { useDiscordLink } from "@/lib/discord/use_discord_link";
import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import {
  useDisableChat,
  useDiscordActivity,
  useDiscordButtons,
  useDiscordShowPlayers,
  useEnableStreamGames,
} from "@/lib/hooks/use_settings";
import { useTwitchLink } from "@/lib/twitch/use_twitch";

import { NotificationVolume } from "../appearance_settings/notification_volume/notification_volume";
import { ChatKeySetting } from "../game_settings/chat_key_setting";
import { GameSettingsMessages } from "../game_settings/game_settings.messages";
import { SettingBlock, SettingGroup, SettingNote, SettingRow, SettingToggle } from "../settings_kit";
import { DiscordConnection } from "./discord_connection";
import { IgnoredUsers } from "./ignored_users";
import { QuickChatSetting } from "./quick_chat_setting";
import { SocialSettingsMessages as Messages } from "./social_settings.messages";

/** Chat: Show Chat, the key that opens it, how loud its sounds are, and the ignored players. */
export const ChatGroup = React.memo(function ChatGroup() {
  const [disableChat, setDisableChat] = useDisableChat();
  return (
    <SettingGroup title={Messages.chat()}>
      <SettingToggle
        value={!disableChat}
        onChange={(checked) => void setDisableChat(!checked)}
        icon={<ChatOutlinedIcon />}
        label={Messages.showChat()}
      />
      <ChatKeySetting />
      <NotificationVolume />
      <IgnoredUsers />
    </SettingGroup>
  );
});

/** Quick Chat's messages (dimmed while chat is off). */
export const QuickChatGroup = React.memo(function QuickChatGroup() {
  const [disableChat] = useDisableChat();
  return (
    <SettingGroup title={Messages.quickChat()}>
      <SettingBlock>
        <SettingNote>{Messages.quickChatDescription()}</SettingNote>
        <QuickChatSetting disabled={disableChat} />
      </SettingBlock>
    </SettingGroup>
  );
});

/** Spectate: whether the player's games show on the Spectate tab, and their Twitch account. */
export const SpectateGroup = React.memo(function SpectateGroup() {
  const [enableStreamGames, setEnableStreamGames] = useEnableStreamGames();
  const netplayDolphinOpen = useDolphinStore((store) => store.netplayOpened);
  const twitchAvailable = useTwitchLink()?.available === true;
  return (
    <SettingGroup title={Messages.spectate()}>
      <SettingToggle
        value={enableStreamGames}
        onChange={(checked) => void setEnableStreamGames(checked)}
        icon={<VisibilityOutlinedIcon />}
        label={GameSettingsMessages.enableStreamGames()}
        description={GameSettingsMessages.enableStreamGamesDescription()}
        disabled={netplayDolphinOpen}
        tooltip={netplayDolphinOpen ? GameSettingsMessages.closeDolphinToChange() : undefined}
      />
      {twitchAvailable && (
        <SettingRow icon={<LiveTvOutlinedIcon />} label={TwitchMessages.twitch()}>
          <TwitchConnection />
        </SettingRow>
      )}
    </SettingGroup>
  );
});

/** Discord: the player's Discord account, their activity there, and its two parts. */
export const DiscordGroup = React.memo(function DiscordGroup() {
  const [discordActivity, setDiscordActivity] = useDiscordActivity();
  const [showPlayers, setShowPlayers] = useDiscordShowPlayers();
  const [buttons, setButtons] = useDiscordButtons();
  const discordAvailable = useDiscordLink()?.available === true;
  return (
    <SettingGroup title={Messages.discord()}>
      {discordAvailable && (
        <SettingRow icon={<DiscordIcon />} label={Messages.discord()}>
          <DiscordConnection />
        </SettingRow>
      )}
      <SettingToggle
        value={discordActivity}
        onChange={(checked) => void setDiscordActivity(checked)}
        icon={<DiscordIcon />}
        label={Messages.discordActivity()}
        below={
          <>
            <SettingToggle
              sub={true}
              value={showPlayers}
              onChange={(checked) => void setShowPlayers(checked)}
              label={Messages.discordShowPlayers()}
              disabled={!discordActivity}
            />
            <SettingToggle
              sub={true}
              value={buttons}
              onChange={(checked) => void setButtons(checked)}
              label={Messages.discordButtons()}
              disabled={!discordActivity}
            />
          </>
        }
      />
    </SettingGroup>
  );
});
