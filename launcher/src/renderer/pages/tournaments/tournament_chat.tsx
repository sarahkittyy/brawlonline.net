import type { TournamentChatLine } from "@accounts/tournament_types";
import AlternateEmailRoundedIcon from "@mui/icons-material/AlternateEmailRounded";
import ChatBubbleOutlineRoundedIcon from "@mui/icons-material/ChatBubbleOutlineRounded";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import DeleteOutlineRoundedIcon from "@mui/icons-material/DeleteOutlineRounded";
import EmojiEventsRoundedIcon from "@mui/icons-material/EmojiEventsRounded";
import PushPinOutlinedIcon from "@mui/icons-material/PushPinOutlined";
import PushPinRoundedIcon from "@mui/icons-material/PushPinRounded";
import RemoveRoundedIcon from "@mui/icons-material/RemoveRounded";
import TagRoundedIcon from "@mui/icons-material/TagRounded";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { create } from "zustand";

import social from "@/components/social/social.module.css";
import { useAccount } from "@/lib/hooks/use_account";
import type { HomeTab, TournamentChatTab } from "@/lib/tournaments/chat";
import {
  chatTabs,
  clearChats,
  closeChat,
  homeTabs,
  markRead,
  pinLine,
  refreshUnread,
  removeLine,
  sayInChat,
  seePage,
  seeTournament,
  toggleChat,
  unreadOf,
  useTournamentChat,
} from "@/lib/tournaments/chat";
import { setPlayers } from "@/lib/tournaments/play";
import { useTournaments } from "@/lib/tournaments/use_tournaments";

import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

const WINDOW_WIDTH = 300;
const EDGE = 8;
/** The server's limits, in code points: the room's lines, and a thread's or a set's. */
const ROOM_TEXT = 100;
const LONG_TEXT = 300;

/** Where each tournament chat window starts: its tab's left edge (measured by the tabs, read by the window). */
const useLefts = create<Record<string, number>>(() => ({}));

/**
 * Where an open window stands: at its tab, but beside an open set's panel rather than over it: a set's chat is
 * opened from there, and Play is in it.
 */
function useWindowLeft(key: string, window_: React.RefObject<HTMLElement | null>): number {
  const tab = useLefts((s) => s[key]) ?? EDGE;
  const [limit, setLimit] = useState(Infinity);
  // (A set's panel opens and closes with the address.)
  const location = useLocation();
  useLayoutEffect(() => {
    const measure = () => {
      const panel = document.querySelector("[data-testid=set-panel]")?.getBoundingClientRect();
      const dock = window_.current?.offsetParent?.getBoundingClientRect();
      // (In a narrow launcher they do not fit beside each other: as far to the left as it goes.)
      setLimit(panel && dock ? Math.max(EDGE, panel.left - dock.left - WINDOW_WIDTH - EDGE) : Infinity);
    };
    measure();
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, [location, window_]);
  return Math.min(tab, limit);
}

/**
 * What waits for the player, read once they are logged in and have a tournament, and then when the server says that
 * something came (mounted once, with the chat bar's tabs).
 */
function useTournamentUnread() {
  const uid = useAccount((s) => (s.user && s.userData?.playKey ? s.user.uid : undefined));
  const mine = useTournaments((s) => (s.list?.mine.length ?? 0) > 0);
  const onPage = useTournamentChat((s) => s.page != null);
  useEffect(() => clearChats(), [uid]);
  useEffect(() => {
    if (!uid || (!mine && !onPage)) {
      return;
    }
    void refreshUnread();
  }, [uid, mine, onPage]);
  useEffect(() => {
    window.addEventListener("focus", seePage);
    return () => window.removeEventListener("focus", seePage);
  }, []);
}

/**
 * The tournaments' tabs at the left of the chat bar (docs/design/tournaments-ui.md §2). On a tournament's page, its
 * chats: its room, a `#`; the thread with the staff, an `@` in the accent named "Ask TOs" (tournaments.md decision
 * 24); a set's, a speech bubble and who plays in it. On the other pages, a tab for each tournament where something
 * waits for the player, with its name; a click opens it. Each is as wide as its name and its count of lines not read
 * yet. Rendered inside the chat dock's row of tabs.
 */
export const TournamentChatTabs = ({ onMeasured }: { onMeasured: () => void }) => {
  useTournamentUnread();
  const tabs = useTournamentChat(chatTabsOf);
  const open = useTournamentChat((s) => s.open);
  const elsewhere = useTournamentChat(homeTabsOf);
  // (A string, so the tabs draw again only when a count changes.)
  const counts = useTournamentChat((s) =>
    chatTabs(s)
      .map((t) => unreadOf(s, t.key))
      .join(","),
  );
  const unread = counts === "" ? [] : counts.split(",").map(Number);
  const refs = useRef(new Map<string, HTMLDivElement>());
  useLayoutEffect(() => {
    const measure = () => {
      const lefts: Record<string, number> = {};
      for (const [key, el] of refs.current) {
        const width = el.parentElement?.parentElement?.clientWidth ?? 0;
        lefts[key] = Math.max(EDGE, Math.min(el.offsetLeft, width - WINDOW_WIDTH - EDGE));
      }
      useLefts.setState(lefts, true);
      onMeasured();
    };
    measure();
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tabs.map((t) => t.key).join(","), elsewhere.length, counts]);
  return (
    <>
      {elsewhere.map((tab) => (
        <ElsewhereTab key={tab.code} tab={tab} />
      ))}
      {tabs.map((tab, i) => {
        const isOpen = open === tab.key;
        const count = isOpen ? 0 : unread[i] ?? 0;
        return (
          <div
            key={tab.key}
            ref={(el) => {
              if (el) {
                refs.current.set(tab.key, el);
              } else {
                refs.current.delete(tab.key);
              }
            }}
            role="button"
            tabIndex={0}
            className={clsx(social.tab, styles.chatTab, isOpen && social.open, count > 0 && social.unread)}
            data-testid={`tournament-chat-tab-${testName(tab)}`}
            onClick={() => void toggleChat(tab)}
            onKeyDown={(e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                void toggleChat(tab);
              }
            }}
          >
            <ChatGlyph tab={tab} />
            <span className={styles.chatTabName}>
              <TabTitle tab={tab} />
            </span>
            {count > 0 && (
              <span className={styles.chatCount} data-testid={`tournament-chat-count-${testName(tab)}`}>
                {count}
              </span>
            )}
            {!tab.pinned && <CloseButton onClose={() => closeChat(tab)} />}
          </div>
        );
      })}
    </>
  );
};

