import AddIcon from "@mui/icons-material/Add";
import CheckIcon from "@mui/icons-material/Check";
import ContentCopyIcon from "@mui/icons-material/ContentCopy";
import PlaylistAddIcon from "@mui/icons-material/PlaylistAdd";
import PlaylistAddCheckIcon from "@mui/icons-material/PlaylistAddCheck";
import QueueMusicIcon from "@mui/icons-material/QueueMusic";
import Button from "@mui/material/Button";
import Checkbox from "@mui/material/Checkbox";
import IconButton from "@mui/material/IconButton";
import InputAdornment from "@mui/material/InputAdornment";
import Popover from "@mui/material/Popover";
import TextField from "@mui/material/TextField";
import Tooltip from "@mui/material/Tooltip";
import type { MusicPlaylist, MusicSong, MusicState } from "@music/types";
import { clsx } from "clsx";
import { useState } from "react";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { changeMusic, changePlaylist, freePlaylistName, newPlaylistName, openPlaylist } from "./music_store";

/** How much of what the menu is for a playlist has. */
type Has = "all" | "some" | "none";

/** From this many playlists on, the menu has a search. */
const MANY = 8;

type Props = {
  anchor: HTMLElement | null;
  playlists: MusicPlaylist[];
  has: (p: MusicPlaylist) => Has;
  onSet: (p: MusicPlaylist, on: boolean) => void;
  onCreate: (name: string) => void;
  /** Makes one of the songs that are there. */
  onCopy?: () => void;
  onClose: () => void;
};

/** The playlists with a tick each, and a new one. It stays open, for several. */
const PlaylistMenu = ({ anchor, onClose, ...rest }: Props) => (
  <Popover
    open={anchor !== null}
    anchorEl={anchor}
    onClose={onClose}
    anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
    transformOrigin={{ vertical: "top", horizontal: "right" }}
  >
    <Playlists {...rest} />
  </Popover>
);

const Playlists = ({ playlists, has, onSet, onCreate, onCopy }: Omit<Props, "anchor" | "onClose">) => {
  const [search, setSearch] = useState("");
  // (Without any there is only one thing to do here.)
  const [name, setName] = useState<string | null>(playlists.length === 0 ? newPlaylistName(playlists) : null);
  const words = search.trim().toLowerCase();
  const create = () => {
    if (name?.trim()) {
      setName(null);
      onCreate(name.trim());
    }
  };
  return (
    <div className={styles.menu} data-testid="music-playlist-menu">
      {name === null ? (
        <button type="button" className={styles.menuNew} onClick={() => setName(newPlaylistName(playlists))}>
          <AddIcon fontSize="small" />
          {Messages.newPlaylist()}
        </button>
      ) : (
        <TextField
          variant="outlined"
          size="small"
          className={styles.field}
          autoFocus={true}
          inputProps={{ "aria-label": Messages.newPlaylist() }}
          value={name}
          onFocus={(e) => e.target.select()}
          onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && create()}
          InputProps={{
            endAdornment: (
              <InputAdornment position="end">
                <IconButton
                  size="small"
                  edge="end"
                  aria-label={Messages.add()}
                  disabled={!name.trim()}
                  onClick={create}
                >
                  <CheckIcon fontSize="small" />
                </IconButton>
              </InputAdornment>
            ),
          }}
        />
      )}
      {onCopy && (
        <button type="button" className={styles.menuNew} onClick={onCopy}>
          <ContentCopyIcon fontSize="small" />
          {Messages.copyToPlaylist()}
        </button>
      )}
      {playlists.length >= MANY && (
        <TextField
          variant="outlined"
          size="small"
          className={styles.field}
          placeholder={Messages.search()}
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
      )}
      <div className={styles.menuRows}>
        {playlists
          .filter((p) => p.name.toLowerCase().includes(words))
          .map((p) => (
            <label key={p.id} className={styles.menuRow}>
              <Checkbox
                size="small"
                checked={has(p) === "all"}
                indeterminate={has(p) === "some"}
                onChange={() => onSet(p, has(p) !== "all")}
                inputProps={{ "aria-label": p.name }}
              />
              <span>{p.name}</span>
              <em>{p.songs.length}</em>
            </label>
          ))}
      </div>
    </div>
  );
};

/** The playlists that one of the player's songs is in. */
export const SongPlaylists = ({ state, song }: { state: MusicState; song: MusicSong }) => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const inOnes = state.playlists.filter((p) => p.songs.includes(song.id));
  return (
    <>
      <Tooltip title={inOnes.map((p) => p.name).join(", ") || Messages.playlists()}>
        <IconButton
          size="small"
          className={clsx(inOnes.length > 0 && styles.inList)}
          aria-label={`${Messages.playlists()}: ${song.name}`}
          onClick={(e) => setAnchor(e.currentTarget)}
        >
          {inOnes.length > 0 ? <PlaylistAddCheckIcon fontSize="small" /> : <PlaylistAddIcon fontSize="small" />}
        </IconButton>
      </Tooltip>
      <PlaylistMenu
        anchor={anchor}
        playlists={state.playlists}
        has={(p) => (p.songs.includes(song.id) ? "all" : "none")}
        onSet={(p, on) => void changePlaylist({ op: on ? "add" : "take", id: p.id, songs: [song.id] })}
        onCreate={(name) => void changePlaylist({ op: "create", name, songs: [song.id] })}
        onClose={() => setAnchor(null)}
      />
    </>
  );
};

type StageProps = {
  state: MusicState;
  lists: string[];
  /** The open stage's songs, and the name of a playlist of them. */
  copy?: { name: string; songs: string[] };
  onOpen?: (open: boolean) => void;
};

/** The playlists on `lists`: those of the ticked stages, or of the open one. */
export const StagePlaylists = ({ state, lists, copy, onOpen }: StageProps) => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const open = (at: HTMLElement | null) => {
    setAnchor(at);
    onOpen?.(at !== null);
  };
  const has = (p: MusicPlaylist): Has => {
    const n = lists.filter((l) => state.lists[l].playlists.includes(p.id)).length;
    return n === 0 ? "none" : n === lists.length ? "all" : "some";
  };
  return (
    <>
      <Button
        size="small"
        variant="outlined"
        startIcon={<QueueMusicIcon />}
        onClick={(e) => open(e.currentTarget)}
        data-testid="music-stage-playlists"
      >
        {Messages.playlists()}
      </Button>
      <PlaylistMenu
        anchor={anchor}
        playlists={state.playlists}
        has={has}
        onSet={(p, on) => void changeMusic({ op: "playlist", lists, id: p.id, on })}
        onCreate={async (name) => {
          const made = await changePlaylist({ op: "create", name, songs: [] });
          if (made && (await changeMusic({ op: "playlist", lists, id: made.id, on: true }))) {
            // (To its page, for its songs.)
            openPlaylist(made.id);
          }
        }}
        onCopy={
          copy && copy.songs.length > 0
            ? async () => {
                const name = freePlaylistName(state.playlists, copy.name);
                const made = await changePlaylist({ op: "create", name, songs: copy.songs });
                if (made) {
                  // (To its page, where it can be renamed. The stage keeps its songs as they are.)
                  openPlaylist(made.id);
                }
              }
            : undefined
        }
        onClose={() => open(null)}
      />
    </>
  );
};
