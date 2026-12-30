import PauseIcon from "@mui/icons-material/Pause";
import PlayArrowIcon from "@mui/icons-material/PlayArrow";
import PlaylistPlayIcon from "@mui/icons-material/PlaylistPlay";
import RepeatIcon from "@mui/icons-material/Repeat";
import SkipNextIcon from "@mui/icons-material/SkipNext";
import SkipPreviousIcon from "@mui/icons-material/SkipPrevious";
import VolumeUpIcon from "@mui/icons-material/VolumeUp";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Slider from "@mui/material/Slider";
import Tooltip from "@mui/material/Tooltip";
import type { MusicRow, MusicSong } from "@music/types";
import { clsx } from "clsx";
import { memo, useEffect, useRef, useState } from "react";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { clock, playing } from "./music_store";
import type { Track } from "./player";
import {
  addToQueue,
  playerPosition,
  playNext,
  playPrevious,
  seekPlayer,
  setPlayerVolume,
  togglePlay,
  usePlayer,
} from "./player";
import { QueueMenu } from "./queue_menu";

type PlayProps = {
  id: string;
  title: string;
  mine?: boolean;
  /** The player's song past its loop's end too, with the loop it has on its page. */
  whole?: { loop: [number, number] | null };
  preview?: string;
  build: string;
};

/** Plays the song `id` (its key), or pauses it. */
export const PlayButton = ({ id, title, mine = false, whole, preview, build }: PlayProps) => {
  const state = usePlayer((s) => (s.id === id ? s.state : "stopped"));
  return (
    <IconButton
      size="small"
      className={styles.play}
      aria-label={`${state === "playing" ? Messages.pause() : Messages.play()}: ${title}`}
      onClick={(e) => {
        e.stopPropagation();
        const what = preview ? { preview } : whole ? { whole: id.slice(2) } : { build, key: id };
        void togglePlay({ id, title, mine, what }, whole?.loop);
      }}
    >
      {state === "loading" ? (
        <CircularProgress size={18} />
      ) : state === "playing" ? (
        <PauseIcon fontSize="small" />
      ) : (
        <PlayArrowIcon fontSize="small" />
      )}
    </IconButton>
  );
};

/** Puts a song at the end of the queue. */
export const QueueButton = ({ track }: { track: Track }) => (
  <Tooltip title={Messages.addToQueue()}>
    <IconButton size="small" aria-label={`${Messages.addToQueue()}: ${track.title}`} onClick={() => addToQueue(track)}>
      <PlaylistPlayIcon fontSize="small" />
    </IconButton>
  </Tooltip>
);

/** A list's songs as a bar: one part for each, as wide as its chance. */
export const Mix = ({ rows, one, tall }: { rows: MusicRow[]; one: string | null; tall?: boolean }) => (
  <div className={clsx(styles.mix, tall && styles.tall)}>
    {playing(rows, one).map(({ row, chance }) => (
      <i key={row.key} className={row.song ? styles.own : undefined} style={{ flexGrow: chance }} />
    ))}
  </div>
);

type WaveProps = {
  song: MusicSong;
  /** The song's outline, 0-255 each, when there is a finer one than its own. */
  outline?: number[] | null;
  /** How many bars the whole song is. */
  count: number;
  /** The bars drawn, at their place in the whole song: from `first` up to `last`. */
  first?: number;
  last?: number;
  loop?: [number, number] | null;
};

/** A song's outline as bars. */
export const Wave = memo(({ song, outline, count, first = 0, last = count, loop }: WaveProps) => {
  const loud = outline ?? song.outline;
  const n = loud.length;
  const drawn = last - first;
  return (
    <svg
      className={styles.wave}
      style={drawn < count ? { left: `${(100 * first) / count}%`, width: `${(100 * drawn) / count}%` } : undefined}
      viewBox={`0 0 ${drawn} 100`}
      preserveAspectRatio="none"
      aria-hidden="true"
    >
      {n > 0 &&
        Array.from({ length: drawn }, (_, k) => {
          const i = first + k;
          const part = loud.slice(Math.floor((i * n) / count), Math.max(Math.ceil(((i + 1) * n) / count), 1));
          const h = Math.max(3, (Math.max(...part) / 255) * 96);
          const at = ((i + 0.5) / count) * song.seconds;
          const out = loop ? at < loop[0] || at > loop[1] : false;
          return <rect key={i} x={k + 0.15} width={0.7} y={50 - h / 2} height={h} opacity={out ? 0.35 : 1} />;
        })}
    </svg>
  );
});

