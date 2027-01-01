import type { Entry } from "@accounts/tournament_types";
import ArrowDownwardRoundedIcon from "@mui/icons-material/ArrowDownwardRounded";
import ArrowUpwardRoundedIcon from "@mui/icons-material/ArrowUpwardRounded";
import DragIndicatorRoundedIcon from "@mui/icons-material/DragIndicatorRounded";
import Button from "@mui/material/Button";
import Switch from "@mui/material/Switch";
import { clsx } from "clsx";
import { useState } from "react";

import { tournamentApi } from "@/lib/tournaments/api";
import { act } from "@/lib/tournaments/use_tournaments";

import { BracketView } from "./bracket_view";
import { ConfirmPopup } from "./confirm";
import { Tool } from "./entrants_tab";
import { Tip } from "./field_tip";
import { useAct } from "./set_panel";
import type { EventContext } from "./shared";
import { EntryLabel } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

const NO_GAMES = new Map<number, never>();

/**
 * An event's seeds before its start, for its staff (docs/design/tournaments-ui.md §3.5): the entries in the order
 * the start would seed them. The server seeds by its staff's order first, then by Ranked rating, then as entered;
 * a seed nobody set shows dim. Moving one (the arrows, dragging its row, or typing its number) keeps the whole
 * order as it shows, so the seeds set do not move when someone enters later: a new entry goes after them. Reset
 * seeds gives the order back to the ratings.
 */
export const SeedsTab = ({ ctx }: { ctx: EventContext }) => {
  const { tournament, event } = ctx;
  const { busy, error, run } = useAct();
  const [dragging, setDragging] = useState<number | null>(null);
  const [over, setOver] = useState<number | null>(null);
  const [typing, setTyping] = useState<{ id: number; text: string } | null>(null);
  const [confirmReset, setConfirmReset] = useState(false);
  const entries = event.entries.filter((e) => e.whole);
  const send = (order: Entry[]) =>
    run(() =>
      act(
        tournamentApi.setSeeds(
          tournament.code,
          event.event,
          order.map((e) => e.members[0]!.uid),
        ),
      ),
    );
  const moveTo = (from: number, to: number) => {
    const target = Math.max(0, Math.min(entries.length - 1, to));
    if (from === target) {
      return;
    }
    const order = [...entries];
    const [taken] = order.splice(from, 1);
    order.splice(target, 0, taken!);
    void send(order);
  };
  const edit = ctx.canAdmin;

  return (
    <div className={styles.tabScroll} data-testid="seeds">
      <div className={styles.tabBar}>
        <span className={styles.dim}>
          {entries.length}/{event.settings.cap}
        </span>
        <span className={styles.grow} />
        {edit && (
          <Button
            size="small"
            color="inherit"
            variant="outlined"
            className={styles.plainButton}
            disabled={busy || !entries.some((e) => e.seed != null)}
            data-testid="seeds-reset"
            onClick={() => setConfirmReset(true)}
          >
            {Messages.resetSeeds()}
          </Button>
        )}
      </div>
      {error && <p className={styles.error}>{error}</p>}
      <ol className={styles.entrants}>
        {entries.map((entry, index) => (
          <li
            key={entry.id}
            className={clsx(
              styles.entrantRow,
              styles.seedRow,
              edit && styles.seedDrag,
              over === index && dragging !== index && styles.dropHere,
            )}
            draggable={edit && !busy}
            data-testid={`seed-row-${index + 1}`}
            onDragStart={(e) => {
              e.dataTransfer.setData("text/plain", String(index));
              e.dataTransfer.effectAllowed = "move";
              // (After the drag has begun: a redraw inside dragstart can end it.)
              window.setTimeout(() => setDragging(index), 0);
            }}
            onDragOver={(e) => {
              e.preventDefault();
              e.dataTransfer.dropEffect = "move";
              if (over !== index) {
                setOver(index);
              }
            }}
            onDragEnd={() => {
              setDragging(null);
              setOver(null);
            }}
            onDrop={(e) => {
              e.preventDefault();
              // The dragged row, from the drag's own data (the state may not have caught up).
              const data = e.dataTransfer.getData("text/plain");
              const from = dragging ?? (data !== "" ? Number(data) : NaN);
              if (Number.isInteger(from) && from >= 0 && from < entries.length) {
                moveTo(from, index);
              }
              setDragging(null);
              setOver(null);
            }}
          >
            {edit && <DragIndicatorRoundedIcon className={styles.dragGrip} />}
            {edit && typing?.id === entry.id ? (
              <input
                className={clsx(styles.textInput, styles.seedInput)}
                value={typing.text}
                autoFocus={true}
                inputMode="numeric"
                aria-label={Messages.seed()}
                onChange={(e) => setTyping({ id: entry.id, text: e.target.value.replace(/\D/g, "").slice(0, 4) })}
                onBlur={() => setTyping(null)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    const n = Number(typing.text);
                    setTyping(null);
                    if (n >= 1) {
                      moveTo(index, n - 1);
                    }
                  } else if (e.key === "Escape") {
                    setTyping(null);
                  }
                }}
              />
            ) : (
              <button
                type="button"
                className={clsx(styles.seedNumber, entry.seed == null && styles.dim)}
                disabled={!edit}
                aria-label={`${Messages.seed()} ${index + 1}`}
                onClick={() => setTyping({ id: entry.id, text: String(index + 1) })}
              >
                {index + 1}
              </button>
            )}
            <span className={styles.members}>
              <EntryLabel entry={entry} />
            </span>
            {edit && (
              <span className={styles.rowTools}>
                <Tool
                  label="↑"
                  icon={<ArrowUpwardRoundedIcon />}
                  disabled={busy || index === 0}
                  onClick={() => moveTo(index, index - 1)}
                />
                <Tool
                  label="↓"
                  icon={<ArrowDownwardRoundedIcon />}
                  disabled={busy || index === entries.length - 1}
                  onClick={() => moveTo(index, index + 1)}
                />
              </span>
            )}
          </li>
        ))}
      </ol>
      <ConfirmPopup
        confirm={
          confirmReset
            ? { title: Messages.sure(Messages.resetSeeds()), act: Messages.resetSeeds(), go: () => void send([]) }
            : null
        }
        onClose={() => setConfirmReset(false)}
      />
    </div>
  );
};

