import PlayArrowIcon from "@mui/icons-material/PlayArrow";
import Alert from "@mui/material/Alert";
import CircularProgress from "@mui/material/CircularProgress";
import type { SkinPreviewRequest } from "@skins/types";
import { clsx } from "clsx";
import { useEffect, useState } from "react";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

/** What a pick answers when a newer one came while it waited (ppo-skins preview_service.rs). */
const SUPERSEDED = "superseded";

/**
 * A skin as the game shows it, walking on a stage: a match in a background Dolphin, started by the first `pick` and
 * stopped when there is none or the page closes; another pick swaps the fighter in it. `view` is its picture's address.
 */
const useLivePreview = (pick: SkinPreviewRequest | null) => {
  const [view, setView] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { kind, slot, file } = pick ?? {};

  useEffect(() => {
    if (kind === undefined || slot === undefined) {
      return;
    }
    let live = true;
    setError(null);
    setStarting(true);
    void window.launcher.skins
      .preview({ kind, slot, file })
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
  }, [kind, slot, file]);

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
  /** The costume being previewed live; null: the stills show. */
  pick: SkinPreviewRequest | null;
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
            {view && <img className={styles.live} src={view} alt="" draggable={false} onError={ended} />}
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
        {!pick && onPreview && stills.length < 2 && <PreviewButton onClick={onPreview} />}
      </div>
      {error && <Alert severity="error">{error}</Alert>}
      {(stills.length > 1 || (stills.length === 1 && pick)) && (
        <div className={styles.strip}>
          {onPreview && (
            <button
              type="button"
              className={clsx(styles.stripPreview, pick && styles.stripOn)}
              aria-pressed={pick !== null}
              onClick={onPreview}
            >
              <PlayArrowIcon />
              {Messages.preview()}
            </button>
          )}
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

const PreviewButton = ({ onClick }: { onClick: () => void }) => (
  <button type="button" className={styles.previewButton} onClick={onClick}>
    <PlayArrowIcon />
    {Messages.preview()}
  </button>
);