/** A tournament whose page does not show, with how much in it waits for the player. */
const ElsewhereTab = ({ tab }: { tab: HomeTab }) => {
  const navigate = useNavigate();
  const go = () => {
    seeTournament(tab.code);
    navigate(`/main/tournaments/${tab.code}${tab.event != null ? `?event=${tab.event}` : ""}`);
  };
  return (
    <div
      role="button"
      tabIndex={0}
      className={clsx(social.tab, styles.chatTab, social.unread)}
      data-testid={`tournament-tab-elsewhere-${tab.code}`}
      onClick={go}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          go();
        }
      }}
    >
      <EmojiEventsRoundedIcon className={styles.roomGlyph} />
      <span className={styles.chatTabName}>{tab.name}</span>
      <span className={styles.chatCount} data-testid={`tournament-count-elsewhere-${tab.code}`}>
        {tab.count}
      </span>
      <CloseButton onClose={() => seeTournament(tab.code)} />
    </div>
  );
};

const CloseButton = ({ onClose }: { onClose: () => void }) => (
  <button
    type="button"
    className={social.iconButton}
    aria-label={Messages.close()}
    onClick={(e) => {
      e.stopPropagation();
      onClose();
    }}
  >
    <CloseRoundedIcon style={{ fontSize: 15 }} />
  </button>
);

// A stable list while nothing about the tabs changed (zustand compares by reference).
function stable<T>(of: (state: ReturnType<typeof useTournamentChat.getState>) => T) {
  let last: T | undefined;
  return (state: ReturnType<typeof useTournamentChat.getState>): T => {
    const next = of(state);
    if (last === undefined || JSON.stringify(next) !== JSON.stringify(last)) {
      last = next;
    }
    return last;
  };
}
const chatTabsOf = stable(chatTabs);
const homeTabsOf = stable(homeTabs);

const testName = (tab: TournamentChatTab) => tab.thread ?? tab.chat.replace("/", "-");

