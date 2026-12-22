import PersonIcon from "@mui/icons-material/Person";
import RestartAltIcon from "@mui/icons-material/RestartAlt";
import SearchIcon from "@mui/icons-material/Search";
import UndoIcon from "@mui/icons-material/Undo";
import Alert from "@mui/material/Alert";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import InputAdornment from "@mui/material/InputAdornment";
import MenuItem from "@mui/material/MenuItem";
import Switch from "@mui/material/Switch";
import TextField from "@mui/material/TextField";
import ToggleButton from "@mui/material/ToggleButton";
import ToggleButtonGroup from "@mui/material/ToggleButtonGroup";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { ConfirmationModal } from "@/components/confirmation_modal/confirmation_modal";

import { CustomView } from "./custom_view";
import { InstallView } from "./install_view";
import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { changeMusic, importSongs, loadMusic, setMusicError, undoMusic, useMusic } from "./music_store";
import { PlayerBar } from "./parts";
import { stopPlayer } from "./player";
import { pathsOf } from "./song_picker";
import { SongView } from "./song_view";
import { StageView } from "./stage_view";
import { placesOf } from "./stages";
import { StagesView } from "./stages_view";

/**
 * The Music tab (docs/design/music.md): which songs each stage of a build plays and how often, the player's own songs,
 * and GameBanana's. Changes are kept by the launcher (ppo-music) and are the game's from its next start.
 */

type Tab = "stages" | "custom" | "install";

export const MusicPage = ({ lead }: { lead?: React.ReactNode }) => {
  const { build, state, art, pending, error } = useMusic();
  const [picked, setTab] = useState<Tab>("stages");
  const [stage, setStage] = useState<string | null>(null);
  const [songId, setSongId] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [resetting, setResetting] = useState(false);

  useEffect(() => {
    void loadMusic();
    return stopPlayer;
  }, []);

  const places = useMemo(() => (state ? placesOf(state, Messages.menu()) : []), [state]);
  // (A build that can't play added songs has only its stages.)
  const tab = state?.custom === false ? "stages" : picked;
  const place = tab === "stages" ? places.find((p) => p.id === stage) : undefined;
  const song = state?.songs.find((s) => s.id === songId);

  // Each view opens at its top, and the stages where they were left.
  const view = useRef<HTMLDivElement>(null);
  const left = useRef(0);
  const inList = tab === "stages" && !place && !song;
  useLayoutEffect(() => {
    view.current?.scrollTo?.(0, inList ? left.current : 0);
  }, [inList, tab, stage, songId]);

  const drop = (e: React.DragEvent) => {
    e.preventDefault();
    const paths = pathsOf(e.dataTransfer.files);
    if (paths.length === 0 || !state?.custom) {
      return;
    }
    void importSongs(paths).then(async (songs) => {
      if (place && !song) {
        for (const s of songs) {
          await changeMusic({ op: "add", lists: place.layouts.map((l) => l.list), key: `c:${s.id}` });
        }
      } else {
        setTab("custom");
      }
    });
  };

  return (
    <div className={styles.page} data-testid="music-page" onDragOver={(e) => e.preventDefault()} onDrop={drop}>
      <div className={styles.bar}>
        {lead}
        <ToggleButtonGroup
          size="small"
          exclusive={true}
          value={tab}
          onChange={(_, v: Tab | null) => {
            // (The one that is on goes back to its start.)
            setTab(v ?? tab);
            setStage(null);
            setSongId(null);
            setSearch("");
          }}
        >
          <ToggleButton value="stages">{Messages.stages()}</ToggleButton>
          {state?.custom !== false && <ToggleButton value="custom">{Messages.custom()}</ToggleButton>}
          {state?.custom !== false && <ToggleButton value="install">{Messages.install()}</ToggleButton>}
        </ToggleButtonGroup>
        <span className={styles.grow} />
        {state && state.builds.length > 1 && (
          <TextField
            select={true}
            variant="outlined"
            size="small"
            fullWidth={false}
            className={styles.builds}
            value={build}
            onChange={(e) => {
              stopPlayer();
              setStage(null);
              void loadMusic(e.target.value);
            }}
            SelectProps={{ inputProps: { "data-testid": "music-build" } }}
          >
            {state.builds.map((b) => (
              <MenuItem key={b.id} value={b.id}>
                {b.name}
              </MenuItem>
            ))}
          </TextField>
        )}
        {state?.custom && (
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
        <TextField
          variant="outlined"
          size="small"
          fullWidth={false}
          className={styles.search}
          placeholder={Messages.search()}
          value={search}
          onChange={(e) => {
            setSearch(e.target.value);
            setStage(null);
            setSongId(null);
          }}
          InputProps={{
            startAdornment: (
              <InputAdornment position="start">
                <SearchIcon fontSize="small" />
              </InputAdornment>
            ),
          }}
        />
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
          <SongView key={song.id} state={state} art={art} places={places} song={song} onBack={() => setSongId(null)} />
        ) : place ? (
          <StageView
            key={place.id}
            state={state}
            art={art}
            place={place}
            onBack={() => setStage(null)}
            onSong={setSongId}
          />
        ) : tab === "stages" ? (
          <StagesView state={state} art={art} places={places} search={search} onOpen={setStage} />
        ) : tab === "custom" ? (
          <CustomView state={state} art={art} places={places} search={search} onSong={setSongId} />
        ) : (
          <InstallView state={state} search={search} onSong={setSongId} />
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
