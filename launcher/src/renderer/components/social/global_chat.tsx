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
import { WithRulesetLinks } from "@/components/ruleset_link/ruleset_link";
import { CONTROLLER_SCROLL } from "@/lib/controller/controller_nav";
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
import { LostLineWatch } from "./lost_line_watch";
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
 * New lines wait for a wheel's scroll no longer than this after its last turn (one still going then only puts the view
 * back for a moment). In a busy chat no scroll seemed to end: each new line's own scroll events put the end off again,
 * so the view stayed where it was with line after line going in below it (board card 2498).
 */
const WHEEL_RUNS_MS = 500;

/**
 * Only the player moving the view up ends its following of new lines, for this long after they last did. Any scroll that
 * left the bottom ended it before, and views move by themselves: a smooth scroll ends where the bottom was when it set
 * out, macOS bounces at the end of a list and finishes a trackpad's scroll by itself. Each could leave the view a
 * message short of the bottom, following no more, with "Back to bottom" showing again (board cards 2465, 2498).
 */
const PLAYER_SCROLLS_MS = 1000;
/** A wheel or trackpad turned up by less than this in all is a finger resting on it. */
const WHEEL_UP_PX = 12;
/**
 * A trackpad's swipe glides on after the fingers left it, still turning the wheel up, less and less. What is left of it
 * after a click on "Back to bottom" isn't the player scrolling up again: it undid the click (board card 2498). Turns
 * this close together, no GLIDE_SPAN_MS of them much more than the least before it, are still that glide, for GLIDE_MS
 * at most (not turn by turn: the page gets them in uneven lumps, 2 px, then 10, then 3). The view
 * is held still under it: it slid up off the line the player had just sent, which was back only when the glide was over
 * (board card 2673).
 */
