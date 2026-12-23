import FavoriteBorderIcon from "@mui/icons-material/FavoriteBorder";
import OpenInNewIcon from "@mui/icons-material/OpenInNew";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { MusicListingItem, MusicState } from "@music/types";
import { useEffect, useState } from "react";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { setMusicError, withSongs } from "./music_store";
import { PlayButton } from "./parts";

type Sort = "added" | "likes";

type Props = { state: MusicState; search: string; sort: Sort; onSong: (id: string) => void };

/** GameBanana's songs for Brawl: heard here before they are installed. */
export const InstallView = ({ state, search, sort, onSong }: Props) => {
  const [items, setItems] = useState<MusicListingItem[] | null>(null);
  const [busy, setBusy] = useState<number | null>(null);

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

  const install = async (id: number) => {
    setBusy(id);
    const got = await withSongs(() => window.launcher.music.install(id));
    setBusy(null);
    if (got && got.refused.length > 0) {
      setMusicError(got.refused.join("\n"));
    }
    if (got?.added.length === 1) {
      onSong(got.added[0].id);
    }
  };

  const words = search.trim().toLowerCase();
  const pages = new Set(state.songs.map((s) => s.page));
  const shown = (items ?? [])
    .filter((i) => `${i.name} ${i.author}`.toLowerCase().includes(words))
    .sort((a, b) => b[sort] - a[sort]);
  return (
    <div className={styles.custom} data-testid="music-install">
      {items === null && <CircularProgress className={styles.wait} />}
      {shown.map((i) => (
        <div key={i.id} className={styles.listed} data-testid={`music-listed-${i.id}`}>
          {i.preview ? (
            <PlayButton id={`p:${i.id}`} title={i.name} preview={i.preview} build={state.build} />
          ) : (
            <span className={styles.play} />
          )}
          <Tooltip title={i.name}>
            <b>{i.name}</b>
          </Tooltip>
          <span className={styles.by}>{i.author}</span>
          <span className={styles.likes}>
            <FavoriteBorderIcon fontSize="inherit" />
            {i.likes}
          </span>
          <Tooltip title={Messages.openInBrowser()}>
            <IconButton
              size="small"
              aria-label={`${Messages.openInBrowser()}: ${i.name}`}
              onClick={() => void window.launcher.shell.openExternal(i.page)}
            >
              <OpenInNewIcon fontSize="small" />
            </IconButton>
          </Tooltip>
          <Button
            size="small"
            className={styles.install}
            disabled={busy !== null || pages.has(i.page)}
            onClick={() => void install(i.id)}
          >
            {busy === i.id ? (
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
