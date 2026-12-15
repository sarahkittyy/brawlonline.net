import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import LockOutlinedIcon from "@mui/icons-material/LockOutlined";
import RemoveRoundedIcon from "@mui/icons-material/RemoveRounded";
import Tooltip from "@mui/material/Tooltip";
import type { ChatLine, Conversation, SocialPlayer } from "@social/types";
import { clsx } from "clsx";
import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { CharacterIcon } from "@/components/profile/character_icon";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useFriendRelation } from "@/lib/social/use_friends";
import { findPlayer, frontTab, isOnline, useSocial } from "@/lib/social/use_social";

import { FriendsIcon } from "./friend_icons";
import { FriendPill } from "./friend_pill";
import { InviteButton, PlayerName } from "./invite_button";
import { MessagesButton, MessagesWindow } from "./messages_list";
import type { PlayerMenuTarget } from "./player_menu";
import { PlayerMenu } from "./player_menu";
import { SocialMessages as Messages } from "./social.messages";
import styles from "./social.module.css";

const WINDOW_WIDTH = 300;
const EDGE = 8;
/** Longest message, in code points (the cleaner's limit; the bytes limit is checked when sent). */
const MAX_INPUT = 100;
/** Older lines are read from disk once the view is this close to their top. */
const LOAD_OLDER_PX = 200;
/** A view this close to the bottom follows new lines. */
const STICK_PX = 24;

/**
 * Report message for a DM name or line (Sarah's board, 2026-12-04): reports the player's lines among `lines` (up to
 * the right-clicked one), undefined when they sent none there.
 */
function dmReport(uid: string, lines: ChatLine[] | undefined) {
  const theirs = (lines ?? []).filter((l) => !l.own);
  return theirs.length > 0 ? () => window.electron.social.reportDm(uid, theirs) : undefined;
}

/**
 * The bar along the bottom of the window: the messages button pinned first (its list of every
 * conversation opens over the page like a chat window, messages_list.tsx), then one tab per
 * conversation, from the left, shrinking to fit. A tab's header opens and closes its chat window, which draws over the page above it. Where
 * windows overlap, the last one opened, clicked or whose tab was hovered is on top, so running the
 * mouse along the tabs shows each chat in turn.
 */
