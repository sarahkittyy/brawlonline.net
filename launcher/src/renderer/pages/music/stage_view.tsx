import AddIcon from "@mui/icons-material/Add";
import ArrowBackIcon from "@mui/icons-material/ArrowBack";
import BalanceIcon from "@mui/icons-material/Balance";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import DragIndicatorIcon from "@mui/icons-material/DragIndicator";
import EditOutlinedIcon from "@mui/icons-material/EditOutlined";
import LooksOneOutlinedIcon from "@mui/icons-material/LooksOneOutlined";
import MoreVertIcon from "@mui/icons-material/MoreVert";
import PlayArrowIcon from "@mui/icons-material/PlayArrow";
import PlaylistPlayIcon from "@mui/icons-material/PlaylistPlay";
import RestartAltIcon from "@mui/icons-material/RestartAlt";
import SwapHorizIcon from "@mui/icons-material/SwapHoriz";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import ListItemIcon from "@mui/material/ListItemIcon";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import Radio from "@mui/material/Radio";
import Slider from "@mui/material/Slider";
import Switch from "@mui/material/Switch";
import ToggleButton from "@mui/material/ToggleButton";
import ToggleButtonGroup from "@mui/material/ToggleButtonGroup";
import Tooltip from "@mui/material/Tooltip";
import type { MusicArt, MusicRow, MusicState } from "@music/types";
import { clsx } from "clsx";
import { useRef, useState } from "react";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import { changeMusic, oddsForOrder, playing, plays, songInPlaylist } from "./music_store";
import { Mix, PlayButton } from "./parts";
import { addToQueue, playTracks } from "./player";
import { StagePlaylists } from "./playlist_menu";
import { playKey, rowTrack, tracksOf } from "./queue";
import { SongPicker } from "./song_picker";
import type { Place } from "./stages";
import { pictureOf } from "./stages";

/** A song as the page shows it for one layout or all of them. */
export type Shown = { row: MusicRow; chance: number };

/** The songs of all of `lists` as one: each with its mean chance over them, the likeliest first. */
export const together = (state: MusicState, lists: string[]): { rows: Shown[]; one: string | null } => {
  const all = new Map<string, Shown>();
  for (const { rows, one } of lists.map((l) => state.lists[l])) {
    const chances = new Map(playing(rows, one).map((p) => [p.row.key, p.chance]));
    for (const row of rows) {
      const known = all.get(row.key);
      const chance = (known?.chance ?? 0) + (chances.get(row.key) ?? 0) / lists.length;
      const better = known && (plays(known.row) || !plays(row)) ? known.row : row;
      all.set(row.key, { row: better, chance });
    }
  }
  const one = state.lists[lists[0]].one;
  return {
    // (With one track the others keep the order of their odds.)
    rows: [...all.values()].sort((a, b) => b.chance - a.chance || b.row.odds - a.row.odds),
    one: lists.every((l) => state.lists[l].one === one) ? one : null,
  };
};

/** A layout by its list's name, without the stage's own: "Battlefield_Melee" is Battlefield's "Melee". */
export const layoutName = (list: string, first: string) =>
  (list.startsWith(`${first}_`) ? list.slice(first.length + 1) : list).replaceAll("_", " ");

const ROW = 41;

type Props = {
  state: MusicState;
  art: MusicArt | null;
  place: Place;
  onBack: () => void;
  onSong: (id: string) => void;
};

const ALL = "*";

