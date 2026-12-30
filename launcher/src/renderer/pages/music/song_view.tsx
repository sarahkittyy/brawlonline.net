import ArrowBackIcon from "@mui/icons-material/ArrowBack";
import CloseIcon from "@mui/icons-material/Close";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import OpenInNewIcon from "@mui/icons-material/OpenInNew";
import RepeatIcon from "@mui/icons-material/Repeat";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import ZoomInIcon from "@mui/icons-material/ZoomIn";
import ZoomOutIcon from "@mui/icons-material/ZoomOut";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import Slider from "@mui/material/Slider";
import Switch from "@mui/material/Switch";
import TextField from "@mui/material/TextField";
import Tooltip from "@mui/material/Tooltip";
import type { MusicArt, MusicSong, MusicSongEdit, MusicState } from "@music/types";
import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { changeMusic, withSongs } from "./music_store";
import { PlayButton, usePosition, Wave } from "./parts";
import { seekPlayer, setPlayerLoop, usePlayer } from "./player";
import { SongPlaylists } from "./playlist_menu";
import { pathsOf, SONG_FILES } from "./song_picker";
import { StagePicker } from "./stage_picker";
import type { Place } from "./stages";
import { placesWith } from "./stages";
import { useZoom } from "./use_zoom";

/** The shortest loop that can be set, in seconds. */
const SHORTEST = 1;

/** The bars of the waveform that are in sight. */
const BARS = 240;

const precise = (seconds: number, digits: number) => {
  const unit = 10 ** digits;
  const parts = Math.round(seconds * unit);
  return `${Math.floor(parts / unit / 60)}:${((parts % (60 * unit)) / unit).toFixed(digits).padStart(3 + digits, "0")}`;
};

/** A song's volume is 0-127 in the game's lists; every whole percent has a value of its own there. */
const LOUDEST = 127;
const percentOf = (volume: number) => Math.round((volume * 100) / LOUDEST);
const volumeOf = (percent: number) => Math.round((percent * LOUDEST) / 100);

type Loop = [number, number];

type Props = { state: MusicState; art: MusicArt | null; places: Place[]; song: MusicSong; onBack: () => void };

