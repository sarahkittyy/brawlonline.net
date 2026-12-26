import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import EditOutlinedIcon from "@mui/icons-material/EditOutlined";
import RepeatIcon from "@mui/icons-material/Repeat";
import IconButton from "@mui/material/IconButton";
import Switch from "@mui/material/Switch";
import type { MusicArt, MusicSong, MusicState } from "@music/types";
import { clsx } from "clsx";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { changeMusic, clock, withSongs } from "./music_store";
import { PlayButton, QueueButton, Wave } from "./parts";
import { SongPlaylists } from "./playlist_menu";
import { trackOf } from "./queue";
import { ImportButton, SONG_FILES_TEXT } from "./song_picker";
import { PlacePictures } from "./stage_picker";
import type { Place } from "./stages";
import { placesWith } from "./stages";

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
    <PlacePictures art={art} at={at} />
    <QueueButton track={trackOf(state.build, `c:${song.id}`, song.name, true)} />
    <SongPlaylists state={state} song={song} />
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
