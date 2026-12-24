import ChatBubbleOutlineRoundedIcon from "@mui/icons-material/ChatBubbleOutlineRounded";
import DeleteOutlineRoundedIcon from "@mui/icons-material/DeleteOutlineRounded";
import KeyboardArrowDownRoundedIcon from "@mui/icons-material/KeyboardArrowDownRounded";
import KeyboardArrowUpRoundedIcon from "@mui/icons-material/KeyboardArrowUpRounded";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { GlobalChatLine } from "@social/types";
import { clsx } from "clsx";
import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { MiniProfileTooltip } from "@/components/profile/mini_profile";
import { useIsAdmin } from "@/lib/hooks/use_account";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useToasts } from "@/lib/hooks/use_toasts";
import { scrollBehavior } from "@/lib/motion/animations_off";
import { useGlobalChatSeen, useGlobalUnread, useNewestGlobalId } from "@/lib/social/global_chat_seen";
import { useSocial } from "@/lib/social/use_social";
import { MainSlot } from "@/pages/home/overview/online_players/main_slot";
import onlineStyles from "@/pages/home/overview/online_players/online_players.module.css";

import { deleteWordBefore } from "./chat_dock";
import styles from "./global_chat.module.css";
import type { PlayerMenuTarget } from "./player_menu";
import { PlayerMenu } from "./player_menu";
import { SocialMessages as Messages } from "./social.messages";
import socialStyles from "./social.module.css";

/** Folded to its header, remembered on this computer (open by default). */
export const GLOBAL_CHAT_FOLDED_KEY = "GLOBAL_CHAT_FOLDED";
/** Its share of the rail's height, as the player dragged it. */
const HEIGHT_KEY = "GLOBAL_CHAT_HEIGHT";
const DEFAULT_SHARE = 0.45;
/** Longest message, in code points (the cleaner's limit). */
const MAX_INPUT = 100;
/**
 * Older lines are read once the view is two screens from their top (at least this close): they are in before scrolling
 * reaches the top, so the view doesn't stop there and jump when they come (bug report #600). A wheel scrolls the chat
 * at up to about 2000 px a second, and a page takes the server's answer and some 50 ms to draw; asked a screen ahead,
 * they came as the view reached the top, which ended the wheel's smooth scroll there (bug report #611).
 */
const LOAD_OLDER_PX = 800;
const nearTop = (el: HTMLElement) => el.scrollTop < Math.max(LOAD_OLDER_PX, 2 * el.clientHeight);
/** A view this close to the bottom follows new lines. */
const STICK_PX = 24;
/**
 * Lines drawn at the bottom, and drawn more each time the view nears the top of those drawn (before older ones are read
 * from the server): the chat keeps up to 1000 lines, and drew every one of them.
 */
export const CHAT_STEP = 60;
/**
 * WebKit (the launcher on Linux and macOS; its version in the user agent never changes) runs a wheel's smooth scroll to
 * the place it set out for, whatever the page does to the scroll meanwhile. A message that came during one left the
 * view a message short of the bottom, where it no longer followed; older lines drawn during one threw the view up by
 * their height, again and again in a tall chat (bug report #963). There, both wait until the scroll has ended.
 */
const wheelRunsOn = () => /AppleWebKit\/605\./.test(navigator.userAgent);
/** No scroll event for this long: the scroll has ended (after 120 ms one could still take the view back). */
const SCROLL_ENDED_MS = 300;
/** A turn of the wheel moves the view within this long (over half a second when the page is busy). */
const WHEEL_STARTS_MS = 1000;

/**
 * "Back to bottom" and the player's own message take the view to the bottom, and nothing but the player scrolling up
 * stops that for this long, or until the scroll has ended. A smooth scroll goes to where the bottom was at the click: a
 * message that came during one left the view a message short of the bottom, where it no longer followed, with "Back to
 * bottom" still showing; so did what was left of a scroll as the player sent a message.
 */
const TO_BOTTOM_MS = 2000;
/** A wheel or trackpad turned up by less than this is a finger resting on it. */
const WHEEL_UP_PX = 3;

/** The first line drawn: a line's key, or (when that line is gone) the first line from its time on. */
type DrawnFrom = { key: string; at: number };