/** One of the player's songs: its name, loop, volume, last-stock song, playlists and stages. */
export const SongView = ({ state, art, places, song, onBack }: Props) => {
  const [name, setName] = useState(song.name);
  /** The loop as it is being set here, until the launcher has it: answers to older ones don't move it back. */
  const [own, setOwn] = useState<{ loop: Loop | null } | null>(null);
  const loop = own ? own.loop : song.loop;
  /** The marker that is held: how far from its place it was taken, in seconds. */
  const held = useRef<{ x: number; off: number; moved: boolean } | null>(null);
  const unsaved = useRef<{ loop: Loop | null } | null>(null);
  const saving = useRef(false);
  const [volume, setVolume] = useState(percentOf(song.volume));
  const wave = useRef<HTMLDivElement>(null);
  const { frame, zoom, from, most, zoomBy } = useZoom(song.seconds);
  /** The marker that was taken last: the buttons zoom in on it. */
  const last = useRef<0 | 1>(0);
  /** The digits of a second that can be told apart: an arrow key moves a marker by one of the last. */
  const digits = song.seconds / zoom > 20 ? 1 : song.seconds / zoom > 2 ? 2 : 3;
  const zoomed = zoom > 1;
  const [outline, setOutline] = useState<number[] | null>(null);
  useEffect(() => {
    if (zoomed && !outline) {
      // (Without it the song's own is drawn, in wide steps.)
      window.launcher.music
        .outline(song.id)
        .then(setOutline)
        .catch(() => undefined);
    }
  }, [zoomed, outline, song.id]);
  const lastStock = useRef<HTMLInputElement>(null);
  const id = `c:${song.id}`;
  const heard = usePlayer((s) => s.id === id);
  const [at] = usePosition();
  // (Those that have it for a playlist only can still have it for itself.)
  const here = new Set(
    places
      .filter((p) => p.layouts.some((l) => state.lists[l.list].rows.some((r) => r.song === song.id && !r.playlist)))
      .map((p) => p.id),
  );

  const edit = (e: MusicSongEdit) => void withSongs(() => window.launcher.music.editSong(song.id, e));
  const rename = () => {
    const next = name.trim();
    if (next && next !== song.name) {
      edit({ name: next });
    } else {
      setName(song.name);
    }
  };
  const moved = (end: 0 | 1, to: number): Loop => {
    const [a, b] = loop!;
    return end === 0
      ? [Math.max(0, Math.min(to, b - SHORTEST)), b]
      : [a, Math.min(song.seconds, Math.max(to, a + SHORTEST))];
  };
  const settle = () => {
    if (!saving.current && !held.current) {
      setOwn(null);
    }
  };
  /** One at a time and then only the newest, as the launcher writes the song's file again for each (seconds). */
  const save = async (next: Loop | null) => {
    unsaved.current = { loop: next };
    if (saving.current) {
      return;
    }
    saving.current = true;
    while (unsaved.current) {
      const e: MusicSongEdit = unsaved.current;
      unsaved.current = null;
      await withSongs(() => window.launcher.music.editSong(song.id, e));
    }
    saving.current = false;
    settle();
  };
  const keep = (next: Loop | null) => {
    setOwn({ loop: next });
    void save(next);
    if (heard) {
      setPlayerLoop(next);
    }
  };
  const timeAt = (x: number) => {
    const r = wave.current!.getBoundingClientRect();
    return Math.min(1, Math.max(0, (x - r.left) / r.width)) * song.seconds;
  };

  const zoomOn = (by: number) => {
    const marks = loop ? [loop[last.current], loop[1 - last.current]].map((s) => s / song.seconds) : [];
    zoomBy(by, marks.find((m) => m >= from && m <= from + 1 / zoom) ?? from + 0.5 / zoom);
  };
  const bars = Math.round(BARS * zoom);
  /** The bar at `x`, in widths of the frame from what is in sight. */
  const barAt = (x: number) => Math.min(bars, Math.max(0, Math.round((from + x / zoom) * bars)));

  /** The place in the frame nearest to `x`. */
  const inSight = (x: number) => {
    if (!zoomed) {
      return x;
    }
    const r = frame.current!.getBoundingClientRect();
    return Math.min(r.right, Math.max(r.left, x));
  };

  const marker = (end: 0 | 1) => (
    <button
      type="button"
      role="slider"
      className={clsx(styles.marker, end === 1 && styles.markerEnd)}
      style={{ left: `${(100 * loop![end]) / song.seconds}%` }}
      aria-label={Messages.loop()}
      aria-valuemin={0}
      aria-valuemax={song.seconds}
      aria-valuenow={loop![end]}
      aria-valuetext={precise(loop![end], digits)}
      onFocus={() => (last.current = end)}
      onPointerDown={(e) => {
        e.stopPropagation();
        e.currentTarget.setPointerCapture(e.pointerId);
        last.current = end;
        held.current = { x: e.clientX, off: timeAt(e.clientX) - loop![end], moved: false };
      }}
      onPointerMove={(e) => {
        const h = held.current;
        if (h && (h.moved || e.clientX !== h.x)) {
          h.moved = true;
          if (zoomed) {
            // Past the frame's edge it takes the song along.
            frame.current!.scrollLeft += e.clientX - inSight(e.clientX);
          }
          setOwn({ loop: moved(end, timeAt(inSight(e.clientX)) - h.off) });
        }
      }}
      onPointerUp={(e) => {
        const h = held.current;
        held.current = null;
        // (A click doesn't move it.)
        if (h?.moved) {
          keep(moved(end, timeAt(inSight(e.clientX)) - h.off));
        } else {
          settle();
        }
      }}
      onPointerCancel={() => {
        held.current = null;
        settle();
      }}
      onKeyDown={(e) => {
        const by = { ArrowLeft: -(10 ** -digits), ArrowRight: 10 ** -digits }[e.key];
        if (by) {
          e.preventDefault();
          keep(moved(end, loop![end] + by));
        }
      }}
    />
  );

  return (
    <div className={styles.songPage} data-testid="music-song-page">
      <div className={styles.songHead}>
        <IconButton size="small" aria-label={Messages.back()} onClick={onBack}>
          <ArrowBackIcon fontSize="small" />
        </IconButton>
        <TextField
          variant="outlined"
          size="small"
          fullWidth={true}
          className={styles.field}
          inputProps={{ "aria-label": Messages.name() }}
          value={name}
          onChange={(e) => setName(e.target.value)}
          onBlur={rename}
          onKeyDown={(e) => e.key === "Enter" && rename()}
        />
        {song.page && (
          <Tooltip title={Messages.openInBrowser()}>
            <IconButton
              size="small"
              aria-label={Messages.openInBrowser()}
              onClick={() => void window.launcher.shell.openExternal(song.page)}
            >
              <OpenInNewIcon fontSize="small" />
            </IconButton>
          </Tooltip>
        )}
        <SongPlaylists state={state} song={song} />
        <IconButton
          size="small"
          aria-label={Messages.remove()}
          onClick={() => {
            onBack();
            void withSongs(() => window.launcher.music.removeSong(song.id));
          }}
        >
          <DeleteOutlineIcon fontSize="small" />
        </IconButton>
      </div>

      <div className={styles.label}>
        <PlayButton id={id} title={song.name} mine={true} whole={{ loop }} build={state.build} />
        {Messages.loop()}
        <Switch
          size="small"
          checked={loop !== null}
          onChange={(_, on) => keep(on ? [0, song.seconds] : null)}
          inputProps={{ "aria-label": Messages.loop() }}
        />
        <span className={styles.grow} />
        {loop && (
          <>
            <span className={styles.time}>
              {precise(loop[0], digits)} – {precise(loop[1], digits)}
            </span>
            <IconButton
              size="small"
              disabled={!heard}
              aria-label={`${Messages.play()}: ${Messages.loop()}`}
              onClick={() => seekPlayer(Math.max(loop[0], loop[1] - 4))}
            >
              <RepeatIcon fontSize="small" />
            </IconButton>
          </>
        )}
        <IconButton size="small" disabled={!zoomed} aria-label={Messages.zoomOut()} onClick={() => zoomOn(1 / 2)}>
          <ZoomOutIcon fontSize="small" />
        </IconButton>
        <IconButton size="small" disabled={zoom >= most} aria-label={Messages.zoomIn()} onClick={() => zoomOn(2)}>
          <ZoomInIcon fontSize="small" />
        </IconButton>
      </div>
      <div ref={frame} className={styles.bigWave}>
        <div
          ref={wave}
          className={styles.wholeWave}
          style={{ width: `${100 * zoom}%` }}
          onPointerDown={(e) => heard && seekPlayer(timeAt(e.clientX))}
        >
          <Wave
            song={song}
            outline={zoomed ? outline : null}
            count={bars}
            first={barAt(-0.5)}
            last={barAt(1.5)}
            loop={loop}
          />
          {heard && <i className={styles.head} style={{ left: `${(100 * at) / song.seconds}%` }} />}
          {loop && marker(0)}
          {loop && marker(1)}
        </div>
      </div>

      <div className={styles.label}>
        {Messages.volume()}
        <Slider
          className={styles.songVolume}
          size="small"
          min={0}
          max={100}
          value={volume}
          aria-label={Messages.volume()}
          getAriaValueText={(v) => `${v}%`}
          onChange={(_, v) => setVolume(v as number)}
          onChangeCommitted={(_, v) => edit({ volume: volumeOf(v as number) })}
        />
        <span className={styles.time}>{volume}%</span>
        <span className={styles.grow} />
        {Messages.lastStock()}
        {song.lastStock ? (
          <>
            <span className={styles.mineText}>{song.lastStock.name}</span>
            <IconButton
              size="small"
              aria-label={`${Messages.remove()}: ${Messages.lastStock()}`}
              onClick={() => void withSongs(() => window.launcher.music.setLastStock(song.id, null))}
            >
              <CloseIcon fontSize="small" />
            </IconButton>
          </>
        ) : (
          <Button size="small" startIcon={<UploadFileOutlinedIcon />} onClick={() => lastStock.current?.click()}>
            {Messages.importFile()}
          </Button>
        )}
        <input
          ref={lastStock}
          type="file"
          accept={SONG_FILES}
          hidden={true}
          onChange={(e) => {
            const [path] = pathsOf(e.target.files);
            e.target.value = "";
            if (path) {
              void withSongs(() => window.launcher.music.setLastStock(song.id, path));
            }
          }}
        />
      </div>

      {state.custom && (
        <StagePicker
          art={art}
          places={places}
          on={here}
          byPlaylist={new Set(placesWith(state, places, song.id).map((p) => p.id))}
          onSet={(lists, on) => void changeMusic({ op: on ? "add" : "remove", lists, key: id })}
        />
      )}
    </div>
  );
};
