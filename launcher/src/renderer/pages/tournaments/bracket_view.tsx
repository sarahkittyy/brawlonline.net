import type { BracketSet } from "@accounts/tournament_types";
import MyLocationRoundedIcon from "@mui/icons-material/MyLocationRounded";
import VisibilityOutlinedIcon from "@mui/icons-material/VisibilityOutlined";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { LiveGameEntry } from "@spectate/types";
import { clsx } from "clsx";
import React, { useEffect, useMemo, useRef, useState } from "react";

import type { Block, PlacedSet } from "@/lib/tournaments/bracket_layout";
import { layoutBracket, setLetter } from "@/lib/tournaments/bracket_layout";
import { playerRun } from "@/lib/tournaments/find_player";

import { SetChatCount } from "./set_chat";
import type { EventContext } from "./shared";
import {
  EntryLabel,
  previewContext,
  roundTitle,
  setLook,
  setScore,
  SetStateIcon,
  sideForfeited,
  sourceLabel,
} from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

const ROW_H = 24;
const CARD_H = ROW_H * 2 + 2;
const SLOT_H = CARD_H + 14;
const COL_GAP = 34;
const HEAD_H = 36;
const BLOCK_GAP = 26;
/** What a panel over the bracket's right side covers (the set panel's width). */
const PANEL_W = 372;

/**
 * An event's bracket (docs/design/tournaments-ui.md §4): rounds are columns, the winners' bracket over the losers',
 * the grand final at the right of the winners'. A set opens its panel; hovering a side lights that entry's sets; the
 * player's own sets are outlined; the page scrolls both ways and drags. A player looked up (`follow`) has their way
 * through it lit, the rest dimmed, and the set they are in, or were last in, brought into view.
 */