/** Where the lines drawn start: `from`'s line, else the newest CHAT_STEP. */
const drawnStart = (lines: GlobalChatLine[], from: DrawnFrom | null) => {
  const newest = Math.max(0, lines.length - CHAT_STEP);
  if (!from) {
    return newest;
  }
  const at = lines.findIndex((l) => l.key === from.key);
  if (at >= 0) {
    return at;
  }
  const later = lines.findIndex((l) => l.at >= from.at);
  return later >= 0 ? later : newest;
};

/**
 * The lines to show (ignored players' left out), each the same object as at the last update while it is unchanged, and
 * the same array while none changed. The social state comes whole from the app on every change (anyone
 * coming online, a room, a queue), so every line is a new object each time; kept, an update that isn't about the chat
 * redraws no line, and older lines going in draw only themselves (bug report #611: with hundreds of lines, each
 * update took 150-250 ms and the chat stuttered as it scrolled).
 */
const useSteadyLines = (raw: GlobalChatLine[] | undefined, ignored: string[]): GlobalChatLine[] => {
  const kept = useRef<{ lines: GlobalChatLine[]; json: Map<string, [string, GlobalChatLine]> }>({
    lines: [],
    json: new Map(),
  });
  return useMemo(() => {
    const hidden = new Set(ignored);
    const before = kept.current;
    const json = new Map<string, [string, GlobalChatLine]>();
    const lines: GlobalChatLine[] = [];
    for (const l of raw ?? []) {
      if (hidden.has(l.author.uid)) {
        continue;
      }
      const text = JSON.stringify(l);
      const old = before.json.get(l.key);
      const line = old && old[0] === text ? old[1] : l;
      json.set(l.key, [text, line]);
      lines.push(line);
    }
    const same = lines.length === before.lines.length && lines.every((l, i) => l === before.lines[i]);
    kept.current = { lines: same ? before.lines : lines, json };
    return kept.current.lines;
  }, [raw, ignored]);
};

/** A line's time: the clock today, with the day before it on an older line (history goes back a week). */
export const timeOf = (at: number, now = Date.now()) => {
  const date = new Date(at);
  const time = date.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (date.toDateString() === new Date(now).toDateString()) {
    return time;
  }
  return `${date.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" })}, ${time}`;
};

/**
 * The launchers' global chat under the online list (docs/design/global-chat.md). Each line is its author's main, name
 * (hovering it shows their hover card; a click or a right click opens the player's menu, with Report message for that
 * line; so does a right click on the text) and the text, as plain text (links aren't clickable), whose hover shows
 * when it was sent. The player's own line shows at once, dimmed until the server has it. Ignored players' lines don't
 * show. On an admin
 * account a hovered line has a delete button. Scrolling up reads older lines; the view follows new lines only while
 * it is at the bottom, and "Back to bottom" shows while it isn't. The line above it drags its height; the arrow folds
 * it to its header, where lines that came meanwhile count.
 */
export const GlobalChat = React.memo(function GlobalChat() {
  const [folded, setFolded] = useLocalStorage<boolean>(GLOBAL_CHAT_FOLDED_KEY, false);
  const [share, setShare] = useLocalStorage<number>(HEIGHT_KEY, DEFAULT_SHARE);
  const unread = useGlobalUnread();
  const sectionRef = useRef<HTMLElement>(null);

  const startDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    const section = sectionRef.current;
    const rail = section?.parentElement;
    if (!section || !rail || folded) {
      return;
    }
    e.preventDefault();
    const handle = e.currentTarget;
    handle.setPointerCapture(e.pointerId);
    const startY = e.clientY;
    const startHeight = section.getBoundingClientRect().height;
    const railHeight = rail.getBoundingClientRect().height;
    const move = (ev: PointerEvent) => {
      const height = startHeight - (ev.clientY - startY);
      setShare(Math.min(0.9, Math.max(0.1, height / railHeight)));
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  };

  const heightShare = Number.isFinite(share) ? share : DEFAULT_SHARE;
  return (
    <section
      ref={sectionRef}
      className={clsx(styles.chat, folded && styles.folded)}
      style={folded ? undefined : { height: `${heightShare * 100}%` }}
      data-testid="global-chat"
    >
      {!folded && <div className={styles.resize} onPointerDown={startDrag} data-testid="global-chat-resize" />}
      <div
        className={styles.header}
        onClick={() => folded && setFolded(false)}
        role={folded ? "button" : undefined}
        data-testid="global-chat-header"
      >
        <ChatBubbleOutlineRoundedIcon className={styles.headerIcon} />
        <span className={styles.title}>{Messages.globalChat()}</span>
        {folded && unread > 0 && (
          <span className={onlineStyles.badge} data-testid="global-chat-unread">
            {unread}
          </span>
        )}
        <span className={styles.spacer} />
        <Tooltip title={folded ? Messages.globalChat() : Messages.minimize()} placement="top" disableInteractive={true}>
          <IconButton
            size="small"
            className={styles.foldButton}
            aria-label={folded ? Messages.globalChat() : Messages.minimize()}
            data-testid="global-chat-fold"
            onClick={(e) => {
              e.stopPropagation();
              setFolded(!folded);
            }}
          >
            {folded ? (
              <KeyboardArrowUpRoundedIcon fontSize="small" />
            ) : (
              <KeyboardArrowDownRoundedIcon fontSize="small" />
            )}
          </IconButton>
        </Tooltip>
      </div>
      {!folded && <ChatBody />}
    </section>
  );
});

