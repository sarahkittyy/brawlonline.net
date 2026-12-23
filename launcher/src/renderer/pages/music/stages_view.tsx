import AddIcon from "@mui/icons-material/Add";
import BalanceIcon from "@mui/icons-material/Balance";
import CloseIcon from "@mui/icons-material/Close";
import LooksOneOutlinedIcon from "@mui/icons-material/LooksOneOutlined";
import MusicNoteIcon from "@mui/icons-material/MusicNote";
import PersonIcon from "@mui/icons-material/Person";
import RestartAltIcon from "@mui/icons-material/RestartAlt";
import Button from "@mui/material/Button";
import Checkbox from "@mui/material/Checkbox";
import IconButton from "@mui/material/IconButton";
import type { MusicArt, MusicState } from "@music/types";
import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { changeMusic, playing } from "./music_store";
import { Mix, PlayButton, playKey } from "./parts";
import { SongPicker } from "./song_picker";
import type { Place } from "./stages";
import { listsOf, MENU, pictureOf } from "./stages";

type Props = { state: MusicState; art: MusicArt | null; places: Place[]; search: string; onOpen: (id: string) => void };

type CardProps = Pick<Props, "state" | "art"> & {
  place: Place;
  ticked: boolean;
  /** Some stage is ticked: a click ticks the others instead of opening them. */
  ticking: boolean;
  onOpen: () => void;
  onTick: (range: boolean) => void;
};

/**
 * Every stage with how its songs share it; hovering one lists them. Ticked ones (all layouts of each) are changed
 * together by the bar over them.
 */
export const StagesView = ({ state, art, places, search, onOpen }: Props) => {
  const words = search.trim().toLowerCase();
  // (A song's name finds the stages it is on.)
  const shown = places.filter(
    (p) =>
      !words ||
      p.name.toLowerCase().includes(words) ||
      p.layouts.some((l) => state.lists[l.list].rows.some((r) => r.title.toLowerCase().includes(words))),
  );
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set());
  const [picking, setPicking] = useState<"one" | "add" | null>(null);
  // (Where a range ticked with Shift starts.)
  const last = useRef<string | null>(null);
  const chosen = places.filter((p) => ticked.has(p.id));
  const lists = listsOf(chosen);
  // (The menus are no stage: All leaves them as they are.)
  const stages = shown.filter((p) => p.id !== MENU);
  const allTicked = stages.length > 0 && stages.every((p) => ticked.has(p.id));

  const tick = (ids: string[], on: boolean) =>
    setTicked((was) => new Set(on ? [...was, ...ids] : [...was].filter((id) => !ids.includes(id))));
  const tickCard = (id: string, range: boolean) => {
    const ids = shown.map((p) => p.id);
    const from = range && last.current !== null ? ids.indexOf(last.current) : -1;
    const to = ids.indexOf(id);
    tick(from < 0 ? [id] : ids.slice(Math.min(from, to), Math.max(from, to) + 1), !ticked.has(id));
    last.current = id;
  };

  const ticking = chosen.length > 0;
  useEffect(() => {
    if (!ticking || picking) {
      return undefined;
    }
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && !e.defaultPrevented && setTicked(new Set());
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [ticking, picking]);

  const pick = (key: string | null) => {
    setPicking(null);
    void changeMusic(picking === "add" && key !== null ? { op: "add", lists, key } : { op: "one", lists, key });
  };
  // Not offered: to add, a song that all of them have; to play alone, one of the player's that is off.
  const has = () =>
    new Set(
      picking === "add"
        ? state.lists[lists[0]].rows
            .map((r) => r.key)
            .filter((k) => lists.every((l) => state.lists[l].rows.some((r) => r.key === k)))
        : state.songs.filter((s) => !s.on || state.customOff).map((s) => `c:${s.id}`),
    );

  return (
    <>
      <div className={styles.bulk} data-testid="music-bulk">
        <label>
          <Checkbox
            size="small"
            checked={allTicked}
            indeterminate={ticking && !allTicked}
            disabled={stages.length === 0}
            onChange={() =>
              tick(
                stages.map((p) => p.id),
                !allTicked,
              )
            }
          />
          {Messages.all()}
        </label>
        {ticking && (
          <>
            <IconButton size="small" aria-label={Messages.cancel()} onClick={() => setTicked(new Set())}>
              <CloseIcon fontSize="small" />
            </IconButton>
            <b data-testid="music-ticked">{chosen.length}</b>
          </>
        )}
        <span className={styles.grow} />
        <Button
          size="small"
          variant="contained"
          startIcon={<LooksOneOutlinedIcon />}
          disabled={!ticking}
          onClick={() => setPicking("one")}
        >
          {Messages.oneTrack()}
        </Button>
        <Button
          size="small"
          variant="outlined"
          startIcon={<AddIcon />}
          disabled={!ticking}
          onClick={() => setPicking("add")}
        >
          {Messages.add()}
        </Button>
        <Button
          size="small"
          variant="outlined"
          startIcon={<BalanceIcon />}
          disabled={!ticking}
          onClick={() => void changeMusic({ op: "balance", lists })}
        >
          {Messages.balance()}
        </Button>
        <Button
          size="small"
          variant="outlined"
          startIcon={<RestartAltIcon />}
          disabled={!lists.some((l) => state.lists[l].changed)}
          onClick={() => void changeMusic({ op: "reset", lists })}
        >
          {Messages.reset()}
        </Button>
      </div>
      <div className={clsx(styles.grid, ticking && styles.ticking)} data-testid="music-stages">
        {shown.map((p) => (
          <StageCard
            key={p.id}
            state={state}
            art={art}
            place={p}
            ticked={ticked.has(p.id)}
            ticking={ticking}
            onOpen={() => onOpen(p.id)}
            onTick={(range) => tickCard(p.id, range)}
          />
        ))}
      </div>
      {picking && (
        <SongPicker
          state={state}
          title={`${picking === "one" ? Messages.oneTrack() : Messages.add()} (${chosen.length})`}
          has={has()}
          onPick={pick}
          onClose={() => setPicking(null)}
        >
          {picking === "one" && lists.some((l) => state.lists[l].one !== null) && (
            <Button size="small" variant="outlined" onClick={() => pick(null)}>
              {Messages.off()}
            </Button>
          )}
        </SongPicker>
      )}
    </>
  );
};

