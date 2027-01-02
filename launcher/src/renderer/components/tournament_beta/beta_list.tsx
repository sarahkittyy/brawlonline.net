import type { BetaLists, BetaPlayer } from "@accounts/tournament_types";
import AddRoundedIcon from "@mui/icons-material/AddRounded";
import ChevronRightRoundedIcon from "@mui/icons-material/ChevronRightRounded";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import EmojiEventsRoundedIcon from "@mui/icons-material/EmojiEventsRounded";
import IconButton from "@mui/material/IconButton";
import TextField from "@mui/material/TextField";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import { useEffect, useMemo, useState } from "react";

import { AdminPlayerPicker, PlayerPicture } from "@/components/social/admin_player_picker";
import { errorText, tournamentApi } from "@/lib/tournaments/api";

import { BetaMessages as Messages } from "./beta.messages";
import styles from "./beta_list.module.css";

/**
 * The closed beta of tournaments in the Admin box (docs/design/tournaments.md §12.1): everyone in it, with a switch
 * for who creates tournaments there ("TOs"). Closed until it is clicked. Who is added, removed or switched hears of
 * it at once: the server tells their launcher.
 */
export const TournamentBetaList = () => {
  const [players, setPlayers] = useState<BetaPlayer[] | null>(null);
  const [error, setError] = useState("");
  /** Makes the calls one after the other, and shows the list as each answers it. */
  const run = async (...calls: Array<() => Promise<BetaLists>>) => {
    try {
      for (const call of calls) {
        // (The server's testers are everyone in the beta, its organizers too.)
        setPlayers((await call()).testers);
      }
      setError("");
    } catch (err) {
      setError(errorText(err));
    }
  };
  useEffect(() => {
    void run(tournamentApi.beta);
  }, []);
  const set = (list: keyof BetaLists, uid: string, on: boolean) => () => tournamentApi.setBeta(list, uid, on);
  const add = (uid: string) => void run(set("testers", uid, true));
  const remove = ({ uid, organizer }: BetaPlayer) =>
    void run(...(organizer ? [set("organizers", uid, false)] : []), set("testers", uid, false));
  const setOrganizer = ({ uid, tester }: BetaPlayer, on: boolean) =>
    // One who is in the beta only as a TO stays in it: a tester first, then no TO.
    void run(...(!on && !tester ? [set("testers", uid, true)] : []), set("organizers", uid, on));

  const [open, setOpen] = useState(false);
  const [adding, setAdding] = useState(false);
  const [search, setSearch] = useState("");
  const listed = useMemo(() => new Set((players ?? []).map((p) => p.uid)), [players]);
  const needle = search.trim().toLowerCase();
  const shown = (players ?? []).filter(
    (p) => p.displayName.toLowerCase().includes(needle) || p.connectCode.toLowerCase().includes(needle),
  );
  return (
    <section className={styles.list} data-testid="beta-list">
      <div className={styles.head}>
        <button type="button" className={styles.toggle} aria-expanded={open} onClick={() => setOpen(!open)}>
          <ChevronRightRoundedIcon className={clsx(styles.arrow, open && styles.arrowOpen)} fontSize="small" />
          {Messages.title()}
          <span className={styles.count}>{players?.length ?? ""}</span>
        </button>
        <IconButton
          size="small"
          aria-label={Messages.add()}
          aria-pressed={adding}
          disabled={!players}
          data-testid="beta-add"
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
              <AdminPlayerPicker testId="beta-find" without={listed} onChange={(player) => player && add(player.uid)} />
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
                "data-testid": "beta-search",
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
                <Tooltip title={Messages.organizer()}>
                  <IconButton
                    size="small"
                    className={clsx(styles.organizer, player.organizer && styles.organizerOn)}
                    aria-label={Messages.organizer()}
                    aria-pressed={Boolean(player.organizer)}
                    onClick={() => setOrganizer(player, !player.organizer)}
                  >
                    <EmojiEventsRoundedIcon fontSize="small" />
                  </IconButton>
                </Tooltip>
                <IconButton
                  size="small"
                  aria-label={Messages.remove(player.displayName)}
                  onClick={() => remove(player)}
                >
                  <CloseRoundedIcon fontSize="small" />
                </IconButton>
              </li>
            ))}
            {shown.length === 0 && <li className={styles.nobody}>{Messages.nobody()}</li>}
          </ul>
        </div>
      )}
      {error && <p className={styles.error}>{error}</p>}
    </section>
  );
};