export const ChatDock = React.memo(function ChatDock() {
  const tabs = useSocial((s) => s.tabs);
  const state = useSocial((s) => s.state);
  const dockRef = useRef<HTMLDivElement>(null);
  const slotRefs = useRef(new Map<string, HTMLDivElement>());
  const [lefts, setLefts] = useState<Record<string, number>>({});
  const [menu, setMenu] = useState<PlayerMenuTarget | null>(null);
  const [listOpen, setListOpen] = useState(false);
  const front = frontTab(tabs);
  const closeList = useCallback(() => setListOpen(false), []);

  // A window starts at its tab's left edge, kept inside the launcher's window.
  useLayoutEffect(() => {
    const measure = () => {
      const width = dockRef.current?.clientWidth ?? 0;
      const next: Record<string, number> = {};
      for (const [uid, el] of slotRefs.current) {
        next[uid] = Math.max(EDGE, Math.min(el.offsetLeft, width - WINDOW_WIDTH - EDGE));
      }
      setLefts((prev) => (JSON.stringify(prev) === JSON.stringify(next) ? prev : next));
    };
    measure();
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, [tabs]);

  return (
    <div className={styles.dock} ref={dockRef} data-testid="chat-dock">
      {tabs.map((tab) => {
        const player = findPlayer(state, tab.uid) ?? tab.player;
        if (!tab.open || !player) {
          return null;
        }
        return (
          <ChatWindow
            // A different account's conversation with the same player has its own history.
            key={`${state.you ?? ""}:${tab.uid}`}
            player={player}
            conversation={state.conversations[tab.uid]}
            online={isOnline(state, tab.uid)}
            ignored={state.ignored.includes(tab.uid)}
            left={lefts[tab.uid] ?? EDGE}
            z={tab.z}
            front={tab.uid === front}
            onMenu={setMenu}
          />
        );
      })}
      {listOpen && (
        <MessagesWindow
          // Over the chat windows.
          z={tabs.reduce((m, t) => Math.max(m, t.z), 0) + 1}
          onClose={closeList}
          onMenu={(t) => setMenu({ ...t, report: dmReport(t.player.uid, state.conversations[t.player.uid]?.lines) })}
        />
      )}
      <MessagesButton open={listOpen} onClick={() => setListOpen((o) => !o)} />
      <div className={clsx(styles.tabs, styles.afterMessages)}>
        {tabs.map((tab) => {
          const player = findPlayer(state, tab.uid) ?? tab.player;
          if (!player) {
            return null;
          }
          return (
            <TabHeader
              key={tab.uid}
              ref={(el) => {
                if (el) {
                  slotRefs.current.set(tab.uid, el);
                } else {
                  slotRefs.current.delete(tab.uid);
                }
              }}
              player={player}
              open={tab.open}
              online={isOnline(state, tab.uid)}
              unread={(state.conversations[tab.uid]?.unread ?? 0) > 0 && !state.ignored.includes(tab.uid)}
              onMenu={(t) => setMenu({ ...t, report: dmReport(tab.uid, state.conversations[tab.uid]?.lines) })}
            />
          );
        })}
      </div>
      <PlayerMenu target={menu} onClose={() => setMenu(null)} showMessage={false} />
    </div>
  );
});

const TabHeader = React.forwardRef<
  HTMLDivElement,
  {
    player: SocialPlayer;
    open: boolean;
    online: boolean;
    unread: boolean;
    onMenu: (t: PlayerMenuTarget) => void;
  }
>(function TabHeader({ player, open, online, unread, onMenu }, ref) {
  const clickTab = useSocial((s) => s.clickTab);
  const raiseTab = useSocial((s) => s.raiseTab);
  const closeTab = useSocial((s) => s.closeTab);
  const friend = useFriendRelation(player.uid) === "friends";
  // Hovering brought the window up, so the click that usually follows doesn't minimize it.
  const raisedByHover = useRef(false);
  return (
    <div
      ref={ref}
      role="button"
      tabIndex={0}
      className={clsx(styles.tab, open && styles.open, unread && !open && styles.unread)}
      data-testid={`chat-tab-${player.uid}`}
      onMouseEnter={() => {
        if (open && frontTab(useSocial.getState().tabs) !== player.uid) {
          raiseTab(player.uid);
          raisedByHover.current = true;
        }
      }}
      onMouseLeave={() => {
        raisedByHover.current = false;
      }}
      onClick={() => {
        if (raisedByHover.current) {
          raisedByHover.current = false;
          focusChatInput(player.uid);
        } else {
          clickTab(player.uid);
        }
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          clickTab(player.uid);
        }
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu({ player, x: e.clientX, y: e.clientY });
      }}
    >
      <span className={online ? styles.onlineDot : styles.offlineDot} />
      <span className={styles.tabName}>
        <PlayerName player={player} showFlag={true} badgePlace="chat" />
      </span>
      {friend && (
        <span className={styles.tabFriend} title={Messages.friend()} data-testid={`chat-tab-friend-${player.uid}`}>
          <FriendsIcon style={{ fontSize: 14 }} />
        </span>
      )}
      <span className={styles.tabInvite}>
        <InviteButton player={player} />
      </span>
      <button
        type="button"
        className={styles.iconButton}
        aria-label={Messages.closeChat()}
        onClick={(e) => {
          e.stopPropagation();
          closeTab(player.uid);
        }}
      >
        <CloseRoundedIcon style={{ fontSize: 15 }} />
      </button>
    </div>
  );
});

/** Puts the keyboard in a player's message box, if the chat window is open. */
function focusChatInput(uid: string) {
  document.querySelector<HTMLInputElement>(`[data-testid="chat-window-${uid}"] input`)?.focus();
}

/**
 * Whether a window coming to the front should take the keyboard: not from a text field on the page
 * (typing there carries on), but from another chat's message box, so typing follows the window in
 * front.
 */
function takesTyping(): boolean {
  const el = document.activeElement;
  if (!(el instanceof HTMLElement)) {
    return true;
  }
  if (el.classList.contains(styles.input)) {
    return true;
  }
  return !(el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el.isContentEditable);
}

