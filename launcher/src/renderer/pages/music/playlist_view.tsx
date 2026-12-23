import AddIcon from "@mui/icons-material/Add";
import ArrowBackIcon from "@mui/icons-material/ArrowBack";
import CloseIcon from "@mui/icons-material/Close";
import MusicNoteIcon from "@mui/icons-material/MusicNote";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import TextField from "@mui/material/TextField";
import type { MusicArt, MusicPlaylist, MusicState } from "@music/types";
import { clsx } from "clsx";
import { useState } from "react";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { changeMusic, changePlaylist, clock } from "./music_store";
import { PlayButton } from "./parts";
import { placesPlaying, RemovePlaylist, songsOf } from "./playlists_view";
import { SongPicker } from "./song_picker";
import { StagePicker } from "./stage_picker";
import type { Place } from "./stages";

type Props = {
  state: MusicState;
  art: MusicArt | null;
  places: Place[];
  playlist: MusicPlaylist;
  onBack: () => void;
  onSong: (id: string) => void;
};

/** One playlist: its name, its songs, and the stages it is on. */
export const PlaylistView = ({ state, art, places, playlist, onBack, onSong }: Props) => {
  const [name, setName] = useState(playlist.name);
  const [adding, setAdding] = useState(false);
  const songs = songsOf(state, playlist);
  const rename = () => {
    const next = name.trim();
    if (next && next !== playlist.name) {
      void changePlaylist({ op: "rename", id: playlist.id, name: next });
    } else {
      setName(playlist.name);
    }
  };
  const put = (ids: string[], on: boolean) =>
    void changePlaylist({ op: on ? "add" : "take", id: playlist.id, songs: ids });
  return (
    <div className={styles.songPage} data-testid="music-playlist-page">
      <div className={styles.songHead}>
        <IconButton size="small" aria-label={Messages.back()} onClick={onBack}>
          <ArrowBackIcon fontSize="small" />
        </IconButton>
        <TextField
          variant="outlined"
          size="small"
          fullWidth={true}
          className={styles.field}
          // (A new one is named first.)
          autoFocus={playlist.songs.length === 0}
          onFocus={(e) => playlist.songs.length === 0 && e.target.select()}
          inputProps={{ "aria-label": Messages.name() }}
          value={name}
          onChange={(e) => setName(e.target.value)}
          onBlur={rename}
          onKeyDown={(e) => e.key === "Enter" && rename()}
        />
        <RemovePlaylist playlist={playlist} />
      </div>
      <div className={styles.halves}>
        <div>
          <div className={styles.label}>
            <MusicNoteIcon fontSize="small" />
            {songs.length} · {clock(songs.reduce((a, s) => a + s.seconds, 0))}
            <span className={styles.grow} />
            <Button size="small" variant="outlined" startIcon={<AddIcon />} onClick={() => setAdding(true)}>
              {Messages.add()}
            </Button>
          </div>
          {songs.map((s) => (
            <div
              key={s.id}
              className={clsx(styles.listSong, (!s.on || state.customOff) && styles.listSongOff)}
              data-testid={`music-listed-song-${s.id}`}
            >
              <PlayButton id={`c:${s.id}`} title={s.name} mine={true} build={state.build} />
              <button type="button" className={styles.songText} onClick={() => onSong(s.id)}>
                <b>{s.name}</b>
                <span>
                  {s.author && `${s.author} · `}
                  {clock(s.seconds)}
                </span>
              </button>
              <IconButton
                size="small"
                aria-label={`${Messages.remove()}: ${s.name}`}
                onClick={() => put([s.id], false)}
              >
                <CloseIcon fontSize="small" />
              </IconButton>
            </div>
          ))}
        </div>
        {state.custom && (
          <div>
            <StagePicker
              art={art}
              places={places}
              on={new Set(placesPlaying(state, places, playlist.id).map((p) => p.id))}
              onSet={(lists, on) => void changeMusic({ op: "playlist", lists, id: playlist.id, on })}
            />
          </div>
        )}
      </div>
      {adding && (
        <SongPicker
          state={state}
          title={`${Messages.add()}: ${playlist.name}`}
          onlyMine={true}
          has={new Set()}
          ticked={new Set(playlist.songs.map((id) => `c:${id}`))}
          onPick={(key) => put([key.slice(2)], !playlist.songs.includes(key.slice(2)))}
          onImported={(ids) => ids.length > 0 && put(ids, true)}
          onClose={() => setAdding(false)}
        />
      )}
    </div>
  );
};