export const StageView = ({ state, art, place, onBack, onSong }: Props) => {
  const several = place.layouts.length > 1;
  const [layout, setLayout] = useState(place.layouts[0].list);
  const lists = layout === ALL ? place.layouts.map((l) => l.list) : [layout];
  const { rows, one } = together(state, lists);
  const on = rows.filter(({ row }) => plays(row));
  const off = rows.filter(({ row }) => !plays(row));
  const first = place.layouts[0].list;
  const copy = {
    name: layout === ALL || layout === first ? place.name : `${place.name} (${layoutName(layout, first)})`,
    // (With One track too, all that are on: the others are still the stage's.)
    songs: [...new Set(rows.filter(({ row }) => plays(row) || row.key === one).map(({ row }) => songInPlaylist(row)))],
  };
  const changed = lists.some((l) => state.lists[l].changed);

  const [draft, setDraft] = useState<{ key: string; odds: number } | null>(null);
  const [drag, setDrag] = useState<{ key: string; from: number; to: number; y: number } | null>(null);
  const start = useRef(0);
  const [menu, setMenu] = useState<{ anchor: HTMLElement; row: MusicRow } | null>(null);
  const [adding, setAdding] = useState(false);
  const [replacing, setReplacing] = useState<MusicRow | null>(null);
  const [everywhere, setEverywhere] = useState(false);

  // (While a slider moves the chances follow it.)
  const sum = on.reduce((a, { row }) => a + (draft?.key === row.key ? draft.odds : row.odds), 0);
  const chanceOf = ({ row, chance }: Shown) =>
    draft && lists.length === 1 ? (draft.key === row.key ? draft.odds : row.odds) / sum : chance;

  const move = (key: string, to: number) => {
    const keys = on.map(({ row }) => row.key).filter((k) => k !== key);
    keys.splice(Math.max(0, Math.min(to, keys.length)), 0, key);
    const odds = oddsForOrder(
      on.map(({ row }) => row),
      keys,
      key,
    );
    if (Object.keys(odds).length > 0) {
      void changeMusic({ op: "odds", lists, odds });
    }
  };

  const shiftOf = (index: number) => {
    if (!drag || index === drag.from) {
      return 0;
    }
    return index > drag.from && index <= drag.to ? -ROW : index < drag.from && index >= drag.to ? ROW : 0;
  };

  const song = (shown: Shown, index: number) => {
    const { row } = shown;
    const playsHere = plays(row);
    const dragged = drag?.key === row.key;
    return (
      <div
        key={row.key}
        className={clsx(
          styles.row,
          row.song && styles.own,
          !playsHere && styles.offRow,
          one !== null && one !== row.key && styles.silentRow,
          dragged && styles.dragged,
        )}
        style={{ transform: `translateY(${dragged ? drag.y : playsHere ? shiftOf(index) : 0}px)` }}
        data-testid={`music-row-${row.key}`}
      >
        {one !== null ? (
          <Radio
            size="small"
            className={styles.radio}
            checked={one === row.key}
            disabled={row.silent}
            onChange={() => void changeMusic({ op: "one", lists, key: row.key })}
            inputProps={{ "aria-label": row.title }}
          />
        ) : playsHere && on.length > 1 ? (
          <button
            type="button"
            className={styles.grip}
            aria-label={row.title}
            onPointerDown={(e) => {
              e.currentTarget.setPointerCapture(e.pointerId);
              start.current = e.clientY;
              setDrag({ key: row.key, from: index, to: index, y: 0 });
            }}
            onPointerMove={(e) => {
              if (dragged) {
                const y = Math.max(-index * ROW, Math.min(e.clientY - start.current, (on.length - 1 - index) * ROW));
                setDrag({ ...drag, y, to: index + Math.round(y / ROW) });
              }
            }}
            onPointerUp={() => {
              if (dragged && drag.to !== drag.from) {
                move(row.key, drag.to);
              }
              setDrag(null);
            }}
            onPointerCancel={() => setDrag(null)}
            onKeyDown={(e) => {
              const by = { ArrowUp: -1, ArrowDown: 1 }[e.key];
              if (by && index + by >= 0 && index + by < on.length) {
                e.preventDefault();
                move(row.key, index + by);
              }
            }}
          >
            <DragIndicatorIcon fontSize="small" />
          </button>
        ) : (
          <span className={styles.grip} />
        )}
        <PlayButton id={playKey(row)} title={row.title} mine={Boolean(row.song)} build={state.build} />
        <Tooltip title={row.was ? `${row.title} (${row.was})` : row.title} placement="bottom-start">
          <div className={styles.rowTitle}>
            <span>{row.title}</span>
            {row.was && <s>{row.was}</s>}
            {row.playlist && <em>{state.playlists.find((p) => p.id === row.playlist)?.name}</em>}
          </div>
        </Tooltip>
        {one === null && playsHere && on.length > 1 && (
          <Slider
            className={styles.odds}
            size="small"
            min={1}
            max={100}
            value={draft?.key === row.key ? draft.odds : row.odds}
            aria-label={`${row.title}: ${Math.round(chanceOf(shown) * 100)}%`}
            onChange={(_, v) => setDraft({ key: row.key, odds: v as number })}
            onChangeCommitted={(_, v) =>
              void changeMusic({ op: "odds", lists, odds: { [row.key]: v as number } }).finally(() => setDraft(null))
            }
          />
        )}
        {(one === row.key || (one === null && playsHere)) && (
          <span className={styles.chance}>{Math.round(chanceOf(shown) * 100)}%</span>
        )}
        {one === null && (
          <Switch
            size="small"
            checked={playsHere}
            // (One of the player's that is off is switched on in Songs.)
            disabled={row.silent}
            onChange={(_, checked) => void changeMusic({ op: "on", lists, key: row.key, on: checked })}
            inputProps={{ "aria-label": row.title }}
          />
        )}
        <IconButton
          size="small"
          aria-label={`${Messages.more()}: ${row.title}`}
          onClick={(e) => setMenu({ anchor: e.currentTarget, row })}
        >
          <MoreVertIcon fontSize="small" />
        </IconButton>
      </div>
    );
  };

  const item = (icon: React.ReactNode, label: string, run: (row: MusicRow) => void) => (
    <MenuItem
      dense={true}
      onClick={() => {
        const row = menu!.row;
        setMenu(null);
        run(row);
      }}
    >
      <ListItemIcon>{icon}</ListItemIcon>
      {label}
    </MenuItem>
  );

  return (
    <div data-testid="music-stage">
      <div className={styles.hero} style={{ backgroundImage: pictureOf(art, place) }}>
        <IconButton size="small" className={styles.back} aria-label={Messages.back()} onClick={onBack}>
          <ArrowBackIcon fontSize="small" />
        </IconButton>
        <div role="heading" aria-level={1} className={styles.placeName}>
          {place.name}
        </div>
        {several && (
          <div className={styles.layouts} role="tablist">
            <button type="button" role="tab" aria-selected={layout === ALL} onClick={() => setLayout(ALL)}>
              {Messages.all()}
            </button>
            {place.layouts.map((l) => {
              const button = l.keys.find((k) => k !== "");
              const plain = !button || l.keys.includes("");
              const strip = plain ? pictureOf(art, place) : pictureOf(art, place, button);
              return (
                <button
                  key={l.list}
                  type="button"
                  role="tab"
                  aria-selected={layout === l.list}
                  onClick={() => setLayout(l.list)}
                >
                  {strip && <u style={{ backgroundImage: strip }} />}
                  {l.keys.filter(Boolean).map((k) => (
                    <kbd key={k}>{k}</kbd>
                  ))}
                  {l === place.layouts[0] ? place.name : layoutName(l.list, place.layouts[0].list)}
                </button>
              );
            })}
          </div>
        )}
      </div>
      <div className={styles.actions}>
        <div>
          <Button
            size="small"
            variant="outlined"
            startIcon={<PlayArrowIcon />}
            onClick={() =>
              playTracks(
                tracksOf(
                  state.build,
                  rows.filter((s) => s.chance > 0).map((s) => s.row),
                ),
              )
            }
          >
            {Messages.play()}
          </Button>
          <Button
            size="small"
            variant={one !== null ? "contained" : "outlined"}
            aria-pressed={one !== null}
            startIcon={<LooksOneOutlinedIcon />}
            onClick={() => void changeMusic({ op: "one", lists, key: one === null ? rows[0]?.row.key ?? null : null })}
          >
            {Messages.oneTrack()}
          </Button>
          <Button
            size="small"
            variant="outlined"
            startIcon={<BalanceIcon />}
            onClick={() => void changeMusic({ op: "balance", lists })}
          >
            {Messages.balance()}
          </Button>
          <Button
            size="small"
            variant="outlined"
            startIcon={<RestartAltIcon />}
            disabled={!changed}
            onClick={() => void changeMusic({ op: "reset", lists })}
          >
            {Messages.reset()}
          </Button>
        </div>
        <div>
          {state.custom && <StagePlaylists state={state} lists={lists} copy={copy} />}
          <Button size="small" variant="contained" startIcon={<AddIcon />} onClick={() => setAdding(true)}>
            {Messages.add()}
          </Button>
        </div>
      </div>
      <div className={styles.bigMix}>
        <Mix
          tall={true}
          one={one}
          rows={rows.map((s) => ({ ...s.row, odds: Math.max(0.001, chanceOf(s)), on: s.chance > 0 }))}
        />
      </div>
      <div className={styles.rows}>
        {on.map(song)}
        {off.length > 0 && <div className={styles.section}>{Messages.off()}</div>}
        {off.map(song)}
      </div>

      <Menu open={menu !== null} anchorEl={menu?.anchor} onClose={() => setMenu(null)}>
        {menu &&
          item(<PlaylistPlayIcon fontSize="small" />, Messages.addToQueue(), (row) =>
            addToQueue(rowTrack(state.build, row)),
          )}
        {menu &&
          !menu.row.silent &&
          one !== menu.row.key && [
            <span key="one">
              {item(
                <LooksOneOutlinedIcon fontSize="small" />,
                Messages.oneTrack(),
                (row) => void changeMusic({ op: "one", lists, key: row.key }),
              )}
            </span>,
          ]}
        {menu &&
          state.custom &&
          !menu.row.added &&
          item(<SwapHorizIcon fontSize="small" />, Messages.replace(), (row) => {
            setEverywhere(row.everywhere ?? false);
            setReplacing(row);
          })}
        {menu &&
          !menu.row.added &&
          item(
            <RestartAltIcon fontSize="small" />,
            Messages.reset(),
            (row) => void changeMusic({ op: "resetSong", lists, key: row.key }),
          )}
        {menu?.row.song && item(<EditOutlinedIcon fontSize="small" />, Messages.edit(), (row) => onSong(row.song!))}
        {menu?.row.added &&
          !menu.row.playlist &&
          item(
            <DeleteOutlineIcon fontSize="small" />,
            Messages.remove(),
            (row) => void changeMusic({ op: "remove", lists, key: row.key }),
          )}
      </Menu>

      {adding && (
        <SongPicker
          state={state}
          title={`${Messages.add()}: ${place.name}`}
          // (For all layouts: a song that one of them has not can still be added.)
          has={
            new Set(
              rows
                .map(({ row }) => row.key)
                .filter((k) => lists.every((l) => state.lists[l].rows.some((r) => r.key === k))),
            )
          }
          onPick={(key) => {
            setAdding(false);
            void changeMusic({ op: "add", lists, key });
          }}
          onClose={() => setAdding(false)}
        />
      )}
      {replacing && (
        <SongPicker
          state={state}
          title={`${Messages.replace()}: ${replacing.was ?? replacing.title}`}
          onlyMine={true}
          has={new Set()}
          onPick={(key) => {
            const { key: old } = replacing;
            setReplacing(null);
            void changeMusic(
              everywhere
                ? { op: "replaceEverywhere", key: old, song: key.slice(2) }
                : { op: "replace", lists, key: old, song: key.slice(2) },
            );
          }}
          onClose={() => setReplacing(null)}
        >
          <ToggleButtonGroup
            size="small"
            exclusive={true}
            value={everywhere}
            onChange={(_, v: boolean | null) => v !== null && setEverywhere(v)}
          >
            <ToggleButton value={false}>{Messages.here()}</ToggleButton>
            <ToggleButton value={true}>{Messages.everywhere()}</ToggleButton>
          </ToggleButtonGroup>
        </SongPicker>
      )}
    </div>
  );
};
