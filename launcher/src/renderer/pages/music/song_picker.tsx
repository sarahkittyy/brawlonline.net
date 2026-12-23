import AddIcon from "@mui/icons-material/Add";
import CheckIcon from "@mui/icons-material/Check";
import SearchIcon from "@mui/icons-material/Search";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import InputAdornment from "@mui/material/InputAdornment";
import TextField from "@mui/material/TextField";
import type { MusicState } from "@music/types";
import { clsx } from "clsx";
import { useMemo, useRef, useState } from "react";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { importSongs } from "./music_store";
import { PlayButton } from "./parts";

/** The sound files a song can come from (ppo-music audio.rs, and archives of them). */
export const SONGS = ".mp3,.wav,.ogg,.flac,.m4a,.aac,.brstm";
export const SONG_FILES = `${SONGS},.zip,.7z,.rar`;
export const SONG_FILES_TEXT = "MP3 · WAV · OGG · FLAC · M4A · BRSTM";

const MOST_SHOWN = 200;

export const pathsOf = (files: FileList | null | undefined) =>
  Array.from(files ?? []).map((f) => window.launcher.utils.getFilePath(f));

/** A button that imports songs from disk and hands on those added. */
export const ImportButton = ({ onAdded }: { onAdded?: (ids: string[]) => void }) => {
  const input = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  return (
    <>
      <Button
        size="small"
        variant="outlined"
        startIcon={<UploadFileOutlinedIcon />}
        disabled={busy}
        onClick={() => input.current?.click()}
        title={SONG_FILES_TEXT}
      >
        {Messages.importFile()}
      </Button>
      <input
        ref={input}
        type="file"
        accept={SONG_FILES}
        multiple={true}
        hidden={true}
        data-testid="music-import"
        onChange={(e) => {
          const paths = pathsOf(e.target.files);
          e.target.value = "";
          setBusy(true);
          void importSongs(paths)
            .then((songs) => onAdded?.(songs.map((s) => s.id)))
            .finally(() => setBusy(false));
        }}
      />
    </>
  );
};

type Props = {
  state: MusicState;
  title: string;
  /** Only the player's own (a song is replaced by one of those). */
  onlyMine?: boolean;
  /** Songs that are there already. */
  has: Set<string>;
  /** Several can be picked: those that are, picked again to be taken out. */
  ticked?: Set<string>;
  onPick: (key: string) => void;
  /** Songs imported here; else one alone is picked. */
  onImported?: (ids: string[]) => void;
  onClose: () => void;
  children?: React.ReactNode;
};

/** Picks a song: the player's own, then every song of the build. */
export const SongPicker = ({ state, title, onlyMine, has, ticked, onPick, onImported, onClose, children }: Props) => {
  const [search, setSearch] = useState("");
  const words = search.trim().toLowerCase();
  const mine = state.custom ? state.songs.map((s) => ({ key: `c:${s.id}`, title: s.name })) : [];
  const games = useMemo(() => {
    const all = new Map<string, string>();
    for (const { rows } of Object.values(state.lists)) {
      for (const r of rows) {
        // (A song that is in a list twice has a second key there, which no other list knows.)
        if (!r.key.startsWith("c:") && !r.key.includes("#")) {
          all.set(r.key, r.was ?? r.title);
        }
      }
    }
    return [...all].map(([key, name]) => ({ key, title: name })).sort((a, b) => a.title.localeCompare(b.title));
  }, [state.lists]);
  const section = (songs: { key: string; title: string }[], own: boolean) =>
    songs
      .filter((s) => !has.has(s.key) && s.title.toLowerCase().includes(words))
      .slice(0, MOST_SHOWN)
      .map((s) => (
        <div key={s.key} className={clsx(styles.pickRow, own && styles.mineText)}>
          <PlayButton id={s.key} title={s.title} mine={own} build={state.build} />
          <button type="button" aria-pressed={ticked?.has(s.key)} onClick={() => onPick(s.key)}>
            <span>{s.title}</span>
            {ticked?.has(s.key) ? <CheckIcon fontSize="small" /> : <AddIcon fontSize="small" />}
          </button>
        </div>
      ));
  return (
    <Dialog open={true} onClose={onClose} fullWidth={true} maxWidth="sm">
      <DialogTitle>{title}</DialogTitle>
      <DialogContent className={styles.picker}>
        {children}
        <TextField
          variant="outlined"
          size="small"
          className={styles.field}
          autoFocus={true}
          placeholder={Messages.search()}
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          InputProps={{
            startAdornment: (
              <InputAdornment position="start">
                <SearchIcon fontSize="small" />
              </InputAdornment>
            ),
          }}
        />
        <div className={styles.pickRows}>
          {section(mine, true)}
          {!onlyMine && section(games, false)}
        </div>
      </DialogContent>
      <DialogActions>
        {state.custom && <ImportButton onAdded={onImported ?? ((ids) => ids.length === 1 && onPick(`c:${ids[0]}`))} />}
        <span className={styles.grow} />
        <Button onClick={onClose}>{Messages.close()}</Button>
      </DialogActions>
    </Dialog>
  );
};
