import FavoriteBorderIcon from "@mui/icons-material/FavoriteBorder";
import PersonIcon from "@mui/icons-material/Person";
import RestartAltIcon from "@mui/icons-material/RestartAlt";
import UndoIcon from "@mui/icons-material/Undo";
import Alert from "@mui/material/Alert";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Switch from "@mui/material/Switch";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { ConfirmationModal } from "@/components/confirmation_modal/confirmation_modal";

import { BuildSelect } from "../skins/build_select";
import { SearchBox } from "../skins/search_box";
import pageStyles from "../skins/skins_page.module.css";
import { useSkinsView } from "../skins/skins_store";
import { CustomView } from "./custom_view";
import { InstallView } from "./install_view";
import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import type { MusicView } from "./music_store";
import { changeMusic, loadMusic, setMusicError, undoMusic, useMusic } from "./music_store";
import { PlayerBar } from "./parts";
import { stopPlayer } from "./player";
import { SongView } from "./song_view";
import { StageView } from "./stage_view";
import { placesOf } from "./stages";
import { StagesView } from "./stages_view";

/**
 * The Skins page's Music tab (docs/design/music.md): which songs each stage of a build plays and how often, the player's
 * own songs, and GameBanana's. Changes are kept by the launcher (ppo-music) and are the game's from its next start. Songs
 * come in with the page's own import (skins_page.tsx).
 */

const VIEWS: { id: MusicView; label: () => string }[] = [
  { id: "stages", label: Messages.stages },
  { id: "custom", label: Messages.custom },
  { id: "install", label: Messages.install },
];

export const MusicPage = () => {
  const build = useSkinsView((s) => s.build);
  const { state, art, pending, error, view: picked, stage, song: songId, search } = useMusic();
  const [sort, setSort] = useState<"added" | "likes">("added");
  const [resetting, setResetting] = useState(false);

  useEffect(() => void loadMusic(build), [build]);
  useEffect(() => stopPlayer, []);

  const places = useMemo(() => (state ? placesOf(state, Messages.menu()) : []), [state]);
  // (A build that can't play added songs has only its stages.)
  const views = state?.custom === false ? VIEWS.slice(0, 1) : VIEWS;
  const tab = views.some((v) => v.id === picked) ? picked : "stages";
  const place = tab === "stages" ? places.find((p) => p.id === stage) : undefined;
  const song = state?.songs.find((s) => s.id === songId);
  const openStage = (id: string | null) => useMusic.setState({ stage: id });
  const openSong = (id: string | null) => useMusic.setState({ song: id });

  // Each view opens at its top, and the stages where they were left.
  const view = useRef<HTMLDivElement>(null);
  const left = useRef(0);
  const inList = tab === "stages" && !place && !song;
  useLayoutEffect(() => {
    view.current?.scrollTo?.(0, inList ? left.current : 0);
  }, [inList, tab, stage, songId]);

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
              onClick={() => useMusic.setState({ view: id, stage: null, song: null, search: "" })}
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
          <SearchBox value={search} onChange={(text) => useMusic.setState({ search: text, stage: null, song: null })} />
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
        {state?.custom && tab !== "install" && (
          <label className={styles.customSwitch} title={Messages.custom()}>
            <PersonIcon fontSize="small" />
            <Switch
              size="small"
              checked={!state.customOff}
              inputProps={{ "aria-label": Messages.custom() }}
              onChange={(_, on) => void changeMusic({ op: "customOff", off: !on })}
            />
          </label>
        )}
        {tab !== "install" && (
          <div className={styles.changes}>
            <IconButton
              size="small"
              title={Messages.undo()}
              aria-label={Messages.undo()}
              disabled={!state?.undos}
              onClick={undoMusic}
            >
              <UndoIcon fontSize="small" />
            </IconButton>
            <IconButton
              size="small"
              title={Messages.resetToDefault()}
              aria-label={Messages.resetToDefault()}
              disabled={!state || !Object.values(state.lists).some((l) => l.changed)}
              onClick={() => setResetting(true)}
            >
              <RestartAltIcon fontSize="small" />
            </IconButton>
          </div>
        )}
      </div>
      {error && (
        <Alert severity="error" className={styles.error} onClose={() => setMusicError(null)}>
          {error}
        </Alert>
      )}
      {pending && <div className={styles.pending}>{Messages.nextStart()}</div>}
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
        ) : tab === "stages" ? (
          <StagesView state={state} art={art} places={places} search={search} onOpen={openStage} />
        ) : tab === "custom" ? (
          <CustomView state={state} art={art} places={places} search={search} onSong={openSong} />
        ) : (
          <InstallView state={state} search={search} sort={sort} onSong={openSong} />
        )}
      </div>
      <PlayerBar build={build} />
      <ConfirmationModal
        open={resetting}
        title={Messages.resetToDefault()}
        confirmText={Messages.reset()}
        onClose={() => setResetting(false)}
        onSubmit={() => void changeMusic({ op: "resetAll" })}
      />
    </div>
  );
};
