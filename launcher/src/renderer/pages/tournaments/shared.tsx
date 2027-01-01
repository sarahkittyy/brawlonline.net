import type {
  BracketSet,
  Entry,
  EventSettings,
  PlayedRound,
  SetSource,
  StaffRole,
  Tournament,
  TournamentEvent,
  TournamentPerson,
  TournamentPhase,
} from "@accounts/tournament_types";
import AccessTimeRoundedIcon from "@mui/icons-material/AccessTimeRounded";
import CampaignOutlinedIcon from "@mui/icons-material/CampaignOutlined";
import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import FlagRoundedIcon from "@mui/icons-material/FlagRounded";
import LinkOffRoundedIcon from "@mui/icons-material/LinkOffRounded";
import PauseRoundedIcon from "@mui/icons-material/PauseRounded";
import TimerOffOutlinedIcon from "@mui/icons-material/TimerOffOutlined";
import Tooltip from "@mui/material/Tooltip";
import type { SocialPlayer } from "@social/types";
import { clsx } from "clsx";
import React from "react";

import { ConnectionsMessages } from "@/components/connections/connections.messages";
import connectionStyles from "@/components/connections/connections.module.css";
import { CharacterIcon, useHasStockIcons } from "@/components/profile/character_icon";
import { useProfileView } from "@/lib/hooks/use_profile_view";
import type { Column } from "@/lib/tournaments/bracket_layout";
import { setLetter } from "@/lib/tournaments/bracket_layout";

import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/** What a page of one event needs: the tournament, the event shown, who is looking and what they may do. */
export type EventContext = {
  tournament: Tournament;
  event: TournamentEvent;
  /** The server's clock minus this computer's, in seconds. */
  skew: number;
  uid: string | undefined;
  role: StaffRole | null;
  /** Mods and up: the brackets. */
  canModerate: boolean;
  /** Admins and the owner: the tournament's details, entrants, staff. */
  canAdmin: boolean;
  entryById: Map<number, Entry>;
  openSet: (id: number | null) => void;
};

/**
 * A side that forfeited the set (shown as "Forfeit" where its score would be; "DQ" is out of the event): the loser of a forfeit, and both sides
 * of a set neither came to (the bracket still sends one of them on, by the server's coin toss).
 */
export function sideForfeited(set: BracketSet, slot: 0 | 1): boolean {
  const result = set.result;
  if (!result || result.how === "played") {
    return false;
  }
  return result.how === "both-forfeit" || result.winner !== slot;
}

/**
 * The context of a bracket that is only a preview (before the start): each entry has the seed it would start with
 * (the preview's order), and a set opens nothing.
 */
export function previewContext(ctx: EventContext): EventContext {
  const order = ctx.event.preview?.order ?? [];
  const seedOf = new Map(order.map((id, i) => [id, i + 1]));
  return {
    ...ctx,
    entryById: new Map(ctx.event.entries.map((e) => [e.id, { ...e, seed: seedOf.get(e.id) ?? null }])),
    openSet: () => undefined,
  };
}

export function roleOf(tournament: Tournament): StaffRole | null {
  return tournament.you?.role ?? null;
}

export function phaseName(phase: TournamentPhase): string {
  switch (phase) {
    case "draft":
      return Messages.draft();
    case "registration":
      return Messages.registration();
    case "check-in":
      return Messages.checkIn();
    case "running":
      return Messages.running();
    case "complete":
      return Messages.complete();
    case "cancelled":
      return Messages.cancelled();
  }
}

/** A phase's colour in a list and a tournament's head. */
export function phaseClass(phase: TournamentPhase): string | undefined {
  switch (phase) {
    case "running":
      return styles.phaseRunning;
    case "check-in":
      return styles.phaseCheckIn;
    case "complete":
      return styles.phaseComplete;
    case "cancelled":
      return styles.phaseCancelled;
    case "draft":
      return styles.phaseDraft;
    default:
      return undefined;
  }
}

export function roleName(role: StaffRole): string {
  return role === "owner" ? Messages.owner() : role === "admin" ? Messages.admin() : Messages.mod();
}

/** A column's title, as start.gg names rounds; a single elimination has no "Winners". */
export function roundTitle(column: Column, double: boolean): string {
  if (column.special === "grand-final") {
    return Messages.grandFinal();
  }
  if (column.special === "grand-final-reset") {
    return Messages.grandFinalReset();
  }
  if (!double) {
    return [Messages.final(), Messages.semi(), Messages.quarter()][column.fromLast] ?? Messages.round(column.number);
  }
  if (column.side === "winners") {
    return (
      [Messages.winnersFinal(), Messages.winnersSemi(), Messages.winnersQuarter()][column.fromLast] ??
      Messages.winnersRound(column.number)
    );
  }
  return (
    [Messages.losersFinal(), Messages.losersSemi(), Messages.losersQuarter()][column.fromLast] ??
    Messages.losersRound(column.number)
  );
}

