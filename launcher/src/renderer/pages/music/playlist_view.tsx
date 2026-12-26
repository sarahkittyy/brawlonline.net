import AddIcon from "@mui/icons-material/Add";
import ArrowBackIcon from "@mui/icons-material/ArrowBack";
import CloseIcon from "@mui/icons-material/Close";
import MusicNoteIcon from "@mui/icons-material/MusicNote";
import PlayArrowIcon from "@mui/icons-material/PlayArrow";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import TextField from "@mui/material/TextField";
import type { MusicArt, MusicPlaylist, MusicState } from "@music/types";
import { clsx } from "clsx";
import { useState } from "react";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { changeMusic, changePlaylist, clock, keyInPlaylist } from "./music_store";
import { PlayButton, QueueButton } from "./parts";
import { playTracks } from "./player";
import { amount, placesPlaying, RemovePlaylist, songsOf } from "./playlists_view";
import { trackOf } from "./queue";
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
  const tracks = songs.map((s) => trackOf(state.build, s.key, s.title, s.mine !== undefined));
  const rename = () => {
    const next = name.trim();
    if (next && next !== playlist.name) {
      void changePlaylist({ op: "rename", id: playlist.id, name: next });
    } else {
      setName(playlist.name);
    }
  };
  const put = (keys: string[], on: boolean) =>
    void changePlaylist({ op: on ? "add" : "take", id: playlist.id, songs: keys.map((k) => k.replace(/^c:/, "")) });
  const listed = new Set(playlist.songs.map(keyInPlaylist));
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
            {amount(songs)}
            <span className={styles.grow} />
            <Button
              size="small"
              variant="outlined"
              startIcon={<PlayArrowIcon />}
              disabled={songs.length === 0}
              onClick={() => playTracks(tracks)}
            >
              {Messages.play()}
            </Button>
            <Button size="small" variant="outlined" startIcon={<AddIcon />} onClick={() => setAdding(true)}>
              {Messages.add()}
            </Button>
          </div>
          {songs.map(({ key, title, mine }, i) => (
            <div
              key={key}
              className={clsx(styles.listSong, mine && (!mine.on || state.customOff) && styles.listSongOff)}
              data-testid={`music-listed-song-${key}`}
            >
              <PlayButton id={key} title={title} mine={mine !== undefined} build={state.build} />
              {mine ? (
                <button type="button" className={styles.songText} onClick={() => onSong(mine.id)}>
                  <b>{title}</b>
                  <span>
                    {mine.author && `${mine.author} · `}
                    {clock(mine.seconds)}
                  </span>
                </button>
              ) : (
                <div className={styles.songText}>
                  <b>{title}</b>
                </div>
              )}
              <QueueButton track={tracks[i]} />
              <IconButton size="small" aria-label={`${Messages.remove()}: ${title}`} onClick={() => put([key], false)}>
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
          has={new Set()}
          ticked={listed}
          onPick={(key) => put([key], !listed.has(key))}
          onImported={(ids) => ids.length > 0 && put(ids, true)}
          onClose={() => setAdding(false)}
        />
      )}
    </div>
  );
};
