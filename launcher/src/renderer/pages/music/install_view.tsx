import FavoriteBorderIcon from "@mui/icons-material/FavoriteBorder";
import LinkIcon from "@mui/icons-material/Link";
import OpenInNewIcon from "@mui/icons-material/OpenInNew";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import TextField from "@mui/material/TextField";
import ToggleButton from "@mui/material/ToggleButton";
import ToggleButtonGroup from "@mui/material/ToggleButtonGroup";
import type { MusicAdded, MusicListingItem, MusicState } from "@music/types";
import { useEffect, useState } from "react";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { setMusicError, withSongs } from "./music_store";
import { PlayButton } from "./parts";

type Props = { state: MusicState; search: string; onSong: (id: string) => void };

/** GameBanana's songs for Brawl: heard here before they are installed. */
export const InstallView = ({ state, search, onSong }: Props) => {
  const [items, setItems] = useState<MusicListingItem[] | null>(null);
  const [sort, setSort] = useState<"added" | "likes">("added");
  const [busy, setBusy] = useState<string | null>(null);
  const [url, setUrl] = useState("");

  useEffect(() => {
    let live = true;
    window.launcher.music
      .listing()
      .then((got) => live && setItems(got))
      .catch((e) => {
        if (live) {
          setItems([]);
          setMusicError(e);
        }
      });
    return () => {
      live = false;
    };
  }, []);

  const install = async (name: string, run: () => Promise<MusicAdded>) => {
    setBusy(name);
    const got = await withSongs(run);
    setBusy(null);
    if (got && got.refused.length > 0) {
      setMusicError(got.refused.join("\n"));
    }
    if (got?.added.length === 1) {
      onSong(got.added[0].id);
    }
    return got !== null;
  };

  const words = search.trim().toLowerCase();
  const pages = new Set(state.songs.map((s) => s.page));
  const shown = (items ?? [])
    .filter((i) => `${i.name} ${i.author}`.toLowerCase().includes(words))
    .sort((a, b) => b[sort] - a[sort]);
  return (
    <div className={styles.custom} data-testid="music-install">
      <div className={styles.actions}>
        <ToggleButtonGroup
          size="small"
          exclusive={true}
          value={sort}
          onChange={(_, v: typeof sort | null) => v && setSort(v)}
        >
          <ToggleButton value="added">{Messages.newest()}</ToggleButton>
          <ToggleButton value="likes" aria-label="♥">
            <FavoriteBorderIcon fontSize="small" />
          </ToggleButton>
        </ToggleButtonGroup>
        <span className={styles.grow} />
        <form
          className={styles.link}
          onSubmit={(e) => {
            e.preventDefault();
            void install("link", () => window.launcher.music.installLink(url.trim())).then((ok) => ok && setUrl(""));
          }}
        >
          <LinkIcon fontSize="small" />
          <TextField
            variant="outlined"
            size="small"
            className={styles.field}
            placeholder={Messages.link()}
            value={url}
            onChange={(e) => setUrl(e.target.value)}
          />
          <Button size="small" type="submit" disabled={!url.trim() || busy !== null}>
            {Messages.install()}
          </Button>
        </form>
      </div>
      {items === null && <CircularProgress className={styles.wait} />}
      {shown.map((i) => (
        <div key={i.id} className={styles.listed} data-testid={`music-listed-${i.id}`}>
          {i.preview ? (
            <PlayButton id={`p:${i.id}`} title={i.name} preview={i.preview} build={state.build} />
          ) : (
            <span className={styles.play} />
          )}
          <b title={i.name}>{i.name}</b>
          <span className={styles.by}>{i.author}</span>
          <span className={styles.likes}>
            <FavoriteBorderIcon fontSize="inherit" />
            {i.likes}
          </span>
          <IconButton
            size="small"
            title={Messages.openInBrowser()}
            aria-label={`${Messages.openInBrowser()}: ${i.name}`}
            onClick={() => void window.launcher.shell.openExternal(i.page)}
          >
            <OpenInNewIcon fontSize="small" />
          </IconButton>
          <Button
            size="small"
            className={styles.install}
            disabled={busy !== null || pages.has(i.page)}
            onClick={() => void install(String(i.id), () => window.launcher.music.install(i.id))}
          >
            {busy === String(i.id) ? (
              <CircularProgress size={18} />
            ) : pages.has(i.page) ? (
              Messages.installed()
            ) : (
              Messages.install()
            )}
          </Button>
        </div>
      ))}
    </div>
  );
};
