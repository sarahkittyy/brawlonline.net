import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import EditOutlinedIcon from "@mui/icons-material/EditOutlined";
import RepeatIcon from "@mui/icons-material/Repeat";
import IconButton from "@mui/material/IconButton";
import Switch from "@mui/material/Switch";
import Tooltip from "@mui/material/Tooltip";
import type { MusicArt, MusicSong, MusicState } from "@music/types";
import { clsx } from "clsx";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { changeMusic, clock, withSongs } from "./music_store";
import { PlayButton, Wave } from "./parts";
import { ImportButton, SONG_FILES_TEXT } from "./song_picker";
import type { Place } from "./stages";
import { pictureOf } from "./stages";

/** The places where a song of the player's is, on or off. */
export const placesWith = (state: MusicState, places: Place[], id: string) =>
  places.filter((p) => p.layouts.some((l) => state.lists[l.list].rows.some((r) => r.song === id)));

const MOST_PICTURES = 2;

type Props = {
  state: MusicState;
  art: MusicArt | null;
  places: Place[];
  search: string;
  onSong: (id: string) => void;
};

/** The player's own songs. */
export const CustomView = ({ state, art, places, search, onSong }: Props) => {
  const words = search.trim().toLowerCase();
  const songs = state.songs.filter((s) => `${s.name} ${s.author}`.toLowerCase().includes(words));
  return (
    <div className={styles.custom} data-testid="music-custom">
      {state.songs.length === 0 && (
        <div className={styles.drop}>
          <ImportButton onAdded={(ids) => ids.length === 1 && onSong(ids[0])} />
          <em>{SONG_FILES_TEXT}</em>
        </div>
      )}
      {state.songs.length > 0 && (
        <label className={styles.allSongs}>
          {Messages.all()}
          <Switch
            size="small"
            checked={!state.customOff}
            onChange={(_, on) => void changeMusic({ op: "customOff", off: !on })}
          />
        </label>
      )}
      {songs.map((s) => (
        <Song
          key={s.id}
          state={state}
          art={art}
          song={s}
          at={placesWith(state, places, s.id)}
          onOpen={() => onSong(s.id)}
        />
      ))}
    </div>
  );
};

type SongProps = { state: MusicState; art: MusicArt | null; song: MusicSong; at: Place[]; onOpen: () => void };

const Song = ({ state, art, song, at, onOpen }: SongProps) => (
  <div
    className={clsx(styles.song, (!song.on || state.customOff) && styles.songOff)}
    data-testid={`music-song-${song.id}`}
  >
    <PlayButton id={`c:${song.id}`} title={song.name} mine={true} build={state.build} />
    <button type="button" className={styles.songText} onClick={onOpen}>
      <b>{song.name}</b>
      <span>
        {song.author && `${song.author} · `}
        {clock(song.seconds)}
        {song.loop && <RepeatIcon fontSize="inherit" titleAccess={Messages.loop()} />}
      </span>
    </button>
    <div className={styles.smallWave}>
      <Wave song={song} count={60} />
    </div>
    <Tooltip title={at.map((p) => p.name).join(", ")}>
      <div className={styles.at}>
        {at.slice(0, MOST_PICTURES).map((p) => (
          <i key={p.id} style={{ backgroundImage: pictureOf(art, p) }} />
        ))}
        {at.length > MOST_PICTURES && <b>+{at.length - MOST_PICTURES}</b>}
      </div>
    </Tooltip>
    <Switch
      size="small"
      checked={song.on}
      disabled={state.customOff}
      onChange={(_, on) => void withSongs(() => window.launcher.music.editSong(song.id, { on }))}
      inputProps={{ "aria-label": song.name }}
    />
    <IconButton size="small" aria-label={`${Messages.edit()}: ${song.name}`} onClick={onOpen}>
      <EditOutlinedIcon fontSize="small" />
    </IconButton>
    <IconButton
      size="small"
      aria-label={`${Messages.remove()}: ${song.name}`}
      onClick={() => void withSongs(() => window.launcher.music.removeSong(song.id))}
    >
      <DeleteOutlineIcon fontSize="small" />
    </IconButton>
  </div>
);