const ChatBody = () => {
  const chat = useSocial((s) => s.state.globalChat);
  const ignored = useSocial((s) => s.state.ignored);
  const you = useSocial((s) => s.state.you);
  const online = useSocial((s) => s.state.status === "online");
  const admin = useIsAdmin();
  const { showError } = useToasts();
  const [menu, setMenu] = useState<PlayerMenuTarget | null>(null);
  const [draft, setDraft] = useState("");
  const viewRef = useRef<HTMLDivElement>(null);
  const [atBottom, setAtBottom] = useState(true);
  const stuck = useRef(true);
  /** The first line drawn and how far down the view's content it was, at the last update. */
  const firstLine = useRef<{ key: string | undefined; el: HTMLElement | null; top: number }>({
    key: undefined,
    el: null,
    top: 0,
  });
  /** The view's scroll at the last update or scroll. */
  const lastScroll = useRef(0);
  /** The end of the scroll under way (only where wheelRunsOn). */
  const scrollEnd = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  /** The last line when the wheel last turned down: a scroll that gets to it got to the bottom, whatever came since. */
  const wheelTo = useRef<HTMLElement | null>(null);
  /** Until when the view is on its way to the bottom, whatever its scroll says (TO_BOTTOM_MS); 0 when it isn't. */
  const toBottomUntil = useRef(0);
  const newest = useNewestGlobalId();

  const allLines = useSteadyLines(chat?.lines, ignored);
  // The lines drawn: the newest CHAT_STEP while the view is at the bottom; scrolled up, from the first line drawn then
  // (new lines add below it), a step further up each time the view nears the top.
  const [from, setFrom] = useState<DrawnFrom | null>(null);
  const start = drawnStart(allLines, from);
  const lines = useMemo(() => (start === 0 ? allLines : allLines.slice(start)), [allLines, start]);

  // In view: everything up to the newest line is seen.
  useEffect(() => {
    if (newest > 0) {
      useGlobalChatSeen.getState().see(newest);
    }
  }, [newest]);

  const more = chat?.more === true;
  const loadingOlder = chat?.loadingOlder === true;
  // Near the top: older lines drawn, else read from the server. A full view at the bottom only reads ahead from the
  // server: lines drawn there would go again at its next scroll (the bottom draws the newest CHAT_STEP), over and over.
  const loadOlder = useCallback(
    (atBottom: boolean) => {
      if (start > 0) {
        // During a scroll that would undo keeping the view in place, they wait for its end.
        if (!atBottom && scrollEnd.current === undefined) {
          const first = allLines[Math.max(0, start - CHAT_STEP)];
          setFrom({ key: first.key, at: first.at });
        }
      } else if (more && !loadingOlder) {
        void window.launcher.social.loadOlderGlobal();
      }
    },
    [start, allLines, more, loadingOlder],
  );

  // New lines: the view follows them at the bottom; older ones put in above keep what was in view where it was.
  useLayoutEffect(() => {
    const el = viewRef.current;
    if (!el) {
      return;
    }
    const was = firstLine.current;
    if (stuck.current) {
      // A wheel's scroll still going would take the view back: it goes to the bottom at the scroll's end.
      if (scrollEnd.current === undefined || !wheelTo.current) {
        el.scrollTop = el.scrollHeight;
      }
    } else if (was.key !== undefined && lines[0]?.key !== was.key && was.el?.isConnected) {
      // Older lines went in above. Chromium's scroll anchoring has already moved the view down by them, in step with
      // a wheel's smooth scroll still going (setting the scroll here would stop that scroll and put the view back to
      // where it was at the last scroll event, before the time these lines took to draw: bug report #611). It doesn't
      // at the very top, so there the view is moved here.
      const added = was.el.offsetTop - was.top;
      if (added > 0 && el.scrollTop - lastScroll.current < added / 2) {
        el.scrollTop += added;
      }
    }
    const first = el.firstElementChild as HTMLElement | null;
    firstLine.current = { key: lines[0]?.key, el: first, top: first?.offsetTop ?? 0 };
    lastScroll.current = el.scrollTop;
    // A view not yet full reads more.
    if (nearTop(el)) {
      loadOlder(stuck.current && el.scrollHeight > el.clientHeight);
    }
  }, [lines, loadOlder]);

  const onScrollEnd = () => {
    scrollEnd.current = undefined;
    wheelTo.current = null;
    toBottomUntil.current = 0;
    const el = viewRef.current;
    if (el && stuck.current) {
      el.scrollTop = el.scrollHeight;
    } else if (el && nearTop(el)) {
      loadOlder(false);
    }
  };
  const scrollEnded = useRef(onScrollEnd);
  scrollEnded.current = onScrollEnd;
  useEffect(() => () => clearTimeout(scrollEnd.current), []);

  const scrolling = (endsIn: number) => {
    clearTimeout(scrollEnd.current);
    scrollEnd.current = setTimeout(() => scrollEnded.current(), endsIn);
  };

  /** The player takes hold of the view: it is no longer on its way to the bottom. */
  const playerScrolls = () => {
    toBottomUntil.current = 0;
  };

  const onWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    const down = e.deltaY > 0;
    if (e.deltaY < -WHEEL_UP_PX) {
      playerScrolls();
    }
    // Down at the very bottom, nothing moves.
    if (wheelRunsOn() && !(down && el.scrollHeight - el.scrollTop - el.clientHeight < 1)) {
      wheelTo.current = down ? (el.lastElementChild as HTMLElement | null) : null;
      scrolling(WHEEL_STARTS_MS);
    }
  };

  const onScroll = (e: React.UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    const goingDown = performance.now() < toBottomUntil.current;
    if (wheelRunsOn() || goingDown) {
      scrolling(SCROLL_ENDED_MS);
    }
    const viewEnd = el.scrollTop + el.clientHeight;
    const to = wheelTo.current?.isConnected ? wheelTo.current : null;
    const there =
      el.scrollHeight - viewEnd <= STICK_PX ||
      (to !== null && to.offsetTop - el.offsetTop + to.offsetHeight - viewEnd <= STICK_PX);
    stuck.current = there || goingDown;
    setAtBottom(stuck.current);
    // Back at the bottom, only the newest lines stay drawn; scrolled up, the first line drawn stays where it is.
    if (there) {
      setFrom(null);
    } else if (from === null && lines.length > 0) {
      setFrom({ key: lines[0].key, at: lines[0].at });
    }
    lastScroll.current = el.scrollTop;
    if (nearTop(el)) {
      loadOlder(there);
    }
  };

  const followFromNow = () => {
    stuck.current = true;
    setAtBottom(true);
    toBottomUntil.current = performance.now() + TO_BOTTOM_MS;
  };

  const toBottom = () => {
    const el = viewRef.current;
    followFromNow();
    if (el?.scrollTo) {
      el.scrollTo({ top: el.scrollHeight, behavior: scrollBehavior() });
    } else if (el) {
      el.scrollTop = el.scrollHeight;
    }
  };

  const send = async () => {
    const text = draft.trim();
    if (!text || !online) {
      return;
    }
    setDraft("");
    // The player's own line: the view goes to it.
    followFromNow();
    const result = await window.launcher.social.sendGlobal(text);
    if (!result.ok) {
      showError(result.message);
    }
  };

  // The same functions on every draw, so a line's row redraws only when the line changed.
  const showErrorNow = useRef(showError);
  showErrorNow.current = showError;
  const onRemove = useCallback(async (line: GlobalChatLine) => {
    const result = await window.launcher.social.deleteGlobal(line.id);
    if (!result.ok) {
      showErrorNow.current(result.message);
    }
  }, []);

  const onMenu = useCallback(
    (line: GlobalChatLine, e: React.MouseEvent) => {
      e.preventDefault();
      if (line.author.uid !== you) {
        const report = () => window.launcher.social.reportGlobal(line.id);
        setMenu({ player: line.author, x: e.clientX, y: e.clientY, ...(!line.pending && { report }) });
      }
    },
    [you],
  );

  return (
    <>
      <div className={styles.viewWrap}>
        <div
          className={styles.lines}
          ref={viewRef}
          onWheel={onWheel}
          onPointerDown={playerScrolls}
          onKeyDown={playerScrolls}
          onScroll={onScroll}
          data-testid="global-chat-lines"
        >
          {lines.map((line) => (
            <ChatLineRow
              key={line.key}
              line={line}
              own={line.author.uid === you}
              admin={admin}
              onMenu={onMenu}
              onRemove={onRemove}
            />
          ))}
        </div>
        {!atBottom && (
          <button type="button" className={styles.toBottom} onClick={toBottom} data-testid="global-chat-to-bottom">
            <KeyboardArrowDownRoundedIcon style={{ fontSize: 16 }} />
            {Messages.backToBottom()}
          </button>
        )}
      </div>
      <div className={clsx(socialStyles.inputRow, styles.inputRow)}>
        <input
          className={socialStyles.input}
          value={draft}
          maxLength={MAX_INPUT * 2}
          placeholder={Messages.typeMessage()}
          disabled={!online}
          spellCheck={true}
          data-testid="global-chat-input"
          onChange={(e) => setDraft(Array.from(e.target.value).slice(0, MAX_INPUT).join(""))}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void send();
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
      <PlayerMenu target={menu} onClose={() => setMenu(null)} />
    </>
  );
};

