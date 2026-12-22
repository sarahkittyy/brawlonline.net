import LooksOneOutlinedIcon from "@mui/icons-material/LooksOneOutlined";
import MusicNoteIcon from "@mui/icons-material/MusicNote";
import PersonIcon from "@mui/icons-material/Person";
import type { MusicArt, MusicState } from "@music/types";
import { clsx } from "clsx";
import { useState } from "react";

import styles from "./music_page.module.css";
import { playing } from "./music_store";
import { Mix, PlayButton, playKey } from "./parts";
import type { Place } from "./stages";
import { pictureOf } from "./stages";

type Props = { state: MusicState; art: MusicArt | null; places: Place[]; search: string; onOpen: (id: string) => void };

type CardProps = Pick<Props, "state" | "art"> & { place: Place; onOpen: () => void };

/** Every stage with how its songs share it; hovering one lists them. */
export const StagesView = ({ state, art, places, search, onOpen }: Props) => {
  const words = search.trim().toLowerCase();
  // (A song's name finds the stages it is on.)
  const shown = places.filter(
    (p) =>
      !words ||
      p.name.toLowerCase().includes(words) ||
      p.layouts.some((l) => state.lists[l.list].rows.some((r) => r.title.toLowerCase().includes(words))),
  );
  return (
    <div className={styles.grid} data-testid="music-stages">
      {shown.map((p) => (
        <StageCard key={p.id} state={state} art={art} place={p} onOpen={() => onOpen(p.id)} />
      ))}
    </div>
  );
};

const StageCard = ({ state, art, place, onOpen }: CardProps) => {
  const [peek, setPeek] = useState(false);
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
      className={clsx(styles.card, peek && styles.peeking)}
      data-testid={`music-stage-${place.id}`}
      onMouseEnter={() => setPeek(true)}
      onMouseLeave={() => setPeek(false)}
      onClick={onOpen}
    >
      <div className={styles.cardInner}>
        <div className={styles.picture} style={{ backgroundImage: picture }}>
          {songs.length === 1 && !peek && (
            <div className={clsx(styles.single, songs[0].row.song && styles.mineText)}>
              <LooksOneOutlinedIcon fontSize="inherit" />
              <span>{songs[0].row.title}</span>
            </div>
          )}
        </div>
        <button type="button" className={styles.cardName} onClick={onOpen}>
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