/** Who else is in a chat, by name: a set's players without the viewer. Empty while the tournament is not read. */
function useSetNames(tab: TournamentChatTab): string[] {
  const uid = useTournamentChat((s) => s.page?.uid);
  const event = useTournaments((s) => s.reads[tab.code]?.view?.events.find((e) => e.event === tab.set?.event));
  const set = event?.bracket?.sets.find((s) => s.id === tab.set?.set);
  if (!event || !set) {
    return [];
  }
  const members = event.entries.flatMap((e) => e.members);
  const uids = setPlayers(event, set) ?? [];
  return uids.filter((id) => id !== uid).map((id) => members.find((m) => m.uid === id)?.displayName ?? "");
}

/** The player's own thread is "Ask TOs"; one the staff opened is its player's name; a set's is who plays in it. */
function useTabTitle(tab: TournamentChatTab): string {
  const names = useSetNames(tab);
  const uid = useTournamentChat((s) => s.page?.uid);
  if (tab.set != null) {
    return names.join(", ");
  }
  return tab.thread != null && tab.thread === uid ? Messages.staffChat() : tab.title;
}

const TabTitle = ({ tab }: { tab: TournamentChatTab }) => <>{useTabTitle(tab)}</>;

const ChatGlyph = ({ tab }: { tab: TournamentChatTab }) =>
  tab.set != null ? (
    <ChatBubbleOutlineRoundedIcon className={styles.roomGlyph} />
  ) : tab.thread == null ? (
    <TagRoundedIcon className={styles.roomGlyph} />
  ) : (
    <Tooltip title={Messages.staffChat()} placement="top" disableInteractive={true}>
      <AlternateEmailRoundedIcon className={styles.staffAt} aria-label={Messages.staffChat()} />
    </Tooltip>
  );

/** The open tournament chat window, one at a time, over the page like the DMs' (rendered in the chat dock). */
export const TournamentChatWindows = () => {
  const tabs = useTournamentChat(chatTabsOf);
  const open = useTournamentChat((s) => s.open);
  const tab = tabs.find((t) => t.key === open);
  return tab ? <ChatWindow key={tab.key} tab={tab} /> : null;
};

