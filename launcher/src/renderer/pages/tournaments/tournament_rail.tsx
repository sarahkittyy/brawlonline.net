import type { BracketSet, StaffRole, TournamentPerson } from "@accounts/tournament_types";
import { countryName } from "@common/profile";
import { clsx } from "clsx";
import React, { useMemo, useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";

import { Flag } from "@/components/flag/flag";
import { useHasStockIcons } from "@/components/profile/character_icon";
import { PlayerName } from "@/components/social/invite_button";
import type { PlayerMenuTarget } from "@/components/social/player_menu";
import { PlayerMenu } from "@/components/social/player_menu";
import { useAccount } from "@/lib/hooks/use_account";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useSocial } from "@/lib/social/use_social";
import { setLetter } from "@/lib/tournaments/bracket_layout";
import { useTournaments } from "@/lib/tournaments/use_tournaments";
import { ContentBlock } from "@/pages/home/overview/content_block/content_block";
import { MainSlot } from "@/pages/home/overview/online_players/main_slot";
import online from "@/pages/home/overview/online_players/online_players.module.css";

import {
  entryName,
  phaseName,
  roleName,
  setLook,
  setRoundName,
  setScore,
  SetStateIcon,
  sideForfeited,
  sourceLabel,
  toSocialPlayer,
} from "./shared";
import { staffAttention } from "./staff_tab";
import { PhaseIcon } from "./tournament_list";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

type RailTab = "feed" | "people";
/** The most sets the feed lists of those that just finished. */
const FEED_DONE = 30;

/**
 * The players rail on a tournament's page (docs/design/tournaments-ui.md §3.4; tournaments.md decisions 27, 32,
 * 36): Feed, the sets being played and the ones that just finished, the player's own on top; and People, the staff
 * by level as Discord shows roles, then the entrants of the event shown.
 */