export const BracketView = ({
  ctx: given,
  live,
  onWatch,
  preview,
  follow = null,
}: {
  ctx: EventContext;
  /** The sets whose game is on the Spectate list, by set id. */
  live: Map<number, LiveGameEntry>;
  onWatch: (game: LiveGameEntry) => void;
  /** Before the start: the bracket as it would be (the view's `preview`), drawn the same; its sets open nothing. */
  preview?: BracketSet[];
  /** The entry of the player looked up. */
  follow?: number | null;
}) => {
  const ctx = useMemo(() => (preview ? previewContext(given) : given), [given, preview]);
  const { event } = ctx;
  const sets = useMemo(() => preview ?? event.bracket?.sets ?? [], [preview, event.bracket]);
  // The structure never changes once an event has started: lay it out once per set count.
  const shape = sets.map((s) => `${s.id}:${s.side}:${s.round}`).join(",");
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const layout = useMemo(() => layoutBracket(sets), [shape]);
  const byId = useMemo(() => new Map(sets.map((s) => [s.id, s])), [sets]);
  const [lit, setLit] = useState<number | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const drag = useDragPan(scrollRef);
  const doubles = event.settings.players === 2;
  const cardW = doubles ? 252 : 200;
  const colW = cardW + COL_GAP;
  const double = event.settings.format.type === "double-elimination";
  const mine = event.you?.entry ?? null;
  const next = event.you?.next?.id ?? event.you?.set?.id ?? null;

  const width = Math.max(layout.winners.columns.length, layout.losers.columns.length) * colW - COL_GAP;
  const winnersH = HEAD_H + layout.winners.rows * SLOT_H;
  const losersH = layout.losers.rows > 0 ? HEAD_H + layout.losers.rows * SLOT_H : 0;

  const findMe = () => {
    const el = scrollRef.current?.querySelector<HTMLElement>(`[data-set-id="${next}"]`);
    el?.scrollIntoView({ block: "center", inline: "center", behavior: "smooth" });
  };

  // Once for each player looked up: what happens in the bracket later does not move it under the viewer.
  useEffect(() => {
    const el = scrollRef.current;
    const entry = follow != null ? event.entries.find((e) => e.id === follow) : undefined;
    if (!el || !entry) {
      return;
    }
    const run = playerRun(event, entry);
    const set = run.now ?? run.played[0] ?? sets.find((s) => s.entries.includes(entry.id));
    const card = set && el.querySelector<HTMLElement>(`[data-set-id="${set.id}"]`);
    if (card) {
      const box = el.getBoundingClientRect();
      const at = card.getBoundingClientRect();
      // In the middle of what the panel leaves, or its own left edge where that is too narrow.
      const room = Math.max(box.width - PANEL_W, at.width + 16);
      el.scrollTo?.({
        left: el.scrollLeft + at.left - box.left - (room - at.width) / 2,
        top: el.scrollTop + at.top - box.top - (box.height - at.height) / 2,
        behavior: window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth",
      });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [follow]);

  const renderBlock = (block: Block, top: number) => {
    const placed = new Map(block.sets.map((p) => [p.set.id, p]));
    const at = (p: PlacedSet) => ({ x: p.column * colW, y: HEAD_H + p.row * SLOT_H });
    return (
      <div className={styles.block} style={{ top, height: HEAD_H + block.rows * SLOT_H, width }}>
        {block.columns.map((column) => (
          <div key={column.index} className={styles.roundHead} style={{ left: column.index * colW, width: cardW }}>
            <span className={styles.roundName}>{roundTitle(column, double)}</span>
            <span className={styles.roundBestOf}>{Messages.bestOf(column.bestOf)}</span>
          </div>
        ))}
        <svg className={styles.links} width={width} height={HEAD_H + block.rows * SLOT_H} aria-hidden={true}>
          {layout.links.map(([from, to]) => {
            const a = placed.get(from);
            const b = placed.get(to);
            if (!a || !b) {
              return null;
            }
            const p = at(a);
            const q = at(b);
            const x1 = p.x + cardW;
            const y1 = p.y + CARD_H / 2;
            const y2 = q.y + CARD_H / 2;
            const mid = q.x - COL_GAP / 2;
            const onWay = follow != null && [from, to].every((id) => byId.get(id)?.entries.includes(follow) === true);
            return (
              <path key={`${from}-${to}`} d={`M${x1} ${y1} H${mid} V${y2} H${q.x}`} data-way={onWay ? "" : undefined} />
            );
          })}
        </svg>
        {block.sets.map((p) => {
          const { x, y } = at(p);
          const set = byId.get(p.set.id) ?? p.set;
          return (
            <SetCard
              key={set.id}
              ctx={ctx}
              set={set}
              style={{ left: x, top: y, width: cardW }}
              lit={lit}
              onLit={setLit}
              mine={mine != null && set.entries.includes(mine)}
              way={follow == null ? undefined : set.entries.includes(follow) ? "on" : "off"}
              game={live.get(set.id)}
              onWatch={onWatch}
            />
          );
        })}
      </div>
    );
  };

  return (
    <div className={styles.bracketWrap}>
      {next != null && (
        <Tooltip title={Messages.findMe()} placement="left" disableInteractive={true}>
          <IconButton size="small" className={styles.findMe} aria-label={Messages.findMe()} onClick={findMe}>
            <MyLocationRoundedIcon fontSize="small" />
          </IconButton>
        </Tooltip>
      )}
      <div className={styles.bracketScroll} ref={scrollRef} data-testid="bracket" {...drag}>
        <div
          className={styles.bracket}
          data-beside={follow != null ? "" : undefined}
          style={{ width, height: winnersH + (losersH ? BLOCK_GAP + losersH : 0) }}
        >
          {renderBlock(layout.winners, 0)}
          {losersH > 0 && renderBlock(layout.losers, winnersH + BLOCK_GAP)}
        </div>
      </div>
    </div>
  );
};

const SetCard = React.memo(function SetCard({
  ctx,
  set,
  style,
  lit,
  onLit,
  mine,
  way,
  game,
  onWatch,
}: {
  ctx: EventContext;
  set: BracketSet;
  style: React.CSSProperties;
  lit: number | null;
  onLit: (entry: number | null) => void;
  mine: boolean;
  /** Whether the player looked up is in it; nobody is looked up without it. */
  way: "on" | "off" | undefined;
  game: LiveGameEntry | undefined;
  onWatch: (game: LiveGameEntry) => void;
}) {
  const look = setLook(set);
  const score = setScore(set);
  const isLit = lit != null && set.entries.includes(lit);
  return (
    <div
      role="button"
      tabIndex={0}
      className={styles.set}
      style={style}
      data-look={look}
      data-mine={mine ? "" : undefined}
      data-lit={isLit ? "" : undefined}
      data-way={way}
      data-set-id={set.id}
      data-testid={`set-${set.id}`}
      onClick={() => ctx.openSet(set.id)}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          ctx.openSet(set.id);
        }
      }}
    >
      <span className={styles.setGutter}>
        <span className={styles.setLetter}>{setLetter(set.id)}</span>
        <SetChatCount ctx={ctx} set={set} />
        {game ? (
          <Tooltip title={Messages.watch()} placement="top" disableInteractive={true}>
            <button
              type="button"
              className={styles.setWatch}
              aria-label={Messages.watch()}
              data-testid={`set-watch-${set.id}`}
              onClick={(e) => {
                e.stopPropagation();
                onWatch(game);
              }}
            >
              <VisibilityOutlinedIcon style={{ fontSize: 15 }} />
            </button>
          </Tooltip>
        ) : (
          <SetStateIcon set={set} size={13} />
        )}
      </span>
      <span className={styles.setSides}>
        {([0, 1] as const).map((slot) => {
          const id = set.entries[slot];
          const entry = id != null ? ctx.entryById.get(id) : undefined;
          const won = set.result?.winner === slot;
          const lost = set.result != null && !won;
          const forfeited = sideForfeited(set, slot);
          const player = set.live?.players[slot];
          return (
            <span
              key={slot}
              className={clsx(styles.side, won && styles.won, lost && styles.lost, entry?.out && styles.out)}
              onMouseEnter={() => onLit(id)}
              onMouseLeave={() => onLit(null)}
            >
              <span className={styles.sideSeed}>{entry?.seed ?? ""}</span>
              {entry ? (
                <EntryLabel entry={entry} className={styles.sideName} />
              ) : (
                <span className={clsx(styles.sideName, styles.sideFrom)}>{sourceLabel(set.from[slot])}</span>
              )}
              {player?.absent && <span className={styles.absentMark}>{Messages.absent()}</span>}
              <span className={styles.sideScore}>
                {forfeited ? Messages.forfeit() : score && set.status !== "waiting" ? score[slot] : ""}
              </span>
            </span>
          );
        })}
      </span>
    </div>
  );
});

