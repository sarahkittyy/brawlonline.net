import EmojiEventsRoundedIcon from "@mui/icons-material/EmojiEventsRounded";
import Button from "@mui/material/Button";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import { useState } from "react";
import { useNavigate } from "react-router-dom";

import { useToasts } from "@/lib/hooks/use_toasts";
import { useClock } from "@/lib/tournaments/clock";
import { playSet, useInSetRoom } from "@/lib/tournaments/play";
import type { CalledSet } from "@/lib/tournaments/use_tournaments";

import { clockText, entryName, setLook, setScore, sourceLabel } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/**
 * One called set: the tournament, the opponent, the games so far, the clock, and Play, until the player is in the
 * set's room (from there the game says the rest). Glows while the player has not answered.
 */
export const CalledCard = ({ called, folded = false }: { called: CalledSet; folded?: boolean }) => {
  const { tournament, event, set, slot, skew } = called;
  const navigate = useNavigate();
  const [busy, setBusy] = useState(false);
  const { showError } = useToasts();
  const mine = set.live?.players[slot];
  const now = useClock(mine?.deadline != null);
  const inRoom = useInSetRoom(event);
  const look = setLook(set);
  const score = setScore(set);
  const glow = look === "called" && mine?.owed === "answer" && !inRoom;
  const otherId = set.entries[1 - slot];
  const other = event.entries.find((e) => e.id === otherId);
  const opponent = entryName(other) || sourceLabel(set.from[(1 - slot) as 0 | 1]);
  const open = () => navigate(`/main/tournaments/${tournament.code}?event=${event.event}&set=${set.id}`);
  const play = async () => {
    setBusy(true);
    try {
      await playSet(tournament.code, event.event, set.id);
    } catch (err) {
      showError(err);
    } finally {
      setBusy(false);
    }
  };
  const clock = mine?.deadline != null ? clockText(mine.deadline, skew, now) : null;
  // (A hold changes nothing in an Other Games set's room: its players may be in it meanwhile, decision 73.)
  const canPlay =
    !inRoom && (look === "called" || look === "playing" || (event.settings.game != null && look === "held"));
  const against = [
    `${Messages.vs()} ${opponent}`,
    score && score[0] + score[1] > 0 && `${score[slot]}-${score[1 - slot]}`,
  ]
    .filter(Boolean)
    .join(" · ");

  if (folded) {
    return (
      <Tooltip
        title={`${tournament.name}: ${Messages.vs()} ${opponent}${clock ? ` ${clock}` : ""}`}
        placement="right"
        disableInteractive={true}
      >
        <button
          type="button"
          className={clsx(styles.calledFolded, glow && styles.glow)}
          aria-label={tournament.name}
          data-testid="called-folded"
          onClick={open}
        >
          <EmojiEventsRoundedIcon style={{ fontSize: 20 }} />
          {clock && <span className={styles.calledClock}>{clock}</span>}
        </button>
      </Tooltip>
    );
  }
  return (
    <div className={clsx(styles.calledBox, glow && styles.glow)} data-testid="called-box">
      <button type="button" className={styles.calledText} onClick={open}>
        <span className={styles.calledTop}>
          <span className={styles.calledName}>{tournament.name}</span>
          {clock && <span className={styles.calledClock}>{clock}</span>}
        </span>
        <span className={styles.calledSub}>
          {look === "problem" ? Messages.disputed() : look === "held" ? Messages.held() : against}
        </span>
      </button>
      {canPlay && (
        <Button
          variant="contained"
          color="primary"
          disableElevation={true}
          disabled={busy}
          className={styles.calledPlay}
          data-testid="called-play"
          onClick={() => void play()}
        >
          {Messages.play()}
        </Button>
      )}
    </div>
  );
};
