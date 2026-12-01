import ChatBubbleOutlineRoundedIcon from "@mui/icons-material/ChatBubbleOutlineRounded";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import RemoveRoundedIcon from "@mui/icons-material/RemoveRounded";
import ReplyRoundedIcon from "@mui/icons-material/ReplyRounded";
import SearchRoundedIcon from "@mui/icons-material/SearchRounded";
import Tooltip from "@mui/material/Tooltip";
import type { ConversationSummary } from "@social/types";
import { clsx } from "clsx";
import { formatDistanceStrict } from "date-fns";
import { useEffect, useMemo, useRef, useState } from "react";

import { useFriendUids } from "@/lib/social/use_friends";
import { useSocial } from "@/lib/social/use_social";
import { shortEnLocale } from "@/lib/time";
import { MainSlot } from "@/pages/home/overview/online_players/main_slot";
import listStyles from "@/pages/home/overview/online_players/online_players.module.css";

import { PlayerName } from "./invite_button";
import type { PlayerMenuTarget } from "./player_menu";
import { SocialMessages as Messages } from "./social.messages";
import styles from "./social.module.css";

/** How often the times ("2 mins") are worked out again while the list is open. */
const TICK_MS = 30_000;
/** The list is read again this long after the conversations last changed (a burst of lines reads once). */
const REREAD_MS = 300;

/** The chat bar's own first tab (docs/social-protocol.md §1): the messages list, with the unread count on its corner. */
export const MessagesButton = ({ open, onClick }: { open: boolean; onClick: () => void }) => {
  const unread = useSocial((s) =>
    Object.entries(s.state.conversations).reduce(
      (n, [uid, c]) => (s.state.ignored.includes(uid) ? n : n + c.unread),
      0,
    ),
  );
  return (
    <Tooltip title={Messages.messages()} placement="top" disableInteractive={true}>
      <button
        type="button"
        className={clsx(styles.messagesButton, open && styles.open)}
        aria-label={Messages.messages()}
        aria-expanded={open}
        data-testid="chat-messages-button"
        data-messages-button=""
        onClick={onClick}
      >
        <ChatBubbleOutlineRoundedIcon style={{ fontSize: 17 }} />
        {unread > 0 && (
          <span className={clsx(listStyles.badge, styles.messagesUnread)} data-testid="chat-messages-unread">
            {unread}
          </span>
        )}
      </button>
    </Tooltip>
  );
};