/**
 * The bracket before the start, for the staff: as it would be were the event started now, from the seeds. Its
 * admins publish it, which shows it to everyone as the Bracket tab; from the start on the bracket is everyone's
 * anyway.
 */
export const PreviewTab = ({ ctx }: { ctx: EventContext }) => {
  const { tournament, event } = ctx;
  const { busy, error, run } = useAct();
  const published = event.settings.bracketPublished === true;
  return (
    <div className={styles.previewTab} data-testid="preview">
      <div className={styles.tabBar}>
        <Tip text={Messages.tipPublishBracket()}>
          <label className={styles.switchLine}>
            <Switch
              size="small"
              checked={published}
              disabled={busy || !ctx.canAdmin}
              data-testid="publish-bracket"
              onChange={(e) =>
                void run(() =>
                  act(
                    tournamentApi.updateEvent(tournament.code, event.event, {
                      settings: { ...event.settings, bracketPublished: e.target.checked },
                    }),
                  ),
                )
              }
            />
            {Messages.publishBracket()}
          </label>
        </Tip>
        {error && <span className={styles.error}>{error}</span>}
      </div>
      {event.preview ? (
        <BracketView ctx={ctx} live={NO_GAMES} onWatch={() => undefined} preview={event.preview.sets} />
      ) : (
        <p className={styles.notice}>
          {event.entries.filter((e) => e.whole).length}/{event.settings.cap}
        </p>
      )}
    </div>
  );
};
