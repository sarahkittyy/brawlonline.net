import CloseIcon from "@mui/icons-material/Close";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import ShuffleIcon from "@mui/icons-material/Shuffle";
import IconButton from "@mui/material/IconButton";
import Popover from "@mui/material/Popover";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import type { Track } from "./player";
import { playQueued, setQueue } from "./player";
import { shuffled } from "./queue";

type Props = { anchor: HTMLElement | null; queue: Track[]; onClose: () => void };

/** The songs that play next: a click plays one, skipping those before it. */
export const QueueMenu = ({ anchor, queue, onClose }: Props) => (
  <Popover
    open={anchor !== null}
    anchorEl={anchor}
    onClose={onClose}
    anchorOrigin={{ vertical: "top", horizontal: "center" }}
    transformOrigin={{ vertical: "bottom", horizontal: "center" }}
  >
    <div className={styles.queue} data-testid="music-queue">
      <div className={styles.queueHead}>
        <b>{Messages.queue()}</b>
        <span className={styles.grow} />
        <Tooltip title={Messages.shuffle()}>
          <IconButton size="small" aria-label={Messages.shuffle()} onClick={() => setQueue(shuffled(queue))}>
            <ShuffleIcon fontSize="small" />
          </IconButton>
        </Tooltip>
        <Tooltip title={Messages.clear()}>
          <IconButton
            size="small"
            aria-label={Messages.clear()}
            onClick={() => {
              onClose();
              setQueue([]);
            }}
          >
            <DeleteOutlineIcon fontSize="small" />
          </IconButton>
        </Tooltip>
      </div>
      <div className={styles.queueRows}>
        {queue.map((track, i) => (
          <div key={`${i} ${track.id}`} className={styles.queueRow}>
            <button type="button" className={styles.queued} onClick={() => playQueued(i)}>
              <b className={clsx(track.mine && styles.mineText)}>{track.title}</b>
              {track.place && <span>{track.place}</span>}
            </button>
            <IconButton
              size="small"
              aria-label={`${Messages.remove()}: ${track.title}`}
              onClick={() => {
                if (queue.length === 1) {
                  onClose();
                }
                setQueue(queue.filter((_, n) => n !== i));
              }}
            >
              <CloseIcon fontSize="small" />
            </IconButton>
          </div>
        ))}
      </div>
    </div>
  </Popover>
);
