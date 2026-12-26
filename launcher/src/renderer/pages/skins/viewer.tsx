import PlayArrowRoundedIcon from "@mui/icons-material/PlayArrowRounded";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import type { SkinPreviewRequest } from "@skins/types";
import { clsx } from "clsx";
import { useEffect, useState } from "react";

import { errorText } from "./refusal";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

/** What a pick answers when a newer one came while it waited (ppo-skins preview_service.rs). */
const SUPERSEDED = "superseded";

/** A stage of the game `build` to show, of the library or of a mod looked at (its `key`). */
export type StagePreview = { build: string; sha256: string; layout: string; looked?: string };

type Pick = SkinPreviewRequest | StagePreview;

const start = (pick: Pick) =>
  "layout" in pick
    ? window.launcher.stages.preview(pick.build, pick.sha256, pick.layout, pick.looked)
    : window.launcher.skins.preview(pick);

/**
 * A skin as the game shows it, walking on a stage, or a stage: a match in a background Dolphin, started by the first
 * `pick` and stopped when there is none or the page closes; another pick swaps the fighter in it (another stage starts
 * it again). `view` is its picture's address.
 */
const useLivePreview = (pick: Pick | null) => {
  const [view, setView] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // (By what it says: the page makes a new object each time.)
  const picked = pick && JSON.stringify(pick);

  useEffect(() => {
    if (picked === null) {
      return;
    }
    let live = true;
    setError(null);
    setStarting(true);
    void start(JSON.parse(picked) as Pick)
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
      .catch((e: Error) => live && setError(errorText(e)))
      .finally(() => live && setStarting(false));
    return () => {
      live = false;
    };
  }, [picked]);

  const on = pick !== null;
  useEffect(() => {
    if (!on) {
      return;
    }
    return () => {
      setView(null);
      void window.launcher.skins.stopPreview();
    };
  }, [on]);

  // (The stream ending, its Dolphin gone: the next pick starts the match again.)
  return { view, starting, error, ended: () => setView(null) };
};

/** A still: `full` in the viewer, `small` in the strip under it. `fit`: a render or portrait, whole on the page's tile. */
export type Still = { key: string; small: string; full: string };

type Props = {
  stills: Still[];
  /** Shown while there is no still and no preview. */
  placeholder: React.ReactNode;
  /** The costume or stage being previewed live; null: the stills show. */
  pick: Pick | null;
  /** Starts the preview; absent: there is nothing to preview. */
  onPreview?: () => void;
  /** A still picked while the preview shows. */
  onStill: () => void;
};

/** The picture side of a skin's page: its screenshots or renders, and the game's own live picture of it. */
export const Viewer = ({ stills, placeholder, pick, onPreview, onStill }: Props) => {
  const [at, setAt] = useState(0);
  const { view, starting, error, ended } = useLivePreview(pick);
  const still = stills[Math.min(at, stills.length - 1)];
  return (
    <div className={styles.viewer}>
      <div className={styles.stage} data-testid="skins-stage">
        {pick ? (
          <>
            {view && (
              <img
                className={clsx(styles.live, "layout" in pick && styles.liveWhole)}
                src={view}
                alt=""
                draggable={false}
                onError={ended}
              />
            )}
            {!view && still && <img className={styles.waiting} src={still.full} alt="" draggable={false} />}
            {starting && (
              <div className={styles.busy}>
                <CircularProgress />
              </div>
            )}
          </>
        ) : still ? (
          <img key={still.key} className={styles.still} src={still.full} alt="" draggable={false} />
        ) : (
          placeholder
        )}
        {!pick && onPreview && (
          <Button
            variant="contained"
            size="small"
            className={styles.previewButton}
            startIcon={<PlayArrowRoundedIcon />}
            onClick={onPreview}
          >
            {Messages.preview()}
          </Button>
        )}
      </div>
      {error && <Alert severity="error">{error}</Alert>}
      {(stills.length > 1 || (stills.length === 1 && pick)) && (
        <div className={styles.strip}>
          {stills.map((s, i) => (
            <button
              key={s.key}
              type="button"
              className={clsx(styles.stripStill, !pick && s === still && styles.stripOn)}
              aria-label={String(i + 1)}
              aria-pressed={!pick && s === still}
              onClick={() => {
                setAt(i);
                onStill();
              }}
            >
              <img src={s.small} alt="" loading="lazy" draggable={false} />
            </button>
          ))}
        </div>
      )}
    </div>
  );
};
