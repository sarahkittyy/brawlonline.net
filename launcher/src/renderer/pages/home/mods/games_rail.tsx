import { gameDownloadBytes } from "@dolphin/games/types";
import AddRoundedIcon from "@mui/icons-material/AddRounded";
import CreateNewFolderOutlinedIcon from "@mui/icons-material/CreateNewFolderOutlined";
import ErrorOutlineRoundedIcon from "@mui/icons-material/ErrorOutlineRounded";
import FileDownloadOutlinedIcon from "@mui/icons-material/FileDownloadOutlined";
import HistoryRoundedIcon from "@mui/icons-material/HistoryRounded";
import KeyboardDoubleArrowLeftRoundedIcon from "@mui/icons-material/KeyboardDoubleArrowLeftRounded";
import KeyboardDoubleArrowRightRoundedIcon from "@mui/icons-material/KeyboardDoubleArrowRightRounded";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import SortByAlphaRoundedIcon from "@mui/icons-material/SortByAlphaRounded";
import StarBorderRoundedIcon from "@mui/icons-material/StarBorderRounded";
import StarRoundedIcon from "@mui/icons-material/StarRounded";
import Button from "@mui/material/Button";
import Divider from "@mui/material/Divider";
import IconButton from "@mui/material/IconButton";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import type { ReactNode } from "react";
import { useState } from "react";

import { ShellMessages } from "@/app/shell/shell.messages";

import { GameArt } from "./game_art";
import type { GameItem, GameOrder } from "./game_items";
import { needsDownload, playersOf } from "./game_items";
import styles from "./games.module.css";
import { ModsMessages as Messages } from "./mods.messages";

export type GamesRailProps = {
  /** The games, in the order shown (starred first). */
  items: GameItem[];
  pickedKey: string | null;
  coversUrl: string | null;
  order: GameOrder;
  onOrder: (order: GameOrder) => void;
  /** Open: the games' names; closed: their pictures. */
  open: boolean;
  /** The open sidebar lies over the rooms (a narrow page) instead of standing beside them. */
  over?: boolean;
  onToggle: () => void;
  onPick: (item: GameItem) => void;
  onStar: (item: GameItem) => void;
  /** "Play offline": the game alone, no room (after its download, for a catalog game not on this computer). */
  onPlayOffline: (item: GameItem) => void;
  /** Play offline is not available for the game now (a game already running; a download, for one not here). */
  offlineDisabled?: (item: GameItem) => boolean;
  /** The game's files in the file manager (a game on this computer). */
  onOpenFolder: (item: GameItem) => void;
  /** "Delete locally": a downloaded game of the catalog. */
  onDelete: (item: GameItem) => void;
  /** "Remove": a game the player added, off the list (its files stay). */
  onRemove: (item: GameItem) => void;
  onAddBuild: () => void;
  onAddFolder: () => void;
};

const ORDERS: { order: GameOrder; label: () => string; icon: ReactNode }[] = [
  { order: "players", label: Messages.orderPlayers, icon: <PersonOutlineIcon /> },
  { order: "name", label: Messages.orderName, icon: <SortByAlphaRoundedIcon /> },
  { order: "recent", label: Messages.orderRecent, icon: <HistoryRoundedIcon /> },
];

/**
 * The games sidebar (docs/design/play-anything.md; Sarah's board, 2026-12-02: "i like the sidebar. i think it
 * should float at smaller widths and be fixed at bigger widths. starred games above all. 3 sorting options: player
 * count, a-z, and most recent ... buttons at the bottom of the sidebar should have text ... should also show player
 * count even when you don't have it downloaded ... deleting them just in a right click menu"). Closed it is the
 * games' pictures, each with how many play it in the corner; open it is their names. A click picks a game for the
 * panel; the star on its picture's top left corner (hollow, while the row is hovered) pins it to the top; a right click has
 * Play offline (Sarah's board, 2026-12-02: "you should be able to right click any game in the "other games" tab and
 * click "Play Offline""), its folder and, for a downloaded game, Delete locally. Under them, a game on this computer
 * shows its disc's hash in grey, as a room's row says it ("Brawl: 1a2b3c"), not a button (Sarah's board, 2026-12-04:
 * "after all the options, a separator, and then the disk hash, grey so its not a button").
 */