const StageCard = ({ state, art, place, ticked, ticking, onOpen, onTick }: CardProps) => {
  const [hovered, setHovered] = useState(false);
  // (No card grows over the others while they are being ticked.)
  const peek = hovered && !ticking;
  const { rows, one } = state.lists[place.layouts[0].list];
  const songs = playing(rows, one);
  const mine = new Set(
    place.layouts
      .flatMap((l) => playing(state.lists[l.list].rows, state.lists[l.list].one))
      .flatMap(({ row }) => row.song ?? []),
  );
  const picture = pictureOf(art, place);
  return (
    <div
      className={clsx(styles.card, peek && styles.peeking, ticked && styles.ticked)}
      data-testid={`music-stage-${place.id}`}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onClick={(e) => (ticking ? onTick(e.shiftKey) : onOpen())}
    >
      <div className={styles.cardInner}>
        <div className={styles.picture} style={{ backgroundImage: picture }}>
          <Checkbox
            size="small"
            className={styles.tick}
            checked={ticked}
            inputProps={{ "aria-label": place.name }}
            onClick={(e) => {
              e.stopPropagation();
              onTick(e.shiftKey);
            }}
          />
          {songs.length === 1 && !peek && (
            <div className={clsx(styles.single, songs[0].row.song && styles.mineText)}>
              <LooksOneOutlinedIcon fontSize="inherit" />
              <span>{songs[0].row.title}</span>
            </div>
          )}
        </div>
        <button type="button" className={styles.cardName}>
          <span>{place.name}</span>
          {mine.size > 0 && (
            <em className={styles.mineText}>
              <PersonIcon fontSize="inherit" />
              {mine.size}
            </em>
          )}
          <em>
            <MusicNoteIcon fontSize="inherit" />
            {songs.length}
          </em>
        </button>
        {peek ? (
          <div className={styles.peekRows}>
            {songs.map(({ row, chance }) => (
              <div key={row.key} className={clsx(styles.peekRow, row.song && styles.mineText)}>
                <PlayButton id={playKey(row)} title={row.title} mine={Boolean(row.song)} build={state.build} />
                <span>{row.title}</span>
                <em>{Math.round(chance * 100)}%</em>
              </div>
            ))}
          </div>
        ) : (
          <Mix rows={rows} one={one} />
        )}
      </div>
    </div>
  );
};