const ChatWindow = ({ tab }: { tab: TournamentChatTab }) => {
  const windowRef = useRef<HTMLDivElement>(null);
  const left = useWindowLeft(tab.key, windowRef);
  const page = useTournamentChat((s) => s.page);
  const lines = useTournamentChat((s) => s.lines[tab.key]);
  const room = tab.thread == null && tab.set == null;
  const title = useTabTitle(tab);
  const pins = useTournamentChat((s) => (room ? s.pins[tab.code] : undefined));
  const loadError = useTournamentChat((s) => s.errors[tab.key]);
  // The last line read when the window opened: it starts at the first one after it.
  const openedAt = useTournamentChat((s) => s.openedAt);
  const [draft, setDraft] = useState("");
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | undefined>();
  const linesRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const placed = useRef(false);
  const limit = room ? ROOM_TEXT : LONG_TEXT;
  const canWrite = page?.uid != null && (!room || page.canPost);
  const firstUnread = (lines ?? []).find((l) => l.id > openedAt && l.from.uid !== page?.uid && openedAt > 0)?.id;
  const count = lines?.length ?? 0;

  useLayoutEffect(() => {
    const el = linesRef.current;
    if (!el || count === 0) {
      return;
    }
    if (!placed.current) {
      // The first time its lines are there: the first one not read at the top, or the newest at the bottom.
      placed.current = true;
      const mark = el.querySelector<HTMLElement>("[data-first-unread]");
      el.scrollTop = mark ? Math.max(0, mark.offsetTop - el.offsetTop - 4) : el.scrollHeight;
      return;
    }
    // A new line while reading the end: stay at the end.
    if (el.scrollHeight - el.scrollTop - el.clientHeight < 80) {
      el.scrollTop = el.scrollHeight;
    }
  }, [count]);
  useLayoutEffect(() => inputRef.current?.focus(), []);
  // Looked at: read, while the launcher has the focus.
  useEffect(() => {
    const read = () => document.hasFocus() && markRead(tab);
    read();
    window.addEventListener("focus", read);
    return () => window.removeEventListener("focus", read);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tab.key, count]);

  const send = async () => {
    const text = draft.trim();
    if (!text || sending) {
      return;
    }
    setSending(true);
    const failed = await sayInChat(tab, text);
    setSending(false);
    setError(failed);
    if (!failed) {
      setDraft("");
      const el = linesRef.current;
      if (el) {
        requestAnimationFrame(() => (el.scrollTop = el.scrollHeight));
      }
    }
    requestAnimationFrame(() => inputRef.current?.focus());
  };
  const pinnedIds = new Set((pins ?? []).map((l) => l.id));
  // The staff look after the room and the sets' chats: they take a line down, and pin one of the room's. A thread's
  // lines stay.
  const moderates = (page?.staff ?? false) && tab.thread == null;

  return (
    <div
      ref={windowRef}
      className={clsx(social.window, styles.chatWindow)}
      style={{ left, zIndex: 5 }}
      data-testid={`tournament-chat-${testName(tab)}`}
    >
      <div className={social.windowTitle}>
        <ChatGlyph tab={tab} />
        <span className={styles.chatTitle}>{title}</span>
        <Tooltip title={Messages.minimize()} placement="top" disableInteractive={true}>
          <button
            type="button"
            className={social.iconButton}
            aria-label={Messages.minimize()}
            onClick={() => void toggleChat(tab, false)}
          >
            <RemoveRoundedIcon style={{ fontSize: 16 }} />
          </button>
        </Tooltip>
      </div>
      {pins && pins.length > 0 && (
        <div className={styles.pins}>
          {pins.map((line) => (
            <ChatLine key={line.id} tab={tab} line={line} pinned={true} moderates={moderates} onError={setError} />
          ))}
        </div>
      )}
      <div className={clsx(social.lines, styles.groupLines)} ref={linesRef}>
        {/* A player's own thread starts by saying what it is for; it scrolls away with the lines. */}
        {tab.thread != null && tab.thread === page?.uid && (
          <div className={styles.chatIntro} data-testid="ask-tos-intro">
            {Messages.askTosIntro()}
          </div>
        )}
        {(lines ?? []).map((line) => (
          <React.Fragment key={line.id}>
            {line.id === firstUnread && <div className={styles.unreadMark} data-first-unread="" />}
            <ChatLine tab={tab} line={line} pinned={pinnedIds.has(line.id)} moderates={moderates} onError={setError} />
          </React.Fragment>
        ))}
        {(error ?? loadError) && <div className={social.notice}>{error ?? loadError}</div>}
      </div>
      {/* (Someone who may only read the room has no box to write in.) */}
      {canWrite && (
        <div className={social.inputRow}>
          <input
            ref={inputRef}
            className={social.input}
            value={draft}
            // Whom it goes to, so that no two boxes on the screen look the same.
            placeholder={tab.thread != null && tab.thread === page?.uid ? title : Messages.messageTo(title)}
            spellCheck={true}
            onChange={(e) => setDraft(Array.from(e.target.value).slice(0, limit).join(""))}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.nativeEvent.isComposing) {
                e.preventDefault();
                void send();
              } else if (e.key === "Escape") {
                e.preventDefault();
                void toggleChat(tab, false);
              }
            }}
          />
        </div>
      )}
    </div>
  );
};

/** A line of a group chat: who said it (the staff's names in their level's colour), then the words. */
const ChatLine = ({
  tab,
  line,
  pinned,
  moderates,
  onError,
}: {
  tab: TournamentChatTab;
  line: TournamentChatLine;
  pinned: boolean;
  /** The viewer is on the staff and this is not a thread: Delete (a line that should not be there), and in the
   * tournament's room Pin. */
  moderates: boolean;
  onError: (message: string | undefined) => void;
}) => (
  <div className={styles.groupLine} data-pinned={pinned ? "" : undefined}>
    <span className={styles.lineBody}>
      <span className={styles.lineAuthor} data-role={line.from.role ?? undefined}>
        {line.from.displayName}
      </span>
      <span className={styles.lineText}>{line.text}</span>
    </span>
    {moderates && (
      <span className={styles.lineTools}>
        {tab.set == null && (
          <button
            type="button"
            className={social.iconButton}
            aria-label="pin"
            onClick={() => void pinLine(tab, line.id, !pinned).then(onError)}
          >
            {pinned ? (
              <PushPinRoundedIcon style={{ fontSize: 14 }} />
            ) : (
              <PushPinOutlinedIcon style={{ fontSize: 14 }} />
            )}
          </button>
        )}
        <Tooltip title={Messages.delete()} placement="top" disableInteractive={true}>
          <button
            type="button"
            className={social.iconButton}
            aria-label={Messages.delete()}
            onClick={() => void removeLine(tab, line.id).then(onError)}
          >
            <DeleteOutlineRoundedIcon style={{ fontSize: 14 }} />
          </button>
        </Tooltip>
      </span>
    )}
  </div>
);