const GLIDE_GAP_MS = 150;
const GLIDE_SPAN_MS = 100;
const GLIDE_MS = 2500;
/** Keys that scroll a list up. */
const UP_KEYS = new Set(["PageUp", "Home", "ArrowUp", " "]);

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
 * line; so does a right click on the text) and the text, as plain text (links aren't clickable, but a ruleset's shows
 * as its name and opens it on the Rulesets page), whose hover shows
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
  /** When the wheel last turned (only where wheelRunsOn). */
  const wheelAt = useRef(0);
  /** Until when a scroll up is the player's (PLAYER_SCROLLS_MS; Infinity while they press in the chat). */
  const playerUntil = useRef(0);
  /** How far the wheel has turned up, and when it last did. */
  const wheelUp = useRef({ px: 0, at: 0 });
  /** The wheel's turns up in the last GLIDE_SPAN_MS. */
  const turnsUp = useRef<{ px: number; at: number }[]>([]);
  /** What is left of a swipe up from before the view was sent to the bottom: its least span, and when it is over. */
  const glide = useRef({ least: 0, until: 0 });
  /** The end of holding the view still under that swipe (holdStill). */
  const heldUntil = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const newest = useNewestGlobalId();

  const allLines = useSteadyLines(chat?.lines, ignored);
  // The lines drawn: the newest CHAT_STEP while the view is at the bottom; scrolled up, from the first line drawn then
  // (new lines add below it), a step further up each time the view nears the top.
  const [from, setFrom] = useState<DrawnFrom | null>(null);
  const start = drawnStart(allLines, from);
  const lines = useMemo(() => (start === 0 ? allLines : allLines.slice(start)), [allLines, start]);

  const [watch] = useState(
    () =>
      new LostLineWatch(
        () => viewRef.current,
        () => stuck.current,
      ),
  );
  useEffect(() => {
    watch.opened();
    return () => watch.closed();
  }, [watch]);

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
      const wheelRuns = wheelTo.current !== null && performance.now() - wheelAt.current < WHEEL_RUNS_MS;
      if (scrollEnd.current === undefined || !wheelRuns) {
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
    watch.drew(lines);
    const first = el.firstElementChild as HTMLElement | null;
    firstLine.current = { key: lines[0]?.key, el: first, top: first?.offsetTop ?? 0 };
    lastScroll.current = el.scrollTop;
    // A view not yet full reads more.
    if (nearTop(el)) {
      loadOlder(stuck.current && el.scrollHeight > el.clientHeight);
    }
  }, [lines, loadOlder, watch]);

  const onScrollEnd = () => {
    scrollEnd.current = undefined;
    wheelTo.current = null;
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

  /** The player may move the view up from now on. */
  const playerScrolls = useCallback((ms = PLAYER_SCROLLS_MS) => {
    playerUntil.current = Math.max(playerUntil.current, performance.now() + ms);
  }, []);

  // A press (the scrollbar, a selection dragged up) lasts until it is let go, wherever that is; the keys scroll the
  // list last clicked without it having the focus; the controller's stick says so itself (controller_nav.ts).
  useEffect(() => {
    const el = viewRef.current;
    const letGo = () => {
      if (playerUntil.current === Infinity) {
        playerUntil.current = performance.now() + PLAYER_SCROLLS_MS;
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (UP_KEYS.has(e.key) && !(e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement)) {
        playerScrolls();
      }
    };
    const onStick = () => playerScrolls();
    window.addEventListener("pointerup", letGo);
    window.addEventListener("pointercancel", letGo);
    window.addEventListener("keydown", onKey, true);
    el?.addEventListener(CONTROLLER_SCROLL, onStick);
    return () => {
      window.removeEventListener("pointerup", letGo);
      window.removeEventListener("pointercancel", letGo);
      window.removeEventListener("keydown", onKey, true);
      el?.removeEventListener(CONTROLLER_SCROLL, onStick);
    };
  }, [playerScrolls]);

  const letScroll = useCallback(() => {
    if (heldUntil.current === undefined) {
      return;
    }
    clearTimeout(heldUntil.current);
    heldUntil.current = undefined;
    const el = viewRef.current;
    if (el) {
      el.style.overflowY = "";
      if (stuck.current) {
        el.scrollTop = el.scrollHeight;
      }
    }
  }, []);
  useEffect(() => () => clearTimeout(heldUntil.current), []);

  /** No wheel moves the view until the swipe's turns stop coming; the page still does (new lines, a smooth scroll). */
  const holdStill = () => {
    clearTimeout(heldUntil.current);
    heldUntil.current = setTimeout(letScroll, GLIDE_GAP_MS);
    if (viewRef.current) {
      viewRef.current.style.overflowY = "hidden";
    }
  };

  const onWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    const down = e.deltaY > 0;
    watch.note(`wheel ${Math.round(e.deltaY)}`);
    if (down) {
      wheelUp.current.px = 0;
      letScroll();
    } else if (e.deltaY < 0) {
      const now = performance.now();
      const since = now - wheelUp.current.at;
      const left = glide.current;
      const turn = -e.deltaY;
      turnsUp.current = [...turnsUp.current.filter((t) => now - t.at < GLIDE_SPAN_MS), { px: turn, at: now }];
      const span = turnsUp.current.reduce((px, t) => px + t.px, 0);
      if (now < left.until && since < GLIDE_GAP_MS && span <= 2 * left.least + WHEEL_UP_PX) {
        left.least = Math.min(left.least, span);
        wheelUp.current.at = now;
        holdStill();
        return;
      } else {
        left.until = 0;
        letScroll();
        wheelUp.current = { px: (since < PLAYER_SCROLLS_MS ? wheelUp.current.px : 0) + turn, at: now };
        if (wheelUp.current.px >= WHEEL_UP_PX) {
          playerScrolls();
        }
      }
    }
    // Down at the bottom, nothing moves but what new lines move.
    if (wheelRunsOn() && !(down && (stuck.current || el.scrollHeight - el.scrollTop - el.clientHeight < 1))) {
      wheelTo.current = down ? (el.lastElementChild as HTMLElement | null) : null;
      wheelAt.current = performance.now();
      scrolling(WHEEL_STARTS_MS);
    }
  };

  const onScroll = (e: React.UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    const viewEnd = el.scrollTop + el.clientHeight;
    const to = wheelTo.current?.isConnected ? wheelTo.current : null;
    const there =
      el.scrollHeight - viewEnd <= STICK_PX ||
      (to !== null && to.offsetTop - el.offsetTop + to.offsetHeight - viewEnd <= STICK_PX);
    const movedUp = el.scrollTop < lastScroll.current;
    stuck.current = there || (stuck.current && !(movedUp && performance.now() < playerUntil.current));
    setAtBottom(stuck.current);
    // Off the bottom by itself: it goes back there once the scroll has ended.
    if (wheelRunsOn() || (stuck.current && !there)) {
      scrolling(SCROLL_ENDED_MS);
    }
    // Back at the bottom, only the newest lines stay drawn; scrolled up, the first line drawn stays where it is.
    if (there) {
      setFrom(null);
    } else if (!stuck.current && from === null && lines.length > 0) {
      setFrom({ key: lines[0].key, at: lines[0].at });
    }
    lastScroll.current = el.scrollTop;
    watch.scrolled();
    if (nearTop(el)) {
      loadOlder(there);
    }
  };

  const followFromNow = () => {
    stuck.current = true;
    setAtBottom(true);
    playerUntil.current = 0;
    wheelUp.current.px = 0;
    glide.current = { least: Infinity, until: performance.now() + GLIDE_MS };
    // Nor does it wait for a wheel's scroll still going.
    wheelTo.current = null;
    if (performance.now() - wheelUp.current.at < GLIDE_GAP_MS) {
      holdStill();
    }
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
          onPointerDown={() => {
            letScroll();
            playerScrolls(Infinity);
          }}
          onFocus={() => playerScrolls()}
          onScroll={onScroll}
          data-following={atBottom}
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
          <WithRulesetLinks text={line.text} />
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
