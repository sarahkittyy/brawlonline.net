import type { Tournament } from "@accounts/tournament_types";
import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import LinkOffRoundedIcon from "@mui/icons-material/LinkOffRounded";
import SearchRoundedIcon from "@mui/icons-material/SearchRounded";
import IconButton from "@mui/material/IconButton";
import InputAdornment from "@mui/material/InputAdornment";
import Popover from "@mui/material/Popover";
import TextField from "@mui/material/TextField";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import { useEffect, useMemo, useRef, useState } from "react";

import { ConnectionsMessages } from "@/components/connections/connections.messages";
import connectionStyles from "@/components/connections/connections.module.css";
import { useHasStockIcons } from "@/components/profile/character_icon";
import type { FoundPlayer, PlayerEntry } from "@/lib/tournaments/find_player";
import { entryFor, findPlayers, playerRun, tournamentPlayers } from "@/lib/tournaments/find_player";
import { MainSlot } from "@/pages/home/overview/online_players/main_slot";

import find from "./find_player.module.css";
import { setRoundName, SetStateIcon } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/**
 * Finding a player of the tournament (docs/design/tournaments-ui.md §3.5): a search icon in the page's head, or
 * Ctrl+F, opens a box over a list of everyone entered, with where each of them is now. A pick opens that player's
 * panel (player_panel.tsx).
 */
export const FindPlayer = ({
  tournament,
  event,
  onPick,
}: {
  tournament: Tournament;
  /** The event shown: a player of it is shown as they stand there. */
  event: number;
  onPick: (player: FoundPlayer) => void;
}) => {
  const buttonRef = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key.toLowerCase() === "f" && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey) {
        e.preventDefault();
        // (Not under a dialog that is open.)
        if (!document.querySelector("[role=dialog]")) {
          setOpen(true);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <>
      <Tooltip title={Messages.searchPlayers()} placement="left" disableInteractive={true}>
        <IconButton
          ref={buttonRef}
          size="small"
          aria-label={Messages.searchPlayers()}
          aria-haspopup="listbox"
          aria-expanded={open}
          data-testid="find-player"
          onClick={() => setOpen(true)}
        >
          <SearchRoundedIcon fontSize="small" />
        </IconButton>
      </Tooltip>
      <Popover
        open={open}
        anchorEl={buttonRef.current}
        onClose={() => setOpen(false)}
        anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
        transformOrigin={{ vertical: "top", horizontal: "right" }}
        slotProps={{ paper: { className: find.menu } }}
      >
        <PlayerList
          tournament={tournament}
          event={event}
          onPick={(player) => {
            setOpen(false);
            onPick(player);
          }}
        />
      </Popover>
    </>
  );
};

const PlayerList = ({
  tournament,
  event,
  onPick,
}: {
  tournament: Tournament;
  event: number;
  onPick: (player: FoundPlayer) => void;
}) => {
  const hasStockIcons = useHasStockIcons();
  const [text, setText] = useState("");
  const [at, setAt] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);
  const players = useMemo(() => tournamentPlayers(tournament), [tournament]);
  const shown = useMemo(() => findPlayers(players, text), [players, text]);
  // (The list can get shorter under the marked line: a player who left.)
  const marked = Math.min(at, shown.length - 1);

  const move = (to: number) => {
    const next = Math.max(0, Math.min(shown.length - 1, to));
    setAt(next);
    listRef.current?.children[next]?.scrollIntoView?.({ block: "nearest" });
  };

  return (
    <>
      <TextField
        size="small"
        hiddenLabel={true}
        className={find.box}
        autoFocus={true}
        placeholder={Messages.searchPlayers()}
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          setAt(0);
          listRef.current?.scrollTo?.({ top: 0 });
        }}
        inputProps={{
          spellCheck: false,
          autoComplete: "off",
          "aria-label": Messages.searchPlayers(),
          "aria-controls": "find-player-list",
          "aria-activedescendant": marked >= 0 ? `find-player-${marked}` : undefined,
          "data-testid": "find-player-text",
        }}
        InputProps={{
          startAdornment: (
            <InputAdornment position="start">
              <SearchRoundedIcon fontSize="small" />
            </InputAdornment>
          ),
        }}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault();
            move(marked + (e.key === "ArrowDown" ? 1 : -1));
          } else if (e.key === "Enter" && shown[marked]) {
            onPick(shown[marked]);
          }
        }}
      />
      {shown.length > 0 && (
        <div
          ref={listRef}
          id="find-player-list"
          className={find.list}
          role="listbox"
          aria-label={Messages.searchPlayers()}
        >
          {shown.map((player, i) => {
            const there = entryFor(player, event);
            return (
              <button
                key={player.key}
                id={`find-player-${i}`}
                type="button"
                role="option"
                tabIndex={-1}
                aria-selected={i === marked}
                className={clsx(find.option, i === marked && find.optionOn)}
                data-testid={`find-player-${player.key}`}
                onMouseMove={() => i !== marked && setAt(i)}
                onClick={() => onPick(player)}
              >
                {player.person ? (
                  hasStockIcons && (
                    <MainSlot
                      main={player.person.main}
                      icon={player.person.mainIcon}
                      iconLabel={player.person.mainIconLabel}
                    />
                  )
                ) : (
                  <LinkOffRoundedIcon
                    className={connectionStyles.broken}
                    style={{ fontSize: 15, flexShrink: 0 }}
                    aria-label={ConnectionsMessages.notLinked()}
                  />
                )}
                <span className={find.name}>{player.name}</span>
                <span className={styles.code}>{player.person?.connectCode}</span>
                <span className={find.where}>
                  {there.event.event !== event && <span className={find.whereEvent}>{there.event.name}</span>}
                  <Where at={there} />
                </span>
              </button>
            );
          })}
        </div>
      )}
    </>
  );
};

/** Where a player is in an event, in a word or two: out of it, their placing, or the set they are in or play next. */
const Where = ({ at: { event, entry } }: { at: PlayerEntry }) => {
  if (entry.out) {
    return <span className={styles.problem}>{Messages.dq()}</span>;
  }
  if (entry.place != null) {
    return <span>{Messages.place(entry.place)}</span>;
  }
  const { now } = playerRun(event, entry);
  if (now) {
    return (
      <>
        <SetStateIcon set={now} size={13} />
        <span className={find.whereRound}>{setRoundName(event, now)}</span>
      </>
    );
  }
  return event.state === "check-in" && entry.checkedIn ? (
    <CheckRoundedIcon className={styles.ok} style={{ fontSize: 15 }} aria-label={Messages.checkedIn()} />
  ) : null;
};
