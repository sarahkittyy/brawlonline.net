import AddIcon from "@mui/icons-material/Add";
import CheckIcon from "@mui/icons-material/Check";
import ExpandMoreIcon from "@mui/icons-material/ExpandMore";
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
import { useEffect, useMemo, useRef, useState } from "react";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { builtInSongs, importSongs, takeSong } from "./music_store";
import { PlayButton } from "./parts";

/** The sound files a song can come from (ppo-music audio.rs, and archives of them). */
export const SONGS = ".mp3,.wav,.ogg,.flac,.m4a,.aac,.brstm";
export const SONG_FILES = `${SONGS},.zip,.7z,.rar`;
export const SONG_FILES_TEXT = "MP3 · WAV · OGG · FLAC · M4A · BRSTM";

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

type PickSong = { key: string; title: string };
type OtherGame = { id: string; name: string; songs: PickSong[] };

/** A card song's file is written in more than one way in the games' lists. */
const sameFile = (key: string) => key.toLowerCase().replaceAll("\\", "/");

/** The songs on the cards of the player's other games: those that `state`'s has not, each under the first that has it.
 * They come in game by game, as each one's card is read. */
const useOtherGames = (state: MusicState): OtherGame[] => {
  const { build, custom } = state;
  const others = state.builds.filter((b) => custom && b.id !== build);
  const ids = others.map((b) => b.id).join();
  const [read, setRead] = useState<Record<string, PickSong[]>>({});
  useEffect(() => {
    let gone = false;
    for (const id of ids.split(",").filter(Boolean)) {
      void window.launcher.music
        .cardSongs(id)
        .then((songs) => !gone && setRead((r) => ({ ...r, [id]: songs })))
        // (A game whose card can't be read has no songs to offer.)
        .catch(() => undefined);
    }
    return () => {
      gone = true;
    };
  }, [ids]);
  return useMemo(() => {
    const known = new Set([...builtInSongs(state.lists).keys()].map(sameFile));
    const mine = new Set(state.songs.map((s) => s.name.toLowerCase()));
    return others.map(({ id, name }) => {
      const songs = (read[id] ?? [])
        .filter((s) => !known.has(sameFile(s.key)) && !mine.has(s.title.toLowerCase()))
        .sort((a, b) => a.title.localeCompare(b.title));
      songs.forEach((s) => known.add(sameFile(s.key)));
      return { id, name, songs };
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [read, ids, state.lists, state.songs]);
};

/** Picks a song: the player's own, then every song of the build, then those of the player's other games, which are
 * copied among the player's own. */
export const SongPicker = ({ state, title, onlyMine, has, ticked, onPick, onImported, onClose, children }: Props) => {
  const [search, setSearch] = useState("");
  const words = search.trim().toLowerCase();
  const mine = state.custom ? state.songs.map((s) => ({ key: `c:${s.id}`, title: s.name })) : [];
  const games = useMemo(
    () =>
      [...builtInSongs(state.lists)]
        .map(([key, name]) => ({ key, title: name }))
        .sort((a, b) => a.title.localeCompare(b.title)),
    [state.lists],
  );
  const others = useOtherGames(state);
  // The list that is open: the shown build's first.
  const [open, setOpen] = useState<string | null>(state.build);
  const [taking, setTaking] = useState(false);
  const take = async (game: string, key: string) => {
    setTaking(true);
    const song = await takeSong(game, key);
    setTaking(false);
    if (song) {
      (onImported ?? (([id]) => onPick(`c:${id}`)))([song.id]);
    }
  };
  const row = (key: string, title: string, own: boolean, from?: string) => (
    <div key={key} className={clsx(styles.pickRow, own && styles.mineText)}>
      <PlayButton id={key} title={title} mine={own} build={from ?? state.build} />
      <button
        type="button"
        aria-pressed={ticked?.has(key)}
        disabled={from !== undefined && taking}
        onClick={() => (from ? void take(from, key) : onPick(key))}
      >
        <span>{title}</span>
        {ticked?.has(key) ? <CheckIcon fontSize="small" /> : <AddIcon fontSize="small" />}
      </button>
    </div>
  );
  const found = (songs: { key: string; title: string }[]) =>
    songs.filter((s) => !has.has(s.key) && s.title.toLowerCase().includes(words));
  const own = found(mine);
  const groups = [
    { id: state.build, name: state.builds.find((b) => b.id === state.build)?.name ?? "", songs: onlyMine ? [] : games },
    ...others,
  ]
    .map((g) => ({ ...g, songs: found(g.songs) }))
    .filter((g) => g.songs.length > 0);
  // (Alone, the build's songs need no heading.)
  const headed = groups.some((g) => g.id !== state.build);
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
          {own.map((s) => row(s.key, s.title, true))}
          {!headed && own.length > 0 && groups.length > 0 && <hr />}
          {groups.map(({ id, name, songs }, i) => {
            const shown = !headed || open === id || words !== "";
            return [
              headed && (
                <button
                  key={id}
                  type="button"
                  className={styles.pickGame}
                  // (The games below stay in view under a long list.)
                  style={{ bottom: (groups.length - 1 - i) * 36 }}
                  aria-expanded={shown}
                  data-testid={`music-game-${id}`}
                  onClick={() => setOpen(open === id ? null : id)}
                >
                  <span>{name}</span>
                  <ExpandMoreIcon fontSize="small" />
                </button>
              ),
              shown && songs.map((s) => row(s.key, s.title, false, id === state.build ? undefined : id)),
            ];
          })}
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