/** The hover's time, worked out as it shows: a row isn't drawn again when the day changes. */
const LineTime = ({ at }: { at: number }) => <>{timeOf(at)}</>;

/**
 * One line: its author's main and name (hover card; a click or a right click opens the player's menu, as does a right
 * click on the text) and the text, whose hover shows when it was sent. Drawn again only when its line changed.
 */
const ChatLineRow = React.memo(function ChatLineRow({
  line,
  own,
  admin,
  onMenu,
  onRemove,
}: {
  line: GlobalChatLine;
  own: boolean;
  admin: boolean;
  onMenu: (line: GlobalChatLine, e: React.MouseEvent) => void;
  onRemove: (line: GlobalChatLine) => void;
}) {
  return (
    <div className={clsx(styles.line, line.pending && styles.pending)} data-testid="global-chat-line">
      <MiniProfileTooltip uid={line.author.uid}>
        <button
          type="button"
          className={clsx(styles.author, own && styles.own)}
          onClick={(e) => onMenu(line, e)}
          onContextMenu={(e) => onMenu(line, e)}
          data-testid="global-chat-author"
        >
          <MainSlot main={line.author.main} icon={line.author.mainIcon} iconLabel={line.author.mainIconLabel} />
          <span className={styles.name}>{line.author.displayName}</span>
        </button>
      </MiniProfileTooltip>
      <Tooltip
        title={<LineTime at={line.at} />}
        placement="top-start"
        enterDelay={300}
        enterNextDelay={300}
        disableInteractive={true}
      >
        <span className={styles.text} onContextMenu={(e) => onMenu(line, e)} data-testid="global-chat-text">
          {line.text}
        </span>
      </Tooltip>
      {admin && !line.pending && (
        <Tooltip title={Messages.deleteMessage()} placement="top" disableInteractive={true}>
          <IconButton
            size="small"
            className={styles.delete}
            aria-label={Messages.deleteMessage()}
            data-testid="global-chat-delete"
            onClick={() => void onRemove(line)}
          >
            <DeleteOutlineRoundedIcon style={{ fontSize: 16 }} />
          </IconButton>
        </Tooltip>
      )}
    </div>
  );
});