/** A round by name, from where it is in the bracket. */
export function roundName({ side, number, of, double }: PlayedRound): string {
  switch (side) {
    case "grand-final":
      return Messages.grandFinal();
    case "grand-final-reset":
      return Messages.grandFinalReset();
    case "third-place":
      return Messages.thirdPlace();
    default:
      return roundTitle({ side, index: number - 1, number, fromLast: of - number, bestOf: 0 }, double);
  }
}

/** A set's round by name, without the layout: for the feed, the strip and the set's panel. */
export function setRoundName(event: TournamentEvent, set: BracketSet): string {
  const rounds = [...new Set((event.bracket?.sets ?? []).filter((s) => s.side === set.side).map((s) => s.round))].sort(
    (a, b) => a - b,
  );
  const double = event.settings.format.type === "double-elimination";
  return roundName({ side: set.side, number: rounds.indexOf(set.round) + 1, of: rounds.length, double });
}

export function sourceLabel(source: SetSource): string {
  if ("winnerOf" in source) {
    return Messages.winnerOf(setLetter(source.winnerOf));
  }
  if ("loserOf" in source) {
    return Messages.loserOf(setLetter(source.loserOf));
  }
  return `${Messages.seed()} ${source.seed}`;
}

/** What a set is doing, for its look (docs/design/tournaments-ui.md §4). */
export type SetLook = "waiting" | "called" | "playing" | "held" | "problem" | "done" | "skipped";

export function setLook(set: BracketSet): SetLook {
  if (set.status === "skipped") {
    return "skipped";
  }
  if (set.status === "done") {
    return set.objection ? "problem" : "done";
  }
  if (set.status === "waiting") {
    return set.held ? "held" : "waiting";
  }
  if (set.live?.disputed) {
    return "problem";
  }
  if (set.held) {
    return "held";
  }
  return set.live?.phase === "playing" ? "playing" : "called";
}

/** The games each slot has: a result's, else the live count, else nothing yet. */
export function setScore(set: BracketSet): [number, number] | null {
  return set.result?.score ?? set.live?.score ?? null;
}

/** `m:ss` until `deadline` (the server's seconds), never under 0:00. */
export function clockText(deadline: number, skew: number, nowMs: number): string {
  const left = Math.max(0, Math.round(deadline - (nowMs / 1000 + skew)));
  const h = Math.floor(left / 3600);
  const m = Math.floor((left % 3600) / 60);
  const s = left % 60;
  return h > 0
    ? `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`
    : `${m}:${String(s).padStart(2, "0")}`;
}

/** The first deadline a set's players have, or null. */
export function setDeadline(set: BracketSet): number | null {
  const deadlines = (set.live?.players ?? []).map((p) => p.deadline).filter((d): d is number => d != null);
  return deadlines.length > 0 ? Math.min(...deadlines) : null;
}

export function toSocialPlayer(person: TournamentPerson): SocialPlayer {
  return { ...person, connectCode: person.connectCode ?? "" };
}

export function entryName(entry: Entry | undefined): string {
  if (entry && entry.members.length === 0) {
    return entry.name ?? "";
  }
  return entry ? entry.members.map((m) => m.displayName).join(" / ") : "";
}

/**
 * A linked event's entrant nobody here is matched to yet: its name on the platform, with the red broken chain of
 * someone who is not linked (tournaments.md §21.7).
 */
export const PlatformEntrant = ({ entry, className }: { entry: Entry; className?: string }) => (
  <span className={clsx(styles.entry, className)} data-testid={`platform-entrant-${entry.platformId ?? entry.id}`}>
    <span className={styles.entryMember}>
      <LinkOffRoundedIcon
        className={connectionStyles.broken}
        style={{ fontSize: 15, flexShrink: 0 }}
        aria-label={ConnectionsMessages.notLinked()}
      />
      <span className={styles.entryName} title={entry.name ?? undefined}>
        {entry.name}
      </span>
    </span>
  </span>
);

export function settingsLine(settings: EventSettings): string[] {
  const format =
    settings.format.type === "double-elimination" ? Messages.doubleElimination() : Messages.singleElimination();
  const length =
    settings.finalsFrom > 0 && settings.finalsBestOf !== settings.bestOf
      ? `${Messages.bestOf(settings.bestOf)}, ${Messages.bestOf(settings.finalsBestOf)} top ${settings.finalsFrom}`
      : Messages.bestOf(settings.bestOf);
  return [format, length];
}

export function startText(startsAt: string | null): string | null {
  if (!startsAt) {
    return null;
  }
  const date = new Date(startsAt);
  return Number.isNaN(date.getTime())
    ? null
    : date.toLocaleString(undefined, {
        weekday: "short",
        day: "numeric",
        month: "short",
        hour: "2-digit",
        minute: "2-digit",
      });
}

/** A `YYYY-MM-DD` as that day here, whatever the time zone (`new Date` alone reads it as midnight UTC). */
function localDay(day: string): Date | null {
  const [year, month, date] = day.split("-").map(Number);
  const local = new Date(year, month - 1, date);
  return Number.isNaN(local.getTime()) ? null : local;
}

