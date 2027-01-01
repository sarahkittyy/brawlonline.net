import type { BracketSet } from "@accounts/tournament_types";
import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import VisibilityOutlinedIcon from "@mui/icons-material/VisibilityOutlined";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { LiveGameEntry } from "@spectate/types";
import { clsx } from "clsx";
import { useEffect } from "react";

import { useHasStockIcons } from "@/components/profile/character_icon";
import { useProfileView } from "@/lib/hooks/use_profile_view";
import type { FoundPlayer, PlayerEntry } from "@/lib/tournaments/find_player";
import { playerRun, shownSeed } from "@/lib/tournaments/find_player";
import { MainSlot } from "@/pages/home/overview/online_players/main_slot";

import find from "./find_player.module.css";
import type { EventContext } from "./shared";
import { EntryLabel, setLook, setRoundName, setScore, SetStateIcon, sourceLabel } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/**
 * A player's tournament (docs/design/tournaments-ui.md §3.5), where a set's panel opens: for each event they are in,
 * the one shown first, how they stand, the set they are in or play next, and the sets they finished. A set opens its
 * own panel over this one, and closing that comes back here. Behind it the bracket shows their way through it.
 */
export const PlayerPanel = ({
  ctx,
  player,
  live,
  onWatch,
  onOpen,
  onPlayer,
  onClose,
}: {
  ctx: EventContext;
  player: FoundPlayer;
  /** The shown event's sets whose game is on the Spectate list, by set id. */
  live: Map<number, LiveGameEntry>;
  onWatch: (game: LiveGameEntry) => void;
  onOpen: (event: number, set: number) => void;
  /** Another player's panel: a partner's. */
  onPlayer: (key: string) => void;
  onClose: () => void;
}) => {
  const hasStockIcons = useHasStockIcons();
  const openProfile = useProfileView((s) => s.open);
  const { person } = player;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !(e.target instanceof HTMLInputElement)) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const shownFirst = [...player.entries].sort(
    (a, b) => Number(b.event.event === ctx.event.event) - Number(a.event.event === ctx.event.event),
  );

  const renderSet = ({ event, entry }: PlayerEntry, set: BracketSet) => {
    const slot = set.entries.indexOf(entry.id) as 0 | 1;
    const other = (1 - slot) as 0 | 1;
    const foe = event.entries.find((e) => e.id === set.entries[other]);
    const score = setScore(set);
    return {
      round: setRoundName(event, set),
      won: set.result?.winner === slot,
      score: set.result && set.result.how !== "played" ? Messages.forfeit() : score && `${score[slot]}–${score[other]}`,
      foe: (
        <span className={find.foe}>
          <span className={find.versus}>{Messages.vs()}</span>
          {foe ? <EntryLabel entry={foe} /> : <span className={styles.sideFrom}>{sourceLabel(set.from[other])}</span>}
        </span>
      ),
    };
  };

  const renderNow = (at: PlayerEntry, set: BracketSet) => {
    const { round, score, foe } = renderSet(at, set);
    const look = setLook(set);
    const game = at.event.event === ctx.event.event ? live.get(set.id) : undefined;
    const state =
      look === "playing"
        ? at.event.settings.game
          ? Messages.inGame()
          : Messages.game(set.live?.game ?? 1)
        : look === "called"
        ? Messages.called()
        : "";
    return (
      <div className={find.nowRow}>
        <button
          type="button"
          className={find.now}
          data-look={look}
          data-testid="player-now"
          onClick={() => onOpen(at.event.event, set.id)}
        >
          <span className={find.round}>
            <SetStateIcon set={set} size={13} />
            <span className={find.roundText}>{round}</span>
            <span className={styles.roundBestOf}>{Messages.bestOf(set.bestOf)}</span>
          </span>
          <span className={find.state}>{state}</span>
          {foe}
          <span className={find.score}>{set.status === "ready" ? score : ""}</span>
        </button>
        {game && (
          <Tooltip title={Messages.watch()} placement="top" disableInteractive={true}>
            <IconButton size="small" aria-label={Messages.watch()} onClick={() => onWatch(game)}>
              <VisibilityOutlinedIcon fontSize="small" />
            </IconButton>
          </Tooltip>
        )}
      </div>
    );
  };

  const renderPlayed = (at: PlayerEntry, set: BracketSet) => {
    const { round, won, score, foe } = renderSet(at, set);
    const Mark = won ? CheckRoundedIcon : CloseRoundedIcon;
    return (
      <li key={set.id}>
        <button
          type="button"
          className={find.played}
          data-won={won ? "" : undefined}
          data-testid={`player-set-${at.event.event}-${set.id}`}
          onClick={() => onOpen(at.event.event, set.id)}
        >
          <span className={find.mark}>
            <Mark style={{ fontSize: 16 }} />
          </span>
          <span className={find.round}>
            <span className={find.roundText}>{round}</span>
          </span>
          {foe}
          <span className={find.score}>{score}</span>
        </button>
      </li>
    );
  };

  const renderEvent = (at: PlayerEntry) => {
    const { event, entry } = at;
    const { now, played } = playerRun(event, entry);
    const seed = shownSeed(event, entry, ctx.canModerate);
    const partner = person ? entry.members.find((m) => m.uid !== person.uid) : undefined;
    return (
      <section key={event.event} className={find.part} data-testid={`player-event-${event.event}`}>
        <div className={find.standing}>
          <span className={find.eventName} title={event.name}>
            {event.name}
          </span>
          {seed != null && (
            <span className={find.fact}>
              {Messages.seed()} {seed}
            </span>
          )}
          {event.state === "check-in" && (
            <span className={clsx(find.fact, entry.checkedIn && styles.ok)}>
              {entry.checkedIn ? Messages.checkedIn() : Messages.notCheckedIn()}
            </span>
          )}
          {entry.out ? (
            <span className={clsx(find.fact, styles.problem)}>{Messages.dq()}</span>
          ) : (
            entry.place != null && (
              <span className={find.placing} data-place={entry.place}>
                {Messages.place(entry.place)}
                <small> / {event.entries.length}</small>
              </span>
            )
          )}
        </div>
        {partner && (
          <div className={find.partnerLine}>
            {Messages.partner()}
            <button type="button" className={find.partner} onClick={() => onPlayer(partner.uid)}>
              {partner.displayName}
            </button>
          </div>
        )}
        {!entry.whole && <div className={find.partnerLine}>{Messages.noPartner()}</div>}
        {now && renderNow(at, now)}
        {played.length > 0 && <ul className={find.run}>{played.map((set) => renderPlayed(at, set))}</ul>}
      </section>
    );
  };

  return (
    <aside className={styles.setPanel} data-testid="player-panel">
      <div className={styles.panelHead}>
        <span className={find.who}>
          {person && hasStockIcons && (
            <MainSlot main={person.main} icon={person.mainIcon} iconLabel={person.mainIconLabel} />
          )}
          {person ? (
            <button
              type="button"
              className={find.whoName}
              title={player.name}
              onClick={() =>
                openProfile({
                  uid: person.uid,
                  displayName: person.displayName,
                  connectCode: person.connectCode ?? undefined,
                })
              }
            >
              {player.name}
            </button>
          ) : (
            <span className={find.whoName} title={player.name}>
              {player.name}
            </span>
          )}
          <span className={styles.code}>{person?.connectCode}</span>
        </span>
        <span className={styles.grow} />
        <IconButton size="small" aria-label={Messages.close()} onClick={onClose}>
          <CloseRoundedIcon fontSize="small" />
        </IconButton>
      </div>
      {shownFirst.map(renderEvent)}
    </aside>
  );
};
