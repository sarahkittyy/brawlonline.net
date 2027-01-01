import type { BracketSet } from "@accounts/tournament_types";
import ChatBubbleOutlineRoundedIcon from "@mui/icons-material/ChatBubbleOutlineRounded";
import Button from "@mui/material/Button";

import { SocialMessages } from "@/components/social/social.messages";
import { chatKey, openSetChat, setChat, unreadOf, useTournamentChat } from "@/lib/tournaments/chat";

import type { EventContext } from "./shared";
import styles from "./tournaments.module.css";

/** The lines of a set's chat that wait for the viewer. */
const useSetUnread = (code: string, event: number, set: number) =>
  useTournamentChat((s) => unreadOf(s, chatKey(code, setChat(event, set))));

/**
 * A set's chat, opened from its panel: its players and the tournament's staff (tournaments.md §17). Once both sides
 * are known: before that there is nobody to talk to.
 */
export const SetChatButton = ({ ctx, set }: { ctx: EventContext; set: BracketSet }) => {
  const { tournament, event, uid } = ctx;
  const unread = useSetUnread(tournament.code, event.event, set.id);
  const mine = event.you?.entry != null && set.entries.includes(event.you.entry);
  if (!uid || !(mine || ctx.canModerate) || set.entries.some((id) => id == null)) {
    return null;
  }
  return (
    <Button
      size="small"
      color="inherit"
      variant="outlined"
      className={styles.plainButton}
      startIcon={<ChatBubbleOutlineRoundedIcon />}
      data-testid="set-chat"
      onClick={() => openSetChat(tournament.code, event.event, set.id)}
    >
      {SocialMessages.globalChat()}
      {unread > 0 && <span className={styles.badge}>{unread}</span>}
    </Button>
  );
};

/** On a set in the bracket: how many lines of its chat wait for the viewer. */
export const SetChatCount = ({ ctx, set }: { ctx: EventContext; set: BracketSet }) => {
  const unread = useSetUnread(ctx.tournament.code, ctx.event.event, set.id);
  return unread > 0 ? (
    <span className={styles.chatCount} data-testid={`set-chat-count-${set.id}`}>
      {unread}
    </span>
  ) : null;
};
