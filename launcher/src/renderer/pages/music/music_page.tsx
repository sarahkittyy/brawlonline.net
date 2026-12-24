import FavoriteBorderIcon from "@mui/icons-material/FavoriteBorder";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { BuildSelect } from "../skins/build_select";
import { SearchBox } from "../skins/search_box";
import pageStyles from "../skins/skins_page.module.css";
import { useSkinsView } from "../skins/skins_store";
import { CustomView } from "./custom_view";
import { InstallView } from "./install_view";
import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import type { MusicView } from "./music_store";
import { loadMusic, setMusicError, songAdded, undoMusic, useMusic } from "./music_store";
import { PlayerBar } from "./parts";
import { stopPlayer } from "./player";
import { PlaylistView } from "./playlist_view";
import { PlaylistsView } from "./playlists_view";
import { SongView } from "./song_view";
import { StageView } from "./stage_view";
import { placesOf } from "./stages";
import { StagesView } from "./stages_view";

/**
 * The Skins page's Music tab (docs/design/music.md): which songs each stage of a build plays and how often, the player's
 * own songs and playlists of them, and GameBanana's. Changes are kept by the launcher (ppo-music) and are the game's from its next start. Songs
 * come in with the page's own import (skins_page.tsx).
 */

const VIEWS: { id: MusicView; label: () => string }[] = [
  { id: "stages", label: Messages.stages },
  { id: "songs", label: Messages.songs },
  { id: "playlists", label: Messages.playlists },
  { id: "install", label: Messages.install },
];

export const MusicPage = () => {
  const build = useSkinsView((s) => s.build);
  const { state, art, pending, error, view: picked, stage, playlist: listId, song: songId, search } = useMusic();
  const [sort, setSort] = useState<"added" | "likes">("added");

  useEffect(() => void loadMusic(build), [build]);
  useEffect(() => stopPlayer, []);
  useEffect(() => window.launcher.music.onAdded(() => void songAdded()), []);

  const places = useMemo(() => (state ? placesOf(state, Messages.menu(), Messages.waitingRoom()) : []), [state]);
  // (A build that can't play added songs has only its stages.)
  const views = state?.custom === false ? VIEWS.slice(0, 1) : VIEWS;
  const tab = views.some((v) => v.id === picked) ? picked : "stages";
  const place = tab === "stages" ? places.find((p) => p.id === stage) : undefined;
  const playlist = tab === "playlists" ? state?.playlists.find((p) => p.id === listId) : undefined;
  const song = state?.songs.find((s) => s.id === songId);
  const canUndo = tab !== "install" && Boolean(state?.undos);
  const openStage = (id: string | null) => useMusic.setState({ stage: id });
  const openSong = (id: string | null) => useMusic.setState({ song: id });

  // Each view opens at its top, and the stages where they were left.
  const view = useRef<HTMLDivElement>(null);
  const left = useRef(0);
  const inList = tab === "stages" && !place && !song;
  useLayoutEffect(() => {
    view.current?.scrollTo?.(0, inList ? left.current : 0);
  }, [inList, tab, stage, listId, songId]);

  return (
    <div className={styles.page} data-testid="music-page">
      <div className={pageStyles.filters}>
        <div className={pageStyles.seg}>
          {views.map(({ id, label }) => (
            <button
              key={id}
              type="button"
              aria-pressed={id === tab}
              // (The one that is on goes back to its start.)
              onClick={() => useMusic.setState({ view: id, stage: null, playlist: null, song: null, search: "" })}
              data-testid={`music-view-${id}`}
            >
              {label()}
            </button>
          ))}
        </div>
        {state && state.builds.length > 1 && (
          <BuildSelect
            value={build}
            builds={state.builds.filter((b) => b.id !== "pplus")}
            onChange={(id) => {
              stopPlayer();
              openStage(null);
              useSkinsView.getState().show({ build: id });
            }}
            testId="music-build"
          />
        )}
        <div className={styles.find}>
          <SearchBox
            value={search}
            onChange={(text) => useMusic.setState({ search: text, stage: null, playlist: null, song: null })}
          />
        </div>
        {tab === "install" && (
          <div className={pageStyles.seg}>
            <button type="button" aria-pressed={sort === "added"} onClick={() => setSort("added")}>
              {Messages.newest()}
            </button>
            <button type="button" aria-label="♥" aria-pressed={sort === "likes"} onClick={() => setSort("likes")}>
              <FavoriteBorderIcon />
            </button>
          </div>
        )}
      </div>
      {error && (
        <Alert severity="error" className={styles.error} onClose={() => setMusicError(null)}>
          {error}
        </Alert>
      )}
      {(pending || canUndo) && (
        <div className={styles.pending}>
          {Messages.nextStart()}
          {canUndo && (
            <Button size="small" onClick={undoMusic}>
              {Messages.undo()}
            </Button>
          )}
        </div>
      )}
      <div
        ref={view}
        className={styles.view}
        onScroll={(e) => {
          if (inList) {
            left.current = e.currentTarget.scrollTop;
          }
        }}
      >
        {!state ? (
          !error && <CircularProgress className={styles.wait} />
        ) : song ? (
          <SongView key={song.id} state={state} art={art} places={places} song={song} onBack={() => openSong(null)} />
        ) : place ? (
          <StageView
            key={place.id}
            state={state}
            art={art}
            place={place}
            onBack={() => openStage(null)}
            onSong={openSong}
          />
        ) : playlist ? (
          <PlaylistView
            key={playlist.id}
            state={state}
            art={art}
            places={places}
            playlist={playlist}
            onBack={() => useMusic.setState({ playlist: null })}
            onSong={openSong}
          />
        ) : tab === "stages" ? (
          <StagesView state={state} art={art} places={places} search={search} onOpen={openStage} />
        ) : tab === "songs" ? (
          <CustomView state={state} art={art} places={places} search={search} onSong={openSong} />
        ) : tab === "playlists" ? (
          <PlaylistsView state={state} art={art} places={places} search={search} />
        ) : (
          <InstallView state={state} search={search} sort={sort} onSong={openSong} />
        )}
      </div>
      <PlayerBar build={build} />
    </div>
  );
};