/** Dragging the bracket's background scrolls it; a drag that moved does not click what it ended on. */
function useDragPan(ref: React.RefObject<HTMLDivElement>) {
  const start = useRef<{ x: number; y: number; left: number; top: number; moved: boolean } | null>(null);
  return {
    onPointerDown: (e: React.PointerEvent) => {
      const el = ref.current;
      if (!el || e.button !== 0) {
        return;
      }
      start.current = { x: e.clientX, y: e.clientY, left: el.scrollLeft, top: el.scrollTop, moved: false };
    },
    onPointerMove: (e: React.PointerEvent) => {
      const el = ref.current;
      const s = start.current;
      if (!el || !s) {
        return;
      }
      const dx = e.clientX - s.x;
      const dy = e.clientY - s.y;
      if (!s.moved && Math.abs(dx) + Math.abs(dy) < 5) {
        return;
      }
      s.moved = true;
      el.scrollLeft = s.left - dx;
      el.scrollTop = s.top - dy;
    },
    onPointerUp: () => {
      // Kept for the click that follows, then dropped.
      setTimeout(() => (start.current = null), 0);
    },
    onPointerLeave: () => {
      start.current = null;
    },
    onClickCapture: (e: React.MouseEvent) => {
      if (start.current?.moved) {
        e.stopPropagation();
        e.preventDefault();
      }
    },
  };
}