/** A promoted tournament's day ("Sat, Jan 9"), or its first and last ("Jan 9 – 10"). */
export function dayText(startsOn: string, endsOn: string, locale?: string): string | null {
  const first = localDay(startsOn);
  const last = localDay(endsOn);
  if (!first || !last) {
    return null;
  }
  return startsOn === endsOn
    ? first.toLocaleDateString(locale, { weekday: "short", day: "numeric", month: "short" })
    : new Intl.DateTimeFormat(locale, { day: "numeric", month: "short" }).formatRange(first, last);
}

/** The site a link leads to, as people say it: "start.gg", "parry.gg". Null for a link that is no web page. */
export function siteName(url: string): string | null {
  try {
    const { protocol, hostname } = new URL(url);
    return protocol === "https:" || protocol === "http:" ? hostname.replace(/^www\./, "") : null;
  } catch {
    return null;
  }
}

/** One side of a set, an entrant row, a placing: the entry's stock icons and names (a team: both). */
export const EntryLabel = ({
  entry,
  className,
  icons = true,
  links = false,
  stack = false,
}: {
  entry: Entry;
  className?: string;
  icons?: boolean;
  /** Each name opens its player's profile (a set's panel), as a name does around the launcher. */
  links?: boolean;
  /** A team's two players one under the other (a set's panel, where a line has no room for both names). */
  stack?: boolean;
}) => {
  const hasStockIcons = useHasStockIcons();
  const openProfile = useProfileView((s) => s.open);
  if (entry.members.length === 0 && entry.name) {
    return <PlatformEntrant entry={entry} className={className} />;
  }
  // Where a team's names do not both fit, the longer one is cut (a short name beside a long one was cut to a
  // letter): a short name beside a longer one keeps its width, and two long ones give way by their lengths.
  const longest = Math.max(...entry.members.map((m) => m.displayName.length));
  const shrink = (name: string) => (name.length <= 8 && name.length < longest ? 0 : name.length ** 2);
  return (
    <span className={clsx(styles.entry, stack && entry.members.length > 1 && styles.entryStack, className)}>
      {entry.members.map((member, i) => (
        <span
          key={member.uid}
          className={styles.entryMember}
          style={entry.members.length > 1 ? { flexShrink: shrink(member.displayName) } : undefined}
        >
          {i > 0 && <span className={styles.entrySlash}>/</span>}
          {icons && hasStockIcons && (member.main || member.mainIcon) && (
            <span className={styles.entryIcon}>
              <CharacterIcon
                character={member.main ?? ""}
                icon={member.mainIcon}
                iconLabel={member.mainIconLabel}
                size={18}
              />
            </span>
          )}
          {links ? (
            <button
              type="button"
              className={clsx(styles.entryName, styles.entryLink)}
              onClick={(e) => {
                e.stopPropagation();
                openProfile({
                  uid: member.uid,
                  displayName: member.displayName,
                  connectCode: member.connectCode ?? undefined,
                });
              }}
            >
              {member.displayName}
            </button>
          ) : (
            <span className={styles.entryName}>{member.displayName}</span>
          )}
        </span>
      ))}
    </span>
  );
};

/** A set's state as an icon with its name on hover (never colour alone). */
export const SetStateIcon = ({ set, size = 14 }: { set: BracketSet; size?: number }) => {
  const look = setLook(set);
  const style = { fontSize: size };
  const icon = (title: string, node: React.ReactElement, className: string) => (
    <Tooltip title={title} placement="top" disableInteractive={true}>
      <span className={clsx(styles.stateIcon, className)} aria-label={title}>
        {node}
      </span>
    </Tooltip>
  );
  if (set.objection) {
    return icon(Messages.objection(), <FlagRoundedIcon style={style} />, styles.problem);
  }
  if (set.live?.disputed) {
    return icon(Messages.disputed(), <FlagRoundedIcon style={style} />, styles.problem);
  }
  if (look === "held") {
    return icon(Messages.held(), <PauseRoundedIcon style={style} />, styles.heldIcon);
  }
  if (look === "playing") {
    return icon(Messages.game(set.live?.game ?? 1), <span className={styles.liveDot} />, styles.live);
  }
  if (look === "called") {
    if (set.live?.clockStopped) {
      return icon(Messages.clockStopped(), <TimerOffOutlinedIcon style={style} />, styles.calledIcon);
    }
    const absent = set.live?.players.some((p) => p.absent);
    return absent
      ? icon(Messages.absent(), <AccessTimeRoundedIcon style={style} />, styles.problem)
      : icon(Messages.called(), <CampaignOutlinedIcon style={style} />, styles.calledIcon);
  }
  if (look === "done") {
    return (
      <span className={clsx(styles.stateIcon, styles.doneIcon)}>
        <CheckRoundedIcon style={style} />
      </span>
    );
  }
  return null;
};
