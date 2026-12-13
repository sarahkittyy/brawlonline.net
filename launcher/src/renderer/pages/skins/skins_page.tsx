import { characterStockKeys } from "@common/game_characters";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import LinearProgress from "@mui/material/LinearProgress";
import Switch from "@mui/material/Switch";
import Tooltip from "@mui/material/Tooltip";
import { PREVIEW_KINDS } from "@skins/costume_slots";
import type { HdTexturesProgress, HdTexturesState } from "@skins/types";
import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";

import { CharacterIcon, useHasStockIcons } from "@/components/profile/character_icon";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

/**
 * The Skins tab (docs/design/skins.md): a fighter's costumes as the game shows them, walking on a stage (a video the
 * render Dolphin makes, skins/preview_service.ts), a costume file tried in a slot, and the Project+ HD textures.
 */
export const SkinsPage = () => {
  const icons = useHasStockIcons();
  const [kind, setKind] = useState(PREVIEW_KINDS[0]);
  const [slot, setSlot] = useState(0);
  const [slots, setSlots] = useState(0);
  const [file, setFile] = useState<string | null>(null);
  const [video, setVideo] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);

  useEffect(() => {
    let live = true;
    void window.electron.skins.slotCount(kind).then((n) => live && setSlots(n));
    return () => {
      live = false;
    };
  }, [kind]);

  useEffect(() => {
    let live = true;
    let url: string | null = null;
    setBusy(true);
    setError(null);
    void window.electron.skins
      .preview({ kind, slot, file: file ?? undefined })
      .then((result) => {
        if (!live) {
          return;
        }
        if (result.ok) {
          url = URL.createObjectURL(new Blob([result.video], { type: "video/mp4" }));
          setVideo(url);
        } else {
          setError(result.error);
        }
      })
      .finally(() => live && setBusy(false));
    return () => {
      live = false;
      if (url) {
        URL.revokeObjectURL(url);
      }
    };
  }, [kind, slot, file]);

  const pickFighter = (k: number) => {
    setKind(k);
    setSlot(0);
    setFile(null);
  };

  return (
    <div className={styles.page} data-testid="skins-page">
      <div className={styles.fighters}>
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
        <div className={styles.stage}>
          {video && <video src={video} autoPlay={true} loop={true} muted={true} playsInline={true} />}
          {busy && (
            <div className={styles.busy}>
              <CircularProgress />
            </div>
          )}
        </div>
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
                setFile(window.electron.utils.getFilePath(f));
              }
            }}
          />
        </div>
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
    void window.electron.skins.hdTexturesState().then(({ progress: p, ...s }) => {
      setState(s);
      setProgress(p);
    });

  useEffect(() => {
    refresh();
    return window.electron.skins.onHdTexturesProgress((p) => {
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
          <Button size="small" onClick={() => void window.electron.skins.cancelHdTextures()}>
            {Messages.cancel()}
          </Button>
        </>
      )}
      {!installing && progress.state === "error" && <Alert severity="error">{progress.error}</Alert>}
      {!installing && !state.installed && (
        <Button variant="contained" size="small" onClick={() => void window.electron.skins.installHdTextures()}>
          {progress.state === "error" ? Messages.retry() : Messages.install()}
        </Button>
      )}
      {!installing && state.installed && (
        <>
          <Switch
            checked={state.enabled}
            onChange={(_, on) => void window.electron.skins.setCustomTextures(on).then(refresh)}
            inputProps={{ "aria-label": Messages.hdTextures() }}
          />
          <Button size="small" onClick={() => void window.electron.skins.removeHdTextures().then(refresh)}>
            {Messages.remove()}
          </Button>
        </>
      )}
    </div>
  );
};
