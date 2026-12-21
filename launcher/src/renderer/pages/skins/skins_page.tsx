import { characterStockKeys } from "@common/game_characters";
import CloseIcon from "@mui/icons-material/Close";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import LinearProgress from "@mui/material/LinearProgress";
import Switch from "@mui/material/Switch";
import Tooltip from "@mui/material/Tooltip";
import { PREVIEW_KINDS } from "@skins/kinds";
import type { HdTexturesProgress, HdTexturesState } from "@skins/types";
import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";

import { CharacterIcon, useHasStockIcons } from "@/components/profile/character_icon";

import { SkinsLibrary } from "./skins_library";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

/**
 * The Skins tab (docs/design/skins.md, docs/design/skins-library.md): the player's skins (Install and Downloaded,
 * skins_library.tsx); a fighter's costumes as the game shows them, walking on a stage (a preview match in the render
 * Dolphin, started by a pick and stopped when closed, its picture live; a pick swaps the fighter in it, ppo-skins
 * preview_service.rs); a costume file tried in a slot; and the Project+ HD textures.
 */
/** What a pick answers when a newer one came while it waited (ppo-skins preview_service.rs). */
const SUPERSEDED = "superseded";

export const SkinsPage = () => {
  const icons = useHasStockIcons();
  const [kind, setKind] = useState(PREVIEW_KINDS[0]);
  const [slot, setSlot] = useState(0);
  const [slots, setSlots] = useState(0);
  const [file, setFile] = useState<string | null>(null);
  /** The live preview is open (a slot, a file or a library skin picked). */
  const [previewing, setPreviewing] = useState(false);
  /** The preview's picture (its address), once its match runs. */
  const [view, setView] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);

  useEffect(() => {
    let live = true;
    void window.launcher.skins.slotCount(kind).then((n) => live && setSlots(n));
    return () => {
      live = false;
    };
    // (Again once the preview showed: its start sets the card up.)
  }, [kind, view]);

  // The pick shown: the preview's match starts with the first (or another file tried), then each
  // swaps the fighter in it.
  useEffect(() => {
    if (!previewing) {
      return;
    }
    let live = true;
    setError(null);
    setStarting((was) => was || view === null);
    void window.launcher.skins
      .preview({ kind, slot, file: file ?? undefined })
      .then((result) => {
        if (!live) {
          return;
        }
        if (result.ok) {
          setView(result.url);
        } else if (result.error !== SUPERSEDED) {
          setError(result.error);
        }
      })
      .finally(() => live && setStarting(false));
    return () => {
      live = false;
    };
    // (Not on `view`: the address changes only when the match starts again.)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [kind, slot, file, previewing]);

  // The tab closed: its Dolphin goes.
  useEffect(() => () => void window.launcher.skins.stopPreview(), []);

  const closePreview = () => {
    setPreviewing(false);
    setView(null);
    setStarting(false);
    void window.launcher.skins.stopPreview();
  };

  const pickFighter = (k: number) => {
    setKind(k);
    setSlot(0);
    setFile(null);
  };

  return (
    <div className={styles.page} data-testid="skins-page">
      {/* Before the game's stock icons are cached the fighters are name tags, which take their own width. */}
      <div className={clsx(styles.fighters, !icons && styles.tagged)}>
        {PREVIEW_KINDS.map((k) => (
          <button
            key={k}
            type="button"
            className={clsx(styles.fighter, k === kind && styles.picked)}
            aria-pressed={k === kind}
            onClick={() => pickFighter(k)}
            data-testid={`skin-fighter-${k}`}
          >
            <CharacterIcon character={characterStockKeys[k] ?? ""} size={32} forceTag={!icons} />
          </button>
        ))}
      </div>
      <div className={styles.main}>
        {previewing && (
          <div className={styles.stage} data-testid="skins-stage">
            {/* (The stream ending, its Dolphin gone: the next pick starts the match again.) */}
            {view && <img src={view} alt="" onError={() => setView(null)} />}
            {starting && (
              <div className={styles.busy}>
                <CircularProgress />
              </div>
            )}
            <IconButton className={styles.closeStage} size="small" aria-label={Messages.close()} onClick={closePreview}>
              <CloseIcon fontSize="small" />
            </IconButton>
          </div>
        )}
        {error && <Alert severity="error">{error}</Alert>}
        <div className={styles.slots}>
          {Array.from({ length: slots }, (_, i) => (
            <button
              key={i}
              type="button"
              className={styles.slot}
              aria-pressed={i === slot}
              onClick={() => {
                setSlot(i);
                setFile(null);
                setPreviewing(true);
              }}
            >
              {i + 1}
            </button>
          ))}
          <Tooltip title={Messages.tryFile()}>
            <IconButton size="small" color={file ? "primary" : "default"} onClick={() => fileInput.current?.click()}>
              <UploadFileOutlinedIcon fontSize="small" />
            </IconButton>
          </Tooltip>
          <input
            ref={fileInput}
            type="file"
            accept=".pac"
            hidden={true}
            onChange={(e) => {
              const f = e.target.files?.[0];
              e.target.value = "";
              if (f) {
                setFile(window.launcher.utils.getFilePath(f));
                setPreviewing(true);
              }
            }}
          />
        </div>
        <SkinsLibrary
          kind={kind}
          icons={icons}
          onPreview={(skin, path) => {
            setKind(skin.kind);
            setSlot(skin.baseSlot);
            setFile(path);
            setPreviewing(true);
          }}
        />
        <HdTextures />
      </div>
    </div>
  );
};

/** Project+'s HD texture pack: Install (with its progress), then on/off and Remove. */
const HdTextures = () => {
  const [state, setState] = useState<HdTexturesState | null>(null);
  const [progress, setProgress] = useState<HdTexturesProgress>({ state: "idle", current: 0, total: 0 });

  const refresh = () =>
    void window.launcher.skins.hdTexturesState().then(({ progress: p, ...s }) => {
      setState(s);
      setProgress(p);
    });

  useEffect(() => {
    refresh();
    return window.launcher.skins.onHdTexturesProgress((p) => {
      setProgress(p);
      if (p.state !== "installing") {
        refresh();
      }
    });
  }, []);

  if (!state) {
    return null;
  }
  const installing = progress.state === "installing";
  return (
    <div className={styles.hd} data-testid="hd-textures">
      <span className={styles.hdTitle}>{Messages.hdTextures()}</span>
      {installing && (
        <>
          <LinearProgress
            className={styles.progress}
            variant={progress.total > 0 ? "determinate" : "indeterminate"}
            value={progress.total > 0 ? (100 * progress.current) / progress.total : 0}
          />
          <Button size="small" onClick={() => void window.launcher.skins.cancelHdTextures()}>
            {Messages.cancel()}
          </Button>
        </>
      )}
      {!installing && progress.state === "error" && <Alert severity="error">{progress.error}</Alert>}
      {!installing && !state.installed && (
        <Button variant="contained" size="small" onClick={() => void window.launcher.skins.installHdTextures()}>
          {progress.state === "error" ? Messages.retry() : Messages.install()}
        </Button>
      )}
      {!installing && state.installed && (
        <>
          <Switch
            checked={state.enabled}
            onChange={(_, on) => void window.launcher.skins.setCustomTextures(on).then(refresh)}
            inputProps={{ "aria-label": Messages.hdTextures() }}
          />
          <Button size="small" onClick={() => void window.launcher.skins.removeHdTextures().then(refresh)}>
            {Messages.remove()}
          </Button>
        </>
      )}
    </div>
  );
};