export const TournamentRail = ({
  code,
  className,
  trailing,
}: {
  code: string;
  className?: string;
  /** The rail's fold button. */
  trailing?: React.ReactNode;
}) => {
  const read = useTournaments((s) => s.reads[code]);
  const tournament = read?.view;
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const uid = useAccount((s) => s.user?.uid);
  const [tab, setTab] = useLocalStorage<RailTab>("TOURNAMENT_RAIL_TAB", "feed");
  const [menu, setMenu] = useState<PlayerMenuTarget | null>(null);
  const openTab = useSocial((s) => s.openTab);
  const hasStockIcons = useHasStockIcons();
  const eventNumber = Number(params.get("event")) || tournament?.events[0]?.event || 1;
  const event = tournament?.events.find((e) => e.event === eventNumber) ?? tournament?.events[0];
  const entryById = useMemo(() => new Map((event?.entries ?? []).map((e) => [e.id, e])), [event]);
  const open = (set: number) =>
    navigate(`/main/tournaments/${code}?event=${event?.event ?? 1}&set=${set}`, { replace: true });

  const heading = (
    <>
      <div className={online.tabs} role="tablist">
        {(["feed", "people"] as const).map((t) => (
          <button
            key={t}
            type="button"
            role="tab"
            className={online.tab}
            aria-selected={tab === t}
            data-active={tab === t ? "true" : undefined}
            data-testid={`tournament-rail-${t}`}
            onClick={() => setTab(t)}
          >
            <span className={online.tabLabel}>{t === "feed" ? Messages.feed() : Messages.people()}</span>
          </button>
        ))}
      </div>
      {trailing && <div className={online.headIcons}>{trailing}</div>}
    </>
  );

  const person = (p: TournamentPerson, key: string) => {
    const player = toSocialPlayer(p);
    const self = p.uid === uid;
    return (
      <li key={key}>
        <div
          role="button"
          tabIndex={0}
          className={clsx(online.row, styles.personRow)}
          onClick={() => !self && openTab(p.uid, true, player)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !self) {
              openTab(p.uid, true, player);
            }
          }}
          onContextMenu={(e) => {
            e.preventDefault();
            setMenu({ player, x: e.clientX, y: e.clientY });
          }}
        >
          {hasStockIcons && <MainSlot main={p.main} icon={p.mainIcon} iconLabel={p.mainIconLabel} />}
          <PlayerName player={player} badgePlace="online" />
          {p.country && (
            <span className={online.flag}>
              <Flag code={p.country} height={12} title={countryName(p.country)} />
            </span>
          )}
        </div>
      </li>
    );
  };

  const renderPeople = () => {
    if (!tournament || !event) {
      return null;
    }
    const staff = tournament.staff.filter((m) => !m.banned);
    const levels: StaffRole[] = ["owner", "admin", "mod"];
    return (
      <ul className={clsx(online.list, styles.people)} data-testid="tournament-people">
        {levels.map((level) => {
          const members = staff.filter((m) => m.role === level);
          return (
            members.length > 0 && (
              <React.Fragment key={level}>
                <li className={styles.roleHeading} data-role={level}>
                  {roleName(level)}
                  {members.length > 1 && <span className={styles.roleCount}>{members.length}</span>}
                </li>
                {members.map((m) => person(m, `${level}-${m.uid}`))}
              </React.Fragment>
            )
          );
        })}
        <li className={styles.roleHeading}>
          {Messages.entrants()}
          <span className={styles.roleCount}>{event.entries.reduce((n, e) => n + e.members.length, 0)}</span>
        </li>
        {event.entries.flatMap((entry) => entry.members.map((m) => person(m, `e-${m.uid}`)))}
      </ul>
    );
  };

  const feedRow = (set: BracketSet) => {
    const score = setScore(set);
    const side = (slot: 0 | 1) => {
      const id = set.entries[slot];
      const entry = id != null ? entryById.get(id) : undefined;
      const won = set.result?.winner === slot;
      const lost = set.result != null && !won;
      return (
        <span className={clsx(styles.feedSide, won && styles.won, lost && styles.lost)}>
          <span className={styles.feedName}>{entryName(entry) || sourceLabel(set.from[slot])}</span>
          <span className={styles.sideScore}>
            {sideForfeited(set, slot) ? Messages.forfeit() : score ? score[slot] : ""}
          </span>
        </span>
      );
    };
    return (
      <li key={set.id}>
        <button
          type="button"
          className={styles.feedRow}
          data-look={setLook(set)}
          data-testid={`feed-${set.id}`}
          onClick={() => open(set.id)}
        >
          <span className={styles.feedTop}>
            <SetStateIcon set={set} size={13} />
            <span className={styles.feedRound}>{event ? setRoundName(event, set) : ""}</span>
            <span className={styles.setLetter}>{setLetter(set.id)}</span>
          </span>
          {side(0)}
          {side(1)}
        </button>
      </li>
    );
  };

  /** A part of the feed under its name; nothing when it is empty. */
  const section = (name: string, rows: React.ReactNode[], testId: string) =>
    rows.length > 0 && (
      <section key={testId} data-testid={`feed-${testId}`}>
        <h3 className={styles.feedHeading}>{name}</h3>
        <ul className={styles.feedList}>{rows}</ul>
      </section>
    );

  /**
   * The feed is split by what the viewer cares about, and differently for staff. A player: their own sets (the one they are called to, the
   * next one, the ones they just played), then the others' that are being played or just finished; a set of
   * someone else that is only called is not theirs to follow. The staff: what needs a TO, what is being played,
   * what is called, what finished.
   */
  const renderFeed = () => {
    if (!tournament || !event) {
      return null;
    }
    const sets = event.bracket?.sets ?? [];
    const staff = tournament.you?.role != null;
    const entry = event.you?.entry ?? null;
    const isMine = (s: BracketSet) => entry != null && s.entries.includes(entry);
    const own = sets.filter((s) => s.status === "ready" && isMine(s));
    const next = event.you?.next && !event.you.set ? sets.find((s) => s.id === event.you!.next!.id) : undefined;
    const newest = (a: BracketSet, b: BracketSet) => (b.endedAt ?? 0) - (a.endedAt ?? 0) || b.id - a.id;
    const done = sets.filter((s) => s.status === "done").sort(newest);
    const ready = sets.filter((s) => s.status === "ready" && !isMine(s));
    const playing = ready.filter((s) => setLook(s) === "playing");
    const yours: React.ReactNode[] = [
      // (Its Play is in the player's strip, over the bracket, and in the sidebar.)
      ...own.map(feedRow),
      ...(next ? [feedRow(next)] : []),
      ...done.filter(isMine).slice(0, 3).map(feedRow),
    ];
    const others = done.filter((s) => !isMine(s)).slice(0, FEED_DONE);
    let parts: React.ReactNode[];
    if (staff) {
      const needs = staffAttention(tournament)
        .filter((a) => a.event.event === event.event)
        .map((a) => a.set);
      const needIds = new Set(needs.map((s) => s.id));
      parts = [
        section(Messages.yourSets(), yours, "yours"),
        section(Messages.needsTo(), needs.map(feedRow), "needs"),
        section(Messages.beingPlayed(), playing.filter((s) => !needIds.has(s.id)).map(feedRow), "playing"),
        section(
          Messages.called(),
          ready.filter((s) => setLook(s) !== "playing" && !needIds.has(s.id)).map(feedRow),
          "called",
        ),
        section(Messages.finished(), others.filter((s) => !needIds.has(s.id)).map(feedRow), "finished"),
      ];
    } else {
      parts = [
        section(Messages.yourSets(), yours, "yours"),
        section(Messages.otherSets(), [...playing, ...others].map(feedRow), "others"),
      ];
    }
    const any = parts.some(Boolean);
    return (
      <div className={styles.feed} data-testid="tournament-feed">
        {parts}
        {!any && (
          <p className={styles.feedEmpty}>
            <PhaseIcon phase={tournament.phase} />
            {phaseName(tournament.phase)}
          </p>
        )}
      </div>
    );
  };

  return (
    <div className={online.block}>
      <ContentBlock
        fill={true}
        heading={heading}
        content={tab === "feed" ? renderFeed() : renderPeople()}
        className={className}
      />
      <PlayerMenu target={menu} onClose={() => setMenu(null)} />
    </div>
  );
};