/** Where the playing song is, read as the picture is drawn. */
export const usePosition = () => {
  const state = usePlayer((s) => s.state);
  const id = usePlayer((s) => s.id);
  const [at, setAt] = useState(0);
  useEffect(() => {
    setAt(playerPosition());
    if (state !== "playing") {
      return;
    }
    const timer = setInterval(() => setAt(playerPosition()), 100);
    return () => clearInterval(timer);
  }, [state, id]);
  return [at, setAt] as const;
};

/** The player at the page's bottom. */
export const PlayerBar = ({ build }: { build: string }) => {
  const { id, title, mine, state, seconds, loop, volume, error, now, queue } = usePlayer();
  const [listing, setListing] = useState<HTMLElement | null>(null);
  const [at, setAt] = usePosition();
  const bar = useRef<HTMLDivElement>(null);
  if (id === null) {
    return error ? (
      <div className={styles.player} role="alert">
        {error}
      </div>
    ) : null;
  }
  const seek = (to: number) => {
    seekPlayer(to);
    setAt(to);
  };
  const fromPointer = (x: number) => {
    const r = bar.current!.getBoundingClientRect();
    seek(Math.min(1, Math.max(0, (x - r.left) / r.width)) * seconds);
  };
  return (
    <div className={styles.player} data-testid="music-player">
      <div className={styles.playerButtons}>
        <IconButton
          size="small"
          aria-label={Messages.previous()}
          onClick={() => {
            playPrevious();
            setAt(playerPosition());
          }}
        >
          <SkipPreviousIcon fontSize="small" />
        </IconButton>
        <PlayButton id={id} title={title} mine={mine} build={build} />
        <IconButton size="small" aria-label={Messages.next()} disabled={queue.length === 0} onClick={playNext}>
          <SkipNextIcon fontSize="small" />
        </IconButton>
      </div>
      <div className={styles.playerTitle}>
        <b className={clsx(mine && styles.mineText)}>{title}</b>
        {now?.place && <span>{now.place}</span>}
      </div>
      <div
        ref={bar}
        className={styles.seek}
        role="slider"
        tabIndex={0}
        aria-label={title}
        aria-valuemin={0}
        aria-valuemax={Math.round(seconds)}
        aria-valuenow={Math.round(at)}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId);
          fromPointer(e.clientX);
        }}
        onPointerMove={(e) => e.buttons === 1 && fromPointer(e.clientX)}
        onKeyDown={(e) => {
          const step = { ArrowLeft: -5, ArrowRight: 5 }[e.key];
          if (step) {
            seek(Math.min(seconds, Math.max(0, at + step)));
          }
        }}
      >
        <i className={styles.track}>
          {loop && seconds > 0 && (
            <i
              className={styles.loopPart}
              style={{ left: `${(100 * loop[0]) / seconds}%`, right: `${100 - (100 * loop[1]) / seconds}%` }}
            />
          )}
          <i className={styles.played} style={{ width: `${seconds > 0 ? (100 * at) / seconds : 0}%` }} />
        </i>
      </div>
      <span className={styles.time}>
        {clock(at)} / {clock(seconds)}
      </span>
      <Tooltip title={Messages.loop()}>
        <span>
          <IconButton
            size="small"
            aria-label={Messages.loop()}
            disabled={!loop || state === "loading"}
            onClick={() => loop && seek(Math.max(loop[0], loop[1] - 4))}
          >
            <RepeatIcon fontSize="small" />
          </IconButton>
        </span>
      </Tooltip>
      <Tooltip title={Messages.queue()}>
        <span>
          <IconButton
            size="small"
            className={styles.queueButton}
            aria-label={Messages.queue()}
            disabled={queue.length === 0}
            onClick={(e) => setListing(e.currentTarget)}
          >
            <PlaylistPlayIcon fontSize="small" />
            {queue.length > 0 && <b>{queue.length}</b>}
          </IconButton>
        </span>
      </Tooltip>
      <QueueMenu anchor={listing} queue={queue} onClose={() => setListing(null)} />
      <VolumeUpIcon fontSize="small" className={styles.dim} />
      <Slider
        className={styles.volume}
        size="small"
        min={0}
        max={1}
        step={0.01}
        value={volume}
        aria-label={Messages.volume()}
        onChange={(_, v) => setPlayerVolume(v as number)}
      />
    </div>
  );
};