/** Every conversation, the newest first, read again when a line comes or goes. */
function useConversations(): ConversationSummary[] | null {
  const you = useSocial((s) => s.state.you);
  const conversations = useSocial((s) => s.state.conversations);
  const [list, setList] = useState<ConversationSummary[] | null>(null);
  useEffect(() => {
    let alive = true;
    const t = setTimeout(
      () => {
        window.electron.social
          .conversations()
          .then((c) => alive && setList(c))
          .catch(() => alive && setList((l) => l ?? []));
      },
      list === null ? 0 : REREAD_MS,
    );
    return () => {
      alive = false;
      clearTimeout(t);
    };
    // The list itself isn't a reason to read again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [you, conversations]);
  return list;
}

const matches = (c: ConversationSummary, needle: string) =>
  needle === "" ||
  c.player.displayName.toLowerCase().includes(needle) ||
  c.player.connectCode.toLowerCase().includes(needle);

/**
 * The messages list over the page, where a chat window opens (docs/social-protocol.md §1): each
 * conversation kept on disk with the player's main, name and code, the newest line (the player's own
 * after a reply arrow; an ignored player's as a dark box), how long ago, and the unread count. A
 * click opens that chat and closes the list; a right click opens the player's menu.
 */
export const MessagesWindow = ({
  z,
  onClose,
  onMenu,
}: {
  z: number;
  onClose: () => void;
  onMenu: (t: PlayerMenuTarget) => void;
}) => {
  const list = useConversations();
  const online = useSocial((s) => s.state.online);
  const ignored = useSocial((s) => s.state.ignored);
  const unreadOf = useSocial((s) => s.state.conversations);
  const openTab = useSocial((s) => s.openTab);
  const friendUids = useFriendUids();
  const [searching, setSearching] = useState(false);
  const [query, setQuery] = useState("");
  const [now, setNow] = useState(() => Date.now());
  const inputRef = useRef<HTMLInputElement>(null);
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), TICK_MS);
    return () => clearInterval(t);
  }, []);

  // Esc closes the search first, then the list.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || !rootRef.current) {
        return;
      }
      // Not while typing elsewhere (a chat window's box closes its own window).
      const at = document.activeElement;
      if (at && at !== document.body && !rootRef.current.contains(at) && !at.closest("[data-messages-button]")) {
        return;
      }
      if (searching) {
        setSearching(false);
        setQuery("");
      } else {
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [searching, onClose]);

  const needle = query.trim().toLowerCase();
  const shown = useMemo(() => (list ?? []).filter((c) => matches(c, needle)), [list, needle]);
  const onlineUids = useMemo(() => new Set(online.map((p) => p.uid)), [online]);

  const pick = (c: ConversationSummary) => {
    onClose();
    openTab(c.player.uid, true, c.player);
  };

  return (
    <div
      ref={rootRef}
      className={clsx(styles.window, styles.messagesWindow)}
      style={{ zIndex: z }}
      data-testid="chat-messages-window"
    >
      <div className={styles.windowTitle}>
        {searching ? (
          <input
            ref={inputRef}
            className={styles.messagesSearch}
            value={query}
            placeholder={Messages.searchMessages()}
            aria-label={Messages.searchMessages()}
            spellCheck={false}
            data-testid="chat-messages-search"
            onChange={(e) => setQuery(e.target.value)}
          />
        ) : (
          <span className={styles.messagesIcon}>
            <ChatBubbleOutlineRoundedIcon style={{ fontSize: 16 }} />
          </span>
        )}
        <Tooltip
          title={searching ? Messages.closeSearch() : Messages.searchMessages()}
          placement="top"
          disableInteractive={true}
        >
          <button
            type="button"
            className={styles.iconButton}
            aria-label={searching ? Messages.closeSearch() : Messages.searchMessages()}
            onClick={() => {
              if (searching) {
                setSearching(false);
                setQuery("");
              } else {
                setSearching(true);
                requestAnimationFrame(() => inputRef.current?.focus());
              }
            }}
          >
            {searching ? <CloseRoundedIcon style={{ fontSize: 16 }} /> : <SearchRoundedIcon style={{ fontSize: 16 }} />}
          </button>
        </Tooltip>
        <Tooltip title={Messages.minimize()} placement="top" disableInteractive={true}>
          <button type="button" className={styles.iconButton} aria-label={Messages.minimize()} onClick={onClose}>
            <RemoveRoundedIcon style={{ fontSize: 16 }} />
          </button>
        </Tooltip>
      </div>
      <ul className={clsx(listStyles.list, styles.messagesList)} data-testid="chat-messages-list">
        {shown.map((c) => {
          const uid = c.player.uid;
          const isIgnored = ignored.includes(uid);
          const unread = isIgnored ? 0 : unreadOf[uid]?.unread ?? 0;
          return (
            <li key={uid}>
              <div
                role="button"
                tabIndex={0}
                className={clsx(listStyles.row, styles.messagesRow, isIgnored && listStyles.ignored)}
                data-testid={`chat-messages-row-${uid}`}
                onClick={() => pick(c)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    pick(c);
                  }
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  onMenu({ player: c.player, x: e.clientX, y: e.clientY });
                }}
              >
                <span className={styles.messagesMain}>
                  <MainSlot
                    main={c.player.main}
                    icon={c.player.mainIcon}
                    iconLabel={c.player.mainIconLabel}
                    friend={friendUids.has(uid)}
                  />
                  {onlineUids.has(uid) && <span className={styles.messagesOnline} />}
                </span>
                <div className={styles.messagesText}>
                  <div className={styles.messagesTop}>
                    <span className={clsx(styles.messagesName, unread > 0 && styles.messagesBold)}>
                      <PlayerName player={c.player} badgePlace="chat" />
                    </span>
                    <span className={styles.messagesAgo}>
                      {formatDistanceStrict(new Date(Math.min(c.last.at, now)), new Date(now), {
                        locale: shortEnLocale as any,
                      })}
                    </span>
                  </div>
                  <div className={styles.messagesBottom}>
                    <div className={styles.messagesLast}>
                      {isIgnored && !c.last.own ? (
                        <span className={styles.messagesHidden} />
                      ) : (
                        <>
                          {c.last.own && <ReplyRoundedIcon className={styles.messagesReply} />}
                          <span className={clsx(unread > 0 && styles.messagesUnreadText)}>{c.last.text}</span>
                        </>
                      )}
                    </div>
                    {unread > 0 && <span className={listStyles.badge}>{unread}</span>}
                  </div>
                </div>
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  );
};
