/**
 * Settings > Social > Ignored Users: the players the account ignores (the game's chat and the
 * launcher's, docs/design/friends.md §3), each with Unignore user. Folded by default (Sarah's
 * board, 2026-11-30); the count and its chevron open it. Named by the account's list
 * (`GET /v1/me/ignores`), read when it opens and again when the list changes while open.
 */
import { countryName } from "@common/profile";
import { css } from "@emotion/react";
import BlockOutlinedIcon from "@mui/icons-material/BlockOutlined";
import ExpandMoreRoundedIcon from "@mui/icons-material/ExpandMoreRounded";
import type { SocialPlayer } from "@social/types";
import { useEffect, useState } from "react";

import { Flag } from "@/components/flag/flag";
import { PlayerName } from "@/components/social/invite_button";
import { SocialMessages } from "@/components/social/social.messages";
import { useAccount } from "@/lib/hooks/use_account";
import { useSocial } from "@/lib/social/use_social";
import { useSocialActions } from "@/lib/social/use_social_actions";
import { MainSlot } from "@/pages/home/overview/online_players/main_slot";
import listStyles from "@/pages/home/overview/online_players/online_players.module.css";

import { SettingButton, SettingRow } from "../settings_kit";
import { SocialSettingsMessages as Messages } from "./social_settings.messages";

export const IgnoredUsers = () => {
  const loggedIn = useAccount((s) => s.user != null && s.userData?.playKey != null);
  const ignored = useSocial((s) => s.state.ignored);
  const { setIgnored } = useSocialActions();
  const [open, setOpen] = useState(false);
  const [players, setPlayers] = useState<SocialPlayer[] | null>(null);

  useEffect(() => {
    if (!open || !loggedIn) {
      return;
    }
    let alive = true;
    window.electron.social
      .ignoredPlayers()
      .then((list) => alive && setPlayers(list))
      .catch(() => alive && setPlayers((p) => p ?? []));
    return () => {
      alive = false;
    };
  }, [open, loggedIn, ignored]);

  if (!loggedIn) {
    return null;
  }
  const count = ignored.length;
  const canOpen = count > 0;
  // Unignored here: gone at once (the list is read again with the account's answer).
  const shown = (players ?? []).filter((p) => ignored.includes(p.uid));
  return (
    <SettingRow
      testId="ignored-users"
      icon={<BlockOutlinedIcon />}
      label={Messages.ignoredUsers()}
      below={
        canOpen && open && shown.length > 0 ? (
          <ul
            className={listStyles.list}
            css={css`
              box-sizing: border-box;
              padding: 4px 6px 4px 22px !important;
              max-height: 360px;
              overflow-y: auto;
            `}
            data-testid="ignored-users-list"
          >
            {shown.map((player) => (
              <li key={player.uid}>
                <div className={listStyles.row} style={{ cursor: "default" }} data-testid={`ignored-${player.uid}`}>
                  <MainSlot main={player.main} icon={player.mainIcon} iconLabel={player.mainIconLabel} />
                  <PlayerName player={player} badgePlace="online" />
                  {player.country && (
                    <span className={listStyles.flag}>
                      <Flag code={player.country} height={12} title={countryName(player.country)} />
                    </span>
                  )}
                  <SettingButton
                    onClick={() => void setIgnored(player, false)}
                    style={{ marginLeft: player.country ? 12 : "auto" }}
                  >
                    {SocialMessages.unignoreUser()}
                  </SettingButton>
                </div>
              </li>
            ))}
          </ul>
        ) : undefined
      }
    >
      <SettingButton
        kind="quiet"
        disabled={!canOpen}
        aria-expanded={canOpen && open}
        aria-label={Messages.ignoredUsers()}
        onClick={() => setOpen(!open)}
        data-testid="ignored-users-toggle"
      >
        <span data-testid="ignored-users-count">{count}</span>
        {canOpen && (
          <ExpandMoreRoundedIcon
            css={css`
              font-size: 20px !important;
              transition: transform 0.15s;
              transform: ${open ? "rotate(180deg)" : "none"};
            `}
          />
        )}
      </SettingButton>
    </SettingRow>
  );
};