/** Deletes the word before the caret (Ctrl+W, as in a terminal). */
export function deleteWordBefore(text: string, caret: number): { text: string; caret: number } {
  let i = caret;
  while (i > 0 && text[i - 1] === " ") {
    i--;
  }
  while (i > 0 && text[i - 1] !== " ") {
    i--;
  }
  return { text: text.slice(0, i) + text.slice(caret), caret: i };
}

/** A web address in a message: http(s)://, www. or discord.gg/, up to the next space. */
const LINK_RE = /(?:https?:\/\/|www\.|discord\.gg\/)[^\s<>"]+/gi;

export type ChatSegment = { text: string; url?: string };

/**
 * A message cut into plain text and links. A link drops the punctuation a sentence puts after it
 * ("see discord.gg/abc." links discord.gg/abc), and a closing bracket it has no opening one for.
 * Only http and https addresses are links; a bare www. or discord.gg/ one opens as https.
 */
export function chatSegments(text: string): ChatSegment[] {
  const out: ChatSegment[] = [];
  let at = 0;
  for (const m of text.matchAll(LINK_RE)) {
    const start = m.index ?? 0;
    // Only at a word's start (not the "www." in "awww.").
    if (start > 0 && /[\p{L}\p{N}_.]/u.test(text[start - 1])) {
      continue;
    }
    let link = m[0];
    for (;;) {
      const trimmed = link.replace(/[.,!?;:'*~]+$/, "");
      const unopened = /\)$/.test(trimmed) && !trimmed.includes("(") ? trimmed.slice(0, -1) : trimmed;
      if (unopened === link) {
        break;
      }
      link = unopened;
    }
    const href = /^https?:\/\//i.test(link) ? link : `https://${link}`;
    let url: URL | null = null;
    try {
      url = new URL(href);
    } catch {
      url = null;
    }
    if (!url || (url.protocol !== "http:" && url.protocol !== "https:") || !url.hostname.includes(".")) {
      continue;
    }
    if (start > at) {
      out.push({ text: text.slice(at, start) });
    }
    out.push({ text: link, url: url.href });
    at = start + link.length;
  }
  if (at < text.length || out.length === 0) {
    out.push({ text: text.slice(at) });
  }
  return out;
}

const ChatLineText = ({ text }: { text: string }) => (
  <>
    {chatSegments(text).map((s, i) =>
      s.url ? (
        <a
          key={i}
          className={styles.link}
          href={s.url}
          onClick={(e) => {
            e.preventDefault();
            // A drag that selected text across the link isn't a click on it.
            if (!window.getSelection()?.isCollapsed) {
              return;
            }
            window.electron.shell.openExternal(s.url!).catch(() => undefined);
          }}
        >
          {s.text}
        </a>
      ) : (
        <React.Fragment key={i}>{s.text}</React.Fragment>
      ),
    )}
  </>
);

/**
 * A chat window's lines: the conversation's history on disk (docs/social-protocol.md §8), read a page
 * at a time as the view nears the top, then this session's lines. A page read in keeps the view where
 * it was, and lines the session drops (it keeps the latest 200) stay in the window.
 */
function useHistory(uid: string, live: ChatLine[] | undefined, viewRef: React.RefObject<HTMLDivElement>) {
  const [older, setOlder] = useState<ChatLine[]>([]);
  /** undefined: nothing read yet; null: the history's start was reached. */
  const cursor = useRef<string | null | undefined>(undefined);
  const loading = useRef(false);
  const alive = useRef(true);
  /** The view's distance from its bottom before a page went in above it. */
  const anchor = useRef<number | null>(null);
  const prevLive = useRef<ChatLine[]>([]);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const loadOlder = useCallback(async () => {
    const history = window.electron.social.history;
    if (loading.current || cursor.current === null || !history) {
      return;
    }
    loading.current = true;
    try {
      const page = await history(uid, cursor.current ?? null);
      if (!alive.current) {
        return;
      }
      cursor.current = page.before;
      if (page.lines.length > 0) {
        const el = viewRef.current;
        anchor.current = el ? el.scrollHeight - el.scrollTop : null;
        setOlder((o) => {
          const have = new Set(o.map((l) => l.id));
          return [...page.lines.filter((l) => !have.has(l.id)), ...o];
        });
      }
    } catch {
      cursor.current = null;
    } finally {
      loading.current = false;
    }
  }, [uid, viewRef]);

  // The newest page when the window opens.
  useEffect(() => {
    void loadOlder();
  }, [loadOlder]);

  // Lines the session drops from its front go on after the history's (they come next in order).
  useEffect(() => {
    const now = live ?? [];
    const keep = new Set(now.map((l) => l.id));
    const dropped = prevLive.current.filter((l) => !keep.has(l.id));
    prevLive.current = now;
    if (dropped.length > 0) {
      setOlder((o) => {
        const have = new Set(o.map((l) => l.id));
        return [...o, ...dropped.filter((l) => !have.has(l.id))];
      });
    }
  }, [live]);

  // After a page went in: back where the view was, and another page while the window isn't full.
  useLayoutEffect(() => {
    const el = viewRef.current;
    if (!el) {
      return;
    }
    if (anchor.current !== null) {
      el.scrollTop = el.scrollHeight - anchor.current;
      anchor.current = null;
    }
    if (el.scrollTop < LOAD_OLDER_PX && cursor.current) {
      void loadOlder();
    }
  }, [older, loadOlder, viewRef]);

  const all = useMemo(() => {
    const now = live ?? [];
    const liveIds = new Set(now.map((l) => l.id));
    return [...older.filter((l) => !liveIds.has(l.id)), ...now];
  }, [older, live]);

  const onScroll = useCallback(
    (e: React.UIEvent<HTMLDivElement>) => {
      const el = e.currentTarget;
      el.dataset.stuck = el.scrollHeight - el.scrollTop - el.clientHeight <= STICK_PX ? "1" : "0";
      if (el.scrollTop < LOAD_OLDER_PX) {
        void loadOlder();
      }
    },
    [loadOlder],
  );

  return { all, onScroll };
}

const ChatWindowImpl = ({
  player,
  conversation,
  online,
  ignored,
  left,
  z,
  front,
  onMenu,
}: {
  player: SocialPlayer;
  conversation?: Conversation;
  online: boolean;
  ignored: boolean;
  left: number;
  z: number;
  front: boolean;
  /** A right click on one of the player's lines: the menu, with Report message for it. */
  onMenu: (t: PlayerMenuTarget) => void;
}) => {
  const { showError } = useToasts();
  const [draft, setDraft] = useState("");
  const [sending, setSending] = useState(false);
  const [revealed, setRevealed] = useState<Set<string>>(new Set());
  const inputRef = useRef<HTMLInputElement>(null);
  const linesRef = useRef<HTMLDivElement>(null);
  const live = conversation?.lines;
  const unread = conversation?.unread ?? 0;
  const lines = useHistory(player.uid, live, linesRef);

  // Typing goes to the window in front (see takesTyping); a click inside the window leaves the
  // focus where the click put it (e.g. selecting text).
  const raisedByPointer = useRef(false);
  useEffect(() => {
    if (front && !raisedByPointer.current && takesTyping()) {
      inputRef.current?.focus();
    }
    raisedByPointer.current = false;
  }, [front]);

  // Newest at the bottom, scrolled to: unless the player scrolled up to read, a line of theirs
  // brings them back.
  const newest = live?.[live.length - 1];
  useLayoutEffect(() => {
    const el = linesRef.current;
    if (el && (newest?.own || el.dataset.stuck !== "0")) {
      el.scrollTop = el.scrollHeight;
    }
  }, [newest?.id, newest?.own]);

  // Read while open and the launcher has focus.
  useEffect(() => {
    const read = () => {
      if (unread > 0 && document.hasFocus()) {
        void window.electron.social.markRead(player.uid);
      }
    };
    read();
    window.addEventListener("focus", read);
    return () => window.removeEventListener("focus", read);
  }, [player.uid, unread]);

  // A right click on one of their lines: the menu, reporting their lines up to it.
  const lineMenu = (line: ChatLine) => (e: React.MouseEvent) => {
    e.preventDefault();
    const upTo = lines.all.slice(0, lines.all.indexOf(line) + 1);
    onMenu({ player, x: e.clientX, y: e.clientY, report: dmReport(player.uid, upTo) });
  };

  const send = async () => {
    const text = draft.trim();
    if (!text || sending) {
      return;
    }
    setSending(true);
    try {
      const result = await window.electron.social.sendMessage(player.uid, text);
      if (result.ok) {
        setDraft("");
      } else {
        showError(result.message);
      }
    } finally {
      setSending(false);
      // Stays in the box for the next message.
      requestAnimationFrame(() => inputRef.current?.focus());
    }
  };

  return (
    <div
      className={styles.window}
      style={{ left, zIndex: z }}
      data-testid={`chat-window-${player.uid}`}
      onMouseDownCapture={() => {
        if (!front) {
          raisedByPointer.current = true;
          useSocial.getState().raiseTab(player.uid);
        }
      }}
    >
      <div className={styles.windowTitle}>
        <Tooltip title={Messages.e2e()} placement="top" disableInteractive={true}>
          <span className={styles.lock}>
            <LockOutlinedIcon style={{ fontSize: 14 }} />
          </span>
        </Tooltip>
        <PlayerName
          player={player}
          profileLink={true}
          showFlag={true}
          titleMenu={true}
          titleReport={dmReport(player.uid, lines.all)}
          badgePlace="chat"
        />
        {(player.main || player.mainIcon) && (
          <span className={styles.titleMain}>
            <CharacterIcon
              character={player.main ?? ""}
              icon={player.mainIcon}
              iconLabel={player.mainIconLabel}
              size={18}
            />
          </span>
        )}
        <FriendPill player={player} />
        <Tooltip title={Messages.minimize()} placement="top" disableInteractive={true}>
          <button
            type="button"
            className={styles.iconButton}
            aria-label={Messages.minimize()}
            onClick={() => useSocial.getState().toggleTab(player.uid)}
          >
            <RemoveRoundedIcon style={{ fontSize: 16 }} />
          </button>
        </Tooltip>
      </div>
      <div className={styles.lines} ref={linesRef} onScroll={lines.onScroll}>
        {lines.all.map((line) => {
          if (!line.own && ignored && !revealed.has(line.id)) {
            return (
              <Tooltip key={line.id} title={Messages.showMessage()} placement="right" disableInteractive={true}>
                <button
                  type="button"
                  className={styles.spoiler}
                  onClick={() => setRevealed((r) => new Set(r).add(line.id))}
                  onContextMenu={lineMenu(line)}
                >
                  {line.text}
                </button>
              </Tooltip>
            );
          }
          return (
            <div
              key={line.id}
              className={clsx(styles.line, line.own ? styles.mine : styles.theirs)}
              onContextMenu={line.own ? undefined : lineMenu(line)}
            >
              <ChatLineText text={line.text} />
            </div>
          );
        })}
        {ignored && <div className={styles.notice}>{Messages.ignoredNotice()}</div>}
        {!online && <div className={styles.notice}>{Messages.offlineNotice()}</div>}
      </div>
      <div className={styles.inputRow}>
        <input
          ref={inputRef}
          className={styles.input}
          value={draft}
          maxLength={MAX_INPUT * 2}
          placeholder={Messages.typeMessage()}
          disabled={!online}
          spellCheck={true}
          onChange={(e) => setDraft(Array.from(e.target.value).slice(0, MAX_INPUT).join(""))}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void send();
            } else if (e.key === "Escape") {
              e.preventDefault();
              useSocial.getState().toggleTab(player.uid);
            } else if ((e.key === "w" || e.key === "W") && e.ctrlKey && !e.altKey && !e.shiftKey) {
              e.preventDefault();
              const el = e.currentTarget;
              const caret = el.selectionStart ?? draft.length;
              const next = deleteWordBefore(draft, caret);
              setDraft(next.text);
              requestAnimationFrame(() => el.setSelectionRange(next.caret, next.caret));
            }
          }}
        />
      </div>
    </div>
  );
};

// Drawn again only when its own props change: the dock draws on every change of the social state (every player who
// comes or goes), and each open window would go through every line of its conversation again.
const ChatWindow = React.memo(ChatWindowImpl);
