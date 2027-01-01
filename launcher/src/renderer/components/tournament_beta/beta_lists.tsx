import type { BetaLists, BetaPlayer } from "@accounts/tournament_types";
import AddRoundedIcon from "@mui/icons-material/AddRounded";
import ChevronRightRoundedIcon from "@mui/icons-material/ChevronRightRounded";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import IconButton from "@mui/material/IconButton";
import TextField from "@mui/material/TextField";
import { clsx } from "clsx";
import { useEffect, useMemo, useState } from "react";

import { AdminPlayerPicker, PlayerPicture } from "@/components/social/admin_player_picker";
import { errorText, tournamentApi } from "@/lib/tournaments/api";

import { BetaMessages as Messages } from "./beta.messages";
import styles from "./beta_lists.module.css";

/**
 * The closed beta of tournaments in the Admin box (docs/design/tournaments.md §12.1): who is in it, and who creates
 * tournaments there ("TOs", who are in it too). Each list is closed until it is clicked. Who is added or removed
 * hears of it at once: the server tells their launcher.
 */
export const TournamentBetaLists = () => {
  const [lists, setLists] = useState<BetaLists | null>(null);
  const [error, setError] = useState("");
  const take = (answer: Promise<BetaLists>) =>
    answer.then(
      (next) => {
        setLists(next);
        setError("");
      },
      (err) => setError(errorText(err)),
    );
  useEffect(() => {
    void take(tournamentApi.beta());
  }, []);
  const set = (list: keyof BetaLists, uid: string, on: boolean) => void take(tournamentApi.setBeta(list, uid, on));
  return (
    <div className={styles.lists}>
      {(["testers", "organizers"] as const).map((list) => (
        <List
          key={list}
          id={list}
          title={Messages[list]()}
          players={lists?.[list]}
          onAdd={(uid) => set(list, uid, true)}
          onRemove={(uid) => set(list, uid, false)}
        />
      ))}
      {error && <p className={styles.error}>{error}</p>}
    </div>
  );
};

const List = ({
  id,
  title,
  players,
  onAdd,
  onRemove,
}: {
  id: keyof BetaLists;
  title: string;
  players: BetaPlayer[] | undefined;
  onAdd: (uid: string) => void;
  onRemove: (uid: string) => void;
}) => {
  const [open, setOpen] = useState(false);
  const [adding, setAdding] = useState(false);
  const [search, setSearch] = useState("");
  const listed = useMemo(() => new Set((players ?? []).map((p) => p.uid)), [players]);
  const needle = search.trim().toLowerCase();
  const shown = (players ?? []).filter(
    (p) => p.displayName.toLowerCase().includes(needle) || p.connectCode.toLowerCase().includes(needle),
  );
  return (
    <section data-testid={`beta-${id}`}>
      <div className={styles.head}>
        <button type="button" className={styles.toggle} aria-expanded={open} onClick={() => setOpen(!open)}>
          <ChevronRightRoundedIcon className={clsx(styles.arrow, open && styles.arrowOpen)} fontSize="small" />
          {title}
          <span className={styles.count}>{players?.length ?? ""}</span>
        </button>
        <IconButton
          size="small"
          aria-label={Messages.add()}
          aria-pressed={adding}
          disabled={!players}
          data-testid={`beta-${id}-add`}
          onClick={() => {
            setOpen(true);
            setAdding(!(open && adding));
          }}
        >
          <AddRoundedIcon fontSize="small" />
        </IconButton>
      </div>
      {open && players && (
        <div className={styles.body}>
          {adding && (
            <div className={styles.find}>
              <AdminPlayerPicker
                testId={`beta-${id}-find`}
                without={listed}
                onChange={(player) => player && onAdd(player.uid)}
              />
            </div>
          )}
          {players.length > 0 && (
            <TextField
              size="small"
              hiddenLabel={true}
              fullWidth={true}
              className={styles.search}
              placeholder={Messages.search()}
              value={search}
              inputProps={{
                "aria-label": Messages.search(),
                "data-testid": `beta-${id}-search`,
              }}
              onChange={(e) => setSearch(e.target.value)}
            />
          )}
          <ul className={styles.players}>
            {shown.map((player) => (
              <li key={player.uid} className={styles.player} data-testid={`beta-player-${player.connectCode}`}>
                <PlayerPicture main={player.main} />
                <span className={styles.name}>{player.displayName}</span>
                <span className={styles.code}>{player.connectCode}</span>
                {player.organizer && <span className={styles.plate}>{Messages.to()}</span>}
                {/* (A TO who is not on this list itself is taken off the other one.) */}
                {player.tester !== false && (
                  <IconButton
                    size="small"
                    aria-label={Messages.remove(player.displayName)}
                    onClick={() => onRemove(player.uid)}
                  >
                    <CloseRoundedIcon fontSize="small" />
                  </IconButton>
                )}
              </li>
            ))}
            {shown.length === 0 && <li className={styles.nobody}>{Messages.nobody()}</li>}
          </ul>
        </div>
      )}
    </section>
  );
};
