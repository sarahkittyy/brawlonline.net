import AddIcon from "@mui/icons-material/Add";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import EditOutlinedIcon from "@mui/icons-material/EditOutlined";
import MusicNoteIcon from "@mui/icons-material/MusicNote";
import QueueMusicIcon from "@mui/icons-material/QueueMusic";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import type { MusicArt, MusicPlaylist, MusicSong, MusicState } from "@music/types";
import { useState } from "react";

import { ConfirmationModal } from "@/components/confirmation_modal/confirmation_modal";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { builtInSongs, changePlaylist, clock, keyInPlaylist, newPlaylistName, openPlaylist } from "./music_store";
import { PlacePictures } from "./stage_picker";
import type { Place } from "./stages";

/** The places that have the playlist, on some layout. */
export const placesPlaying = (state: MusicState, places: Place[], id: string) =>
  places.filter((p) => p.layouts.some((l) => state.lists[l.list].playlists.includes(id)));

/** `mine`: it is one of the player's. */
type Listed = { key: string; title: string; mine?: MusicSong };

/** A playlist's songs, in the order they were added, without the built-in ones that this game has not. */
export const songsOf = (state: MusicState, playlist: MusicPlaylist): Listed[] => {
  const builtIn = builtInSongs(state.lists);
  return playlist.songs.flatMap((song): Listed[] => {
    const key = keyInPlaylist(song);
    const mine = state.songs.find((s) => s.id === song);
    const title = mine?.name ?? builtIn.get(key);
    return title === undefined ? [] : [{ key, title, mine }];
  });
};

/** How many songs, and how long they are when all are the player's (a built-in one's length is not known). */
export const amount = (songs: Listed[]): string => {
  const known = songs.flatMap((s) => s.mine ?? []);
  const time = clock(known.reduce((a, s) => a + s.seconds, 0));
  return known.length < songs.length ? `${songs.length}` : `${songs.length} · ${time}`;
};

/** A button that removes a playlist; one with songs in it is asked about. */
export const RemovePlaylist = ({ playlist }: { playlist: MusicPlaylist }) => {
  const [asking, setAsking] = useState(false);
  const remove = () => void changePlaylist({ op: "remove", id: playlist.id });
  return (
    <>
      <IconButton
        size="small"
        aria-label={`${Messages.remove()}: ${playlist.name}`}
        onClick={() => (playlist.songs.length > 0 ? setAsking(true) : remove())}
      >
        <DeleteOutlineIcon fontSize="small" />
      </IconButton>
      <ConfirmationModal
        open={asking}
        title={`${Messages.remove()}: ${playlist.name}`}
        confirmText={Messages.remove()}
        onClose={() => setAsking(false)}
        onSubmit={remove}
      />
    </>
  );
};

type Props = { state: MusicState; art: MusicArt | null; places: Place[]; search: string };

/** The player's playlists. */
export const PlaylistsView = ({ state, art, places, search }: Props) => {
  const words = search.trim().toLowerCase();
  // (A song's name finds the playlists it is in.)
  const shown = state.playlists.filter((p) =>
    [p.name, ...songsOf(state, p).map((s) => s.title)].some((n) => n.toLowerCase().includes(words)),
  );
  const create = async () => {
    const made = await changePlaylist({ op: "create", name: newPlaylistName(state.playlists), songs: [] });
    if (made) {
      openPlaylist(made.id);
    }
  };
  const button = (
    <Button size="small" variant="outlined" startIcon={<AddIcon />} onClick={() => void create()}>
      {Messages.newPlaylist()}
    </Button>
  );
  return (
    <div className={styles.custom} data-testid="music-playlists">
      <div className={state.playlists.length === 0 ? styles.drop : styles.newList}>{button}</div>
      {shown.map((p) => {
        const songs = songsOf(state, p);
        return (
          <div key={p.id} className={styles.song} data-testid={`music-playlist-${p.id}`}>
            <span className={styles.listIcon}>
              <QueueMusicIcon />
            </span>
            <button type="button" className={styles.songText} onClick={() => openPlaylist(p.id)}>
              <b>{p.name}</b>
              <span>
                <MusicNoteIcon fontSize="inherit" />
                {amount(songs)}
              </span>
            </button>
            <PlacePictures art={art} at={placesPlaying(state, places, p.id)} />
            <IconButton size="small" aria-label={`${Messages.edit()}: ${p.name}`} onClick={() => openPlaylist(p.id)}>
              <EditOutlinedIcon fontSize="small" />
            </IconButton>
            <RemovePlaylist playlist={p} />
          </div>
        );
      })}
    </div>
  );
};
