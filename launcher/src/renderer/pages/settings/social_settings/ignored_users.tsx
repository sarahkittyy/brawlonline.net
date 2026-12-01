/**
 * Settings > Social > Ignored Users: the players the account ignores (the game's chat and the
 * launcher's, docs/design/friends.md §3), each with Unignore user. Folded by default (Sarah's
 * board, 2026-11-30); its name, the count and a chevron open it. Named by the account's list
 * (`GET /v1/me/ignores`), read when it opens and again when the list changes while open.
 */
import { countryName } from "@common/profile";
import { css } from "@emotion/react";
import ExpandMoreRoundedIcon from "@mui/icons-material/ExpandMoreRounded";
import Button from "@mui/material/Button";
import Typography from "@mui/material/Typography";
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
    <div
      css={css`
        margin: 20px 0;
      `}
      data-testid="ignored-users"
    >
      <button
        type="button"
        disabled={!canOpen}
        aria-expanded={canOpen && open}
        onClick={() => setOpen(!open)}
        data-testid="ignored-users-toggle"
        css={css`
          all: unset;
          display: flex;
          align-items: center;
          gap: 8px;
          cursor: ${canOpen ? "pointer" : "default"};
          &:hover .chevron {
            color: var(--text-primary);
          }
          &:focus-visible {
            outline: 2px solid var(--accent-primary-dark);
            outline-offset: 2px;
            border-radius: 4px;
          }
        `}
      >
        <Typography variant="subtitle1">{Messages.ignoredUsers()}</Typography>
        <span
          css={css`
            color: var(--text-secondary);
            font-size: 13px;
          `}
          data-testid="ignored-users-count"
        >
          {count}
        </span>
        {canOpen && (
          <ExpandMoreRoundedIcon
            className="chevron"
            css={css`
              font-size: 20px !important;
              color: var(--text-dim);
              transition: transform 0.15s;
              transform: ${open ? "rotate(180deg)" : "none"};
            `}
          />
        )}
      </button>
      {canOpen && open && shown.length > 0 && (
        <ul
          className={listStyles.list}
          css={css`
            width: 100%;
            box-sizing: border-box;
            margin-top: 10px !important;
            padding: 4px !important;
            border: 1px solid var(--line-soft);
            border-radius: 10px;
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
                <Button
                  size="small"
                  variant="outlined"
                  onClick={() => void setIgnored(player, false)}
                  css={css`
                    margin-left: ${player.country ? "12px" : "auto"};
                    flex: none;
                    text-transform: none;
                  `}
                >
                  {SocialMessages.unignoreUser()}
                </Button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
};