export const GamesRail = (props: GamesRailProps) => {
  const { items, open } = props;
  const [menu, setMenu] = useState<{ item: GameItem; x: number; y: number } | null>(null);
  const close = () => setMenu(null);
  return (
    <aside
      className={clsx(styles.rail, open && styles.railOpen, open && props.over && styles.railOver)}
      data-testid="games-rail"
      data-open={open}
    >
      <div className={styles.railHead}>
        {open && (
          <span className={styles.order} role="group">
            {ORDERS.map(({ order, label, icon }) => (
              <Tooltip key={order} title={label()} placement="top" disableInteractive={true}>
                <button
                  type="button"
                  className={clsx(styles.orderButton, props.order === order && styles.orderOn)}
                  aria-label={label()}
                  aria-pressed={props.order === order}
                  onClick={() => props.onOrder(order)}
                >
                  {icon}
                </button>
              </Tooltip>
            ))}
          </span>
        )}
        <Tooltip title={open ? ShellMessages.foldSidebar() : ShellMessages.openSidebar()} placement="top">
          <IconButton
            size="small"
            color="inherit"
            aria-label={open ? ShellMessages.foldSidebar() : ShellMessages.openSidebar()}
            onClick={props.onToggle}
            data-testid="games-rail-toggle"
          >
            {open ? (
              <KeyboardDoubleArrowRightRoundedIcon fontSize="small" />
            ) : (
              <KeyboardDoubleArrowLeftRoundedIcon fontSize="small" />
            )}
          </IconButton>
        </Tooltip>
      </div>
      <div className={styles.railList}>
        {items.map((item) => {
          const get = needsDownload(item);
          const row = (
            <div
              key={item.key}
              role="button"
              tabIndex={0}
              className={clsx(
                styles.railRow,
                item.key === props.pickedKey && styles.railRowOn,
                get === "install" && !item.missing && styles.railRowOff,
              )}
              aria-pressed={item.key === props.pickedKey}
              aria-label={item.name}
              data-game={item.key}
              onClick={() => props.onPick(item)}
              onKeyDown={(e) => {
                if (e.target === e.currentTarget && (e.key === "Enter" || e.key === " ")) {
                  e.preventDefault();
                  props.onPick(item);
                }
              }}
              onContextMenu={(e) => {
                e.preventDefault();
                setMenu({ item, x: e.clientX, y: e.clientY });
              }}
            >
              <span className={styles.railArt}>
                <GameArt item={item} coversUrl={props.coversUrl} size={40} markOwn={true} />
                <button
                  type="button"
                  className={clsx(styles.star, item.starred && styles.starOn)}
                  aria-label={item.name}
                  aria-pressed={item.starred}
                  data-testid="game-star"
                  onClick={(e) => {
                    e.stopPropagation();
                    props.onStar(item);
                  }}
                >
                  {item.starred ? <StarRoundedIcon /> : <StarBorderRoundedIcon />}
                </button>
                {!open && playersOf(item) > 0 && <span className={styles.corner}>{playersOf(item)}</span>}
                {!open && get === "install" && (
                  <span className={clsx(styles.corner, styles.cornerGet, item.missing && styles.cornerMissing)}>
                    {item.missing ? <ErrorOutlineRoundedIcon /> : <FileDownloadOutlinedIcon />}
                  </span>
                )}
              </span>
              {open && (
                <>
                  <span className={styles.railText}>
                    <span className={styles.railName}>{item.name}</span>
                    {(item.release || get) && (
                      <span className={styles.railSub}>
                        {get === "install" && item.missing && (
                          <span className={styles.railMissing} data-testid="game-missing">
                            <ErrorOutlineRoundedIcon />
                            {Messages.gameFilesMissing()}
                          </span>
                        )}
                        {get === "install" && !item.missing && item.entry && (
                          <>
                            <FileDownloadOutlinedIcon />
                            {Messages.megabytes(gameDownloadBytes(item.entry.game))}
                          </>
                        )}
                        {get !== "install" && item.release}
                      </span>
                    )}
                  </span>
                  {playersOf(item) > 0 && (
                    <span className={styles.railCount} data-testid="game-count">
                      <PersonOutlineIcon />
                      {playersOf(item)}
                    </span>
                  )}
                </>
              )}
            </div>
          );
          return open ? (
            row
          ) : (
            <Tooltip
              key={item.key}
              title={item.missing ? `${item.name}: ${Messages.gameFilesMissing()}` : item.name}
              placement="left"
              disableInteractive={true}
            >
              {row}
            </Tooltip>
          );
        })}
      </div>
      <div className={styles.railFoot}>
        {open ? (
          <>
            <Tooltip title={Messages.addFolderTooltip()} placement="left">
              <Button
                size="small"
                color="inherit"
                startIcon={<CreateNewFolderOutlinedIcon />}
                onClick={props.onAddFolder}
              >
                {Messages.addFolder()}
              </Button>
            </Tooltip>
            <Tooltip title={Messages.addBuildTooltip()} placement="left">
              <Button size="small" color="inherit" startIcon={<AddRoundedIcon />} onClick={props.onAddBuild}>
                {Messages.addBuild()}
              </Button>
            </Tooltip>
          </>
        ) : (
          <>
            <Tooltip title={Messages.addFolder()} placement="left">
              <IconButton size="small" color="inherit" aria-label={Messages.addFolder()} onClick={props.onAddFolder}>
                <CreateNewFolderOutlinedIcon sx={{ fontSize: 18 }} />
              </IconButton>
            </Tooltip>
            <Tooltip title={Messages.addBuild()} placement="left">
              <IconButton size="small" color="inherit" aria-label={Messages.addBuild()} onClick={props.onAddBuild}>
                <AddRoundedIcon sx={{ fontSize: 18 }} />
              </IconButton>
            </Tooltip>
          </>
        )}
      </div>
      <Menu
        open={menu !== null}
        onClose={close}
        anchorReference="anchorPosition"
        anchorPosition={menu ? { top: menu.y, left: menu.x } : undefined}
      >
        {menu && (
          <MenuItem
            disabled={props.offlineDisabled?.(menu.item)}
            onClick={() => {
              close();
              props.onPlayOffline(menu.item);
            }}
            data-testid="game-play-offline"
          >
            {Messages.playOffline()}
          </MenuItem>
        )}
        {menu?.item.build && (
          <MenuItem
            onClick={() => {
              close();
              props.onOpenFolder(menu.item);
            }}
          >
            {Messages.openGameFolder()}
          </MenuItem>
        )}
        {menu?.item.build?.catalogId && (
          <MenuItem
            onClick={() => {
              close();
              props.onDelete(menu.item);
            }}
          >
            {Messages.deleteLocally()}
          </MenuItem>
        )}
        {menu?.item.build && !menu.item.build.builtIn && (
          <MenuItem
            onClick={() => {
              close();
              props.onRemove(menu.item);
            }}
          >
            {Messages.remove()}
          </MenuItem>
        )}
        {menu && !menu.item.build && (
          <MenuItem disabled={true}>
            {Messages.megabytes(menu.item.entry ? gameDownloadBytes(menu.item.entry.game) : 0)}
          </MenuItem>
        )}
        {menu?.item.build?.parts?.disc && [
          <Divider key="hash-line" />,
          // Not a MenuItem: no tabindex, so the arrow keys pass over it.
          <li key="hash" className={styles.menuHash} data-testid="game-disc-hash">
            {Messages.partHash(Messages.discPart(menu.item.build.gameId ?? undefined), menu.item.build.parts.disc)}
          </li>,
        ]}
      </Menu>
    </aside>
  );
};
