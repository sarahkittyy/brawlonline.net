import type { PublicModRoom, YourRoom } from "@accounts/types";
import type { GameEntry, GamesState } from "@dolphin/games/types";
import { gameDownloadBytes } from "@dolphin/games/types";
import type { PartMatch, RoomMatch } from "@dolphin/mods/room_match";
import { matchRoom } from "@dolphin/mods/room_match";
import type {
  ModBuild,
  ModRoomRequest,
  ModRoomSlot,
  ModRoomStatus,
  ModsController,
  ModSdCardCheck,
  ModSdSync,
  ModsState,
} from "@dolphin/mods/types";
import { defaultController } from "@dolphin/mods/types";
import AddRoundedIcon from "@mui/icons-material/AddRounded";
import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import ChevronRightIcon from "@mui/icons-material/ChevronRight";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import ContentCopyRoundedIcon from "@mui/icons-material/ContentCopyRounded";
import DragIndicatorRoundedIcon from "@mui/icons-material/DragIndicatorRounded";
import FileDownloadOutlinedIcon from "@mui/icons-material/FileDownloadOutlined";
import InfoOutlinedIcon from "@mui/icons-material/InfoOutlined";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import IconButton from "@mui/material/IconButton";
import LinearProgress from "@mui/material/LinearProgress";
import Switch from "@mui/material/Switch";
import TextField from "@mui/material/TextField";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import type { ReactNode } from "react";
import { useEffect, useMemo, useRef, useState } from "react";

import { RoomNameMessages } from "@/components/room_name/room_name.messages";
import { RoomNameField } from "@/components/room_name/room_name_field";
import { UserName } from "@/components/user_name/user_name";
import { brawlbackConnected } from "@/lib/brawlback/use_brawlback";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { PublicRoomsMessages } from "@/pages/home/overview/public_rooms/public_rooms.messages";

import type { BrawlbackRoomsViewProps } from "./brawlback_rooms_view";
import { BrawlbackRoomsView } from "./brawlback_rooms_view";
import { CodesChip } from "./codes_dialog";
import { ControllerMenu } from "./controller_menu";
import { GameArt } from "./game_art";
import type { GameItem, GameOrder } from "./game_items";
import { buildGameItems, roomGame, roomMod } from "./game_items";
import { GamePanel } from "./game_panel";
import games from "./games.module.css";
import { GamesRail } from "./games_rail";
import type { CardCheckState } from "./join_with_menu";
import { cardCheckKey, JoinsWith, JoinWithMenu } from "./join_with_menu";
import { ModsMessages as Messages } from "./mods.messages";
import styles from "./mods.module.css";

/** The public Brawl Mods rooms (Home's room list). */
export type ModsPublicRooms =
  | { kind: "logged-out" }
  | { kind: "loading" }
  | { kind: "unreachable" }
  | { kind: "ready"; rooms: PublicModRoom[] };

export type ModsViewProps = {
  /** null while it loads. */
  state: ModsState | null;
  publicRooms: ModsPublicRooms;
  onLogIn: () => void;
  /** The builds being hashed, by id: the share done (0-1), or null while it is not known. */
  hashProgress: Record<string, number | null>;
  /** A build whose host or join is starting Dolphin. */
  startingBuildId: string | null;
  error: string | null;
  onControllerChange: (controller: ModsController) => void;
  onConfigureControllers: () => void;
  onRefreshControllers: () => void;
  /** The player closed the message saying why the last Dolphin closed (state.lastError). */
  onDismissError: () => void;
  onAddBuild: () => void;
  onAddFolder: () => void;
  onEditBuild: (build: ModBuild) => void;
  onRemoveBuild: (build: ModBuild) => void;
  /** The game's Codes dialog (docs/design/room-codes.md). */
  onCodes?: (build: ModBuild) => void;
  onHost: (build: ModBuild, isPublic: boolean) => void;
  /** `discOnly`: the room plays `build`'s disc alone (room_match.ts). */
  onJoin: (build: ModBuild, code: string, discOnly?: boolean) => void;
  /** A room code typed by the public rooms (its game is looked up). */
  onJoinCode: (code: string) => void;
  /** A public room whose game the player does not have. */
  onMissingGame: (name: string, hash: string) => void;
  /** A room's part that differs from the player's game: its edit window, that field pulsing. */
  onFixBuild: (build: ModBuild, part: "disc" | "sd") => void;
  onRequest: (request: ModRoomRequest) => void;
  onCopyCode: (code: string) => void;
  /** The room the player is in, as the server lists it (its name; whether they host it). */
  yourRoom?: YourRoom | null;
  /** The host names their room (empty: no name); throws when the server refused it. */
  onRenameRoom?: (code: string, name: string) => Promise<void>;
  /** An admin account: every room has the pencil, and names it as its host would. */
  onAdminRenameRoom?: (code: string, name: string) => Promise<void>;
  /** "Joins with": rooms of the mod whose build hash is `roomHash` join with this game from now on. */
  onSetRoomGame?: (roomHash: string, buildId: string) => void;
  /** What joining a room whose card is `roomRoot` downloads with each game, by build id (logged in). */
  checkRoomCards?: (roomRoot: string, buildIds: string[]) => Promise<Record<string, ModSdCardCheck>>;
  /** Brawlback's rooms, under ours, for a player who connected Brawlback (brawlback_rooms_view.tsx); absent: none. */
  brawlback?: BrawlbackRoomsViewProps;
  /** The catalog's games (dolphin/games): what it offers, what is here, the download running. null: not read yet. */
  games?: GamesState | null;
  /** The game Home's tile picked (a GameItem key), until the player picks another. */
  initialGame?: string | null;
  /** The game whose Play or Create room is starting. */
  starting?: { key: string; action: "play" | "create" | "offline" | "download" } | null;
  /** Play on the picked game: its search, after its download if it needs one. */
  onPlay?: (item: GameItem) => void;
  /** "Play offline" (the games sidebar's right click): the game alone, no room, after its download if it needs one. */
  onPlayOffline?: (item: GameItem) => void;
  /** Download: a catalog game's download alone (the panel's button for a game not on this computer). */
  onDownload?: (item: GameItem) => void;
  /** Create room on the picked game, after its download if it needs one. */
  onCreate?: (item: GameItem, isPublic: boolean) => void;
  onCancelDownload?: () => void;
  /** "Delete locally", confirmed. */
  onDeleteGame?: (item: GameItem) => void;
  onOpenGameFolder?: (item: GameItem) => void;
  /** Join on a room of a catalog game that is not on this computer: its download, then the join. */
  onInstallAndJoin?: (room: PublicModRoom, entry: GameEntry) => void;
};

/** Whether the next room the player hosts is public: the room panel's switch, as last left (on this computer). */
const HOST_PUBLIC_KEY = "MODS_HOST_PUBLIC";
/** The games sidebar, on this computer: the starred games, the order of the rest, when each was last played, the
 * game picked last, and whether the sidebar is open on a wide page. */
const STARRED_KEY = "OTHER_GAMES_STARRED";
const ORDER_KEY = "OTHER_GAMES_ORDER";
const RECENT_KEY = "OTHER_GAMES_RECENT";
const PICKED_KEY = "OTHER_GAMES_PICKED";
const RAIL_KEY = "OTHER_GAMES_RAIL";
/**
 * The open sidebar stands beside the rooms while the picked game's panel still has Play on its name's line with it
 * there; on a narrower page it lies over them (Sarah's board, 2026-12-02: "it should float at smaller widths and
 * be fixed at bigger widths", then "the sidebar should float before the width forces play onto the next line",
 * then, of a rule that closed it in the window's usual size, "it's weird how it's collapsed / floating by default
 * at regular size": the panel is Play alone since, so the usual window has room for both). The panel's line
 * without Play: its edges, its picture, the gaps and the least its name takes (games.module.css .panel,
 * .panelMain), and the rooms column's scrollbar.
 */
const PANEL_LINE_PX = 14 + 64 + 16 + 150 + 16 + 16 + 12;
/** Between the rooms' column and the sidebar (games.module.css .layout). */
const RAIL_GAP_PX = 14;
/** Until they are measured: the open sidebar (its two Add buttons on a line) and Play with its counts. */
const RAIL_OPEN_GUESS_PX = 240;
const ACTIONS_GUESS_PX = 150;

/** Whether a layout this wide has room for the open sidebar beside the panel on one line. */
export const railFitsBeside = (layoutPx: number, actionsPx: number, railPx: number) =>
  layoutPx >= PANEL_LINE_PX + actionsPx + RAIL_GAP_PX + railPx;
/** How long the public switch shows a click the room file does not say yet. */
const PUBLIC_WAIT_MS = 5000;

/** Home > Other Games (docs/design/brawl-mods.md §8): the player's games and mods, and the room Dolphin runs. */
export const ModsView = (props: ModsViewProps) => {
  const { state, error } = props;
  const status = state?.running ? state.status : null;
  // The running room's game, if it is one of ours: what it is made for.
  const roomBuild = status?.room ? matchRoom(status.room.build, state?.builds ?? []).build ?? undefined : undefined;
  // Why the last Dolphin closed (a kick, a failed join), until the player closes the message; a
  // new room clears it anyway. Closing it also clears it in the launcher (onDismissError), so it
  // stays closed when this page is opened again; `dismissed` hides it until that state arrives.
  const [dismissed, setDismissed] = useState<string | null>(null);
  const running = !!state?.running;
  useEffect(() => {
    if (running) {
      setDismissed(null);
    }
  }, [running]);
  const shownError = error ?? (!state?.running && state?.lastError !== dismissed ? state?.lastError : null);
  // Public or private is the room's: its panel has the switch. A new room opens the way the last one was left.
  const [hostPublic, setHostPublic] = useLocalStorage(HOST_PUBLIC_KEY, true);
  const [starred, setStarred] = useLocalStorage<string[]>(STARRED_KEY, []);
  const [order, setOrder] = useLocalStorage<GameOrder>(ORDER_KEY, "players");
  const [recent, setRecent] = useLocalStorage<Record<string, number>>(RECENT_KEY, {});
  // "" for none: the hook keeps a stored value only when it is of the default's type.
  const [pickedKey, setPickedKey] = useLocalStorage<string>(PICKED_KEY, "");
  const [railChoice, setRailChoice] = useLocalStorage<"open" | "closed">(RAIL_KEY, "open");
  // On a narrow page the sidebar opens over the rooms, for one pick: not remembered.
  const [floating, setFloating] = useState(false);
  const [wide, setWide] = useState(true);
  const layout = useRef<HTMLDivElement>(null);
  const railPx = useRef(RAIL_OPEN_GUESS_PX);
  // Home's tile picked a game.
  const initialGame = props.initialGame;
  useEffect(() => {
    if (initialGame) {
      setPickedKey(initialGame);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialGame]);
  const [deleting, setDeleting] = useState<GameItem | null>(null);
  const listedRooms = props.publicRooms.kind === "ready" ? props.publicRooms.rooms : null;
  const builds = state?.builds;
  const gamesState = props.games ?? null;
  // The catalog's games are played on the Settings disc, which the two built-in games are on too.
  const catalogDisc = builds?.find((b) => b.builtIn && !b.catalogId && b.parts)?.parts?.disc ?? null;
  const discAlone = state?.discAlone;
  const roomGames = state?.roomGames;
  const items = useMemo(
    () =>
      buildGameItems({
        builds: builds ?? [],
        games: gamesState,
        rooms: listedRooms ?? [],
        starred,
        recent,
        order,
        catalogDisc,
        discAlone,
        roomGames,
      }),
    [builds, gamesState, listedRooms, starred, recent, order, catalogDisc, discAlone, roomGames],
  );
  // The picked game: the room's while one runs, else the one picked last, else the first.
  const picked =
    (running && items.find((i) => i.build && i.build.id === state?.runningBuildId)) ||
    items.find((i) => i.key === pickedKey) ||
    items[0] ||
    null;
  const coversUrl = gamesState?.coversUrl ?? null;
  const railOpen = wide ? railChoice === "open" : floating;
  // The page's width against what the panel's line and the open sidebar take: both measured (the theme's font and
  // the game's buttons change them), the sidebar whenever it is open.
  const hasPanel = picked !== null;
  useEffect(() => {
    const el = layout.current;
    if (!el || typeof ResizeObserver === "undefined") {
      return;
    }
    const actions = el.querySelector<HTMLElement>("[data-panel-actions]");
    const rail = el.querySelector<HTMLElement>('[data-testid="games-rail"]');
    const fit = () => {
      if (rail && rail.dataset.open === "true" && rail.offsetWidth > 0) {
        railPx.current = rail.offsetWidth;
      }
      setWide(railFitsBeside(el.clientWidth, actions?.offsetWidth || ACTIONS_GUESS_PX, railPx.current));
    };
    const observer = new ResizeObserver(fit);
    for (const watched of [el, actions, rail]) {
      if (watched) {
        observer.observe(watched);
      }
    }
    return () => observer.disconnect();
  }, [hasPanel]);
  const played = (item: GameItem) => setRecent({ ...recent, [item.key]: Date.now() });
  const toggleStar = (item: GameItem) =>
    setStarred(item.starred ? starred.filter((k) => k !== item.key) : [...starred, item.key]);
  const job = gamesState?.job ?? null;
  const pickedJob = job && picked?.entry?.game.id === job.id ? job : null;
  const pickedError =
    gamesState?.error && picked?.entry?.game.id === gamesState.error.id ? gamesState.error.message : null;
  const busy = !!state?.running || props.startingBuildId !== null || !!props.starting;
  const icons = gamesState?.icons;
  // The games that can play a room: not a catalog game whose files are gone.
  const playable = useMemo(() => (builds ?? []).filter((b) => !b.missing), [builds]);
  /** The mod a room plays, as the catalog knows it (by its card, else its launcher). */
  const modOf = (room: PublicModRoom) => roomMod(room, gamesState?.games ?? [], icons, catalogDisc);
  /** The catalog game a room plays, when Join downloads it first: the player does not have it (or its files are
   * gone), or has the release before the room's. */
  const catalogFor = (room: PublicModRoom): GameEntry | null => {
    const entry = modOf(room)?.entry;
    if (!entry) {
      return null;
    }
    if (!playable.some((b) => b.catalogId === entry.game.id)) {
      return entry;
    }
    return entry.status === "update" && room.build.sd === entry.game.card.root ? entry : null;
  };
  /** A room's game's picture: the game of the list it counts for, else its mod's in the catalog, else its disc's box
   * art. */
  const roomArt = (room: PublicModRoom) => {
    const game = roomGame(room, {
      builds: playable,
      entries: gamesState?.games ?? [],
      catalogDisc,
      discAlone,
      roomGames,
      icons,
    });
    const item = (game && items.find((i) => i.key === game.key)) ?? null;
    const gameId = room.build.discLabel?.split(" ")[0];
    const art = item ? undefined : modOf(room)?.art;
    const shown: GameItem = item ?? {
      key: `room:${room.code}`,
      name: room.build.name,
      pplus: false,
      inQueue: 0,
      inGame: 0,
      starred: false,
      lastPlayed: 0,
      ...(art ? { art } : {}),
      ...(gameId ? { build: { gameId } as ModBuild } : {}),
    };
    return <GameArt item={shown} coversUrl={coversUrl} size={38} />;
  };
  return (
    <div className={styles.page}>
      <div className={styles.head}>
        <h1 className={styles.title}>{Messages.tabLabel()}</h1>
        <Tooltip
          disableInteractive={false}
          placement="bottom-start"
          title={
            <div className={styles.introTip}>
              <p>{Messages.intro()}</p>
            </div>
          }
        >
          <span className={styles.info} tabIndex={0} aria-label={Messages.intro()} data-testid="mods-intro">
            <InfoOutlinedIcon fontSize="small" />
          </span>
        </Tooltip>
        <div className={styles.headControls}>
          {state && (
            <ControllerMenu
              controller={state.controller}
              controllers={state.controllers}
              input={status?.input}
              gameWants={roomBuild ? defaultController(roomBuild) : null}
              onChange={props.onControllerChange}
              onConfigure={props.onConfigureControllers}
              onOpen={props.onRefreshControllers}
            />
          )}
        </div>
      </div>
      {shownError && (
        <div className={clsx(styles.error, styles.dismissable)}>
          <span>{shownError}</span>
          {!error && (
            <IconButton
              size="small"
              aria-label={Messages.dismiss()}
              onClick={() => {
                setDismissed(state?.lastError ?? null);
                props.onDismissError();
              }}
            >
              <CloseRoundedIcon fontSize="small" />
            </IconButton>
          )}
        </div>
      )}
      {/* The picked game and the rooms; the games sidebar on the right (docs/design/play-anything.md). */}
      <div className={games.layout} ref={layout}>
        <div className={games.main}>
          <GamePanel
            item={picked}
            coversUrl={coversUrl}
            job={pickedJob}
            error={pickedError}
            hashProgress={picked?.build ? props.hashProgress[picked.build.id] : undefined}
            starting={
              props.starting && picked && props.starting.key === picked.key && props.starting.action !== "offline"
                ? props.starting.action
                : null
            }
            disabled={busy || (job !== null && !pickedJob)}
            onPlay={() => {
              if (picked) {
                played(picked);
                props.onPlay?.(picked);
              }
            }}
            onDownload={() => picked && props.onDownload?.(picked)}
            onCancelDownload={() => props.onCancelDownload?.()}
            onStar={() => picked && toggleStar(picked)}
            onEdit={picked?.build ? () => props.onEditBuild(picked.build!) : undefined}
            onCodes={picked?.build && props.onCodes ? () => props.onCodes?.(picked.build!) : undefined}
          />
          {state?.running && !state.offline && (
            <RoomPanel
              status={status}
              onRequest={(request) => {
                if (request.op === "public") {
                  setHostPublic(request.public);
                }
                props.onRequest(request);
              }}
              onCopyCode={props.onCopyCode}
              yourRoom={props.yourRoom}
              onRename={props.onRenameRoom}
              onAdminRename={props.onAdminRenameRoom}
              onCodes={roomBuild && props.onCodes ? () => props.onCodes?.(roomBuild) : undefined}
            />
          )}
          <PublicRoomsBlock
            rooms={props.publicRooms}
            ownCode={status?.room?.code ?? null}
            builds={playable}
            discAlone={state?.discAlone}
            roomGames={state?.roomGames}
            onSetRoomGame={props.onSetRoomGame}
            checkRoomCards={props.checkRoomCards}
            disabled={busy || job !== null}
            onJoin={props.onJoin}
            onJoinCode={props.onJoinCode}
            onMissingGame={props.onMissingGame}
            onFixBuild={props.onFixBuild}
            onLogIn={props.onLogIn}
            onAdminRename={props.onAdminRenameRoom}
            catalogFor={props.onInstallAndJoin ? catalogFor : undefined}
            onInstallAndJoin={props.onInstallAndJoin}
            roomArt={roomArt}
            create={
              picked && (
                <>
                  {/* Public / Private for Create room alone (Sarah's board, 2026-12-04): Play's rooms stay public. */}
                  <Tooltip
                    title={Messages.publicRoomTooltip()}
                    placement="top"
                    enterDelay={400}
                    disableInteractive={true}
                  >
                    <label className={clsx(styles.toggle, games.createToggle)}>
                      <Switch
                        size="small"
                        checked={hostPublic}
                        onChange={(e) => setHostPublic(e.target.checked)}
                        data-testid="create-public"
                      />
                      <PublicLabel isPublic={hostPublic} />
                    </label>
                  </Tooltip>
                  <Tooltip title={Messages.hostTooltip()} placement="top" enterDelay={400} disableInteractive={true}>
                    <span>
                      <Button
                        variant="outlined"
                        color="inherit"
                        className={games.create}
                        startIcon={
                          props.starting?.key === picked.key && props.starting.action === "create" ? (
                            <CircularProgress color="inherit" size={14} />
                          ) : (
                            <AddRoundedIcon />
                          )
                        }
                        disabled={
                          busy || job !== null || (!!picked.build && props.hashProgress[picked.build.id] !== undefined)
                        }
                        onClick={() => {
                          played(picked);
                          props.onCreate?.(picked, hostPublic);
                        }}
                        data-testid="game-create"
                      >
                        {PublicRoomsMessages.createRoom()}
                      </Button>
                    </span>
                  </Tooltip>
                </>
              )
            }
          />
          {/* Brawlback's rooms under ours, and only for a player who connected Brawlback (Sarah's board, 2026-12-02:
              "below all the brawlonline rooms, and you can scroll to them, and only when you're integrated"). */}
          {props.brawlback && brawlbackConnected(props.brawlback.state) && <BrawlbackRoomsView {...props.brawlback} />}
        </div>
        {/* A closed sidebar's place is kept while the open one lies over the rooms. */}
        {railOpen && !wide && <span className={games.railSpacer} />}
        <GamesRail
          items={items}
          pickedKey={picked?.key ?? null}
          coversUrl={coversUrl}
          order={order}
          onOrder={setOrder}
          open={railOpen}
          over={!wide}
          onToggle={() => (wide ? setRailChoice(railChoice === "open" ? "closed" : "open") : setFloating(!floating))}
          onPick={(item) => {
            setPickedKey(item.key);
            setFloating(false);
          }}
          onStar={toggleStar}
          onPlayOffline={(item) => {
            played(item);
            props.onPlayOffline?.(item);
          }}
          offlineDisabled={(item) => busy || (job !== null && (!item.build || job.id === item.entry?.game.id))}
          onOpenFolder={(item) => props.onOpenGameFolder?.(item)}
          onDelete={setDeleting}
          onRemove={(item) => item.build && props.onRemoveBuild(item.build)}
          onAddBuild={props.onAddBuild}
          onAddFolder={props.onAddFolder}
        />
      </div>
      {/* "Delete REX?" Yes / No (Sarah's board, 2026-12-02). */}
      <Dialog open={deleting !== null} onClose={() => setDeleting(null)} maxWidth="xs">
        <DialogTitle>{deleting && Messages.deleteGameTitle(deleting.name)}</DialogTitle>
        <DialogActions>
          <Button onClick={() => setDeleting(null)}>{Messages.no()}</Button>
          <Button
            variant="contained"
            onClick={() => {
              const item = deleting;
              setDeleting(null);
              if (item) {
                props.onDeleteGame?.(item);
              }
            }}
          >
            {Messages.yes()}
          </Button>
        </DialogActions>
      </Dialog>
      <SdSyncDialog
        sync={status?.session?.sd_sync ?? null}
        build={state?.builds.find((b) => b.id === state.runningBuildId) ?? null}
        roomName={status?.room?.build.name}
        onRequest={props.onRequest}
      />
    </div>
  );
};

/** An SD card difference this big is rarely a few changed files: more likely another release of the
 * mod (the user's, 2026-10-19), so the question and the download say so. Dolphin's chat uses the
 * same 50 MB (MachineSession.cpp SD_BIG_DIFFERENCE_BYTES). */
export const SD_BIG_DIFFERENCE_BYTES = 50 * 1024 * 1024;

/** Dolphin asks about the SD card itself (docs/design/brawl-mods.md §6.5) only when the card turned
 * out different there after the launcher's own check before the join (SdCardDialog in mods_tab):
 * download the host's card, or leave. Dolphin waits for the answer. */
const SdSyncDialog = ({
  sync,
  build,
  roomName,
  onRequest,
}: {
  sync: ModSdSync | null;
  /** The player's game the room plays, if known. */
  build: ModBuild | null;
  roomName?: string;
  onRequest: (request: ModRoomRequest) => void;
}) => {
  const asking = sync?.step === "ask";
  // Answered: closed until Dolphin asks again (its file says "ask" until it read the answer).
  const [answered, setAnswered] = useState(false);
  useEffect(() => {
    if (!asking) {
      setAnswered(false);
    }
  }, [asking]);
  if (!sync) {
    return null;
  }
  return (
    <SdCardDialog
      open={asking && !answered}
      body={Messages.sdSyncBody(Messages.megabytes(sync.bytes), sync.files, Messages.duration(sync.eta_s))}
      bigDifference={sync.bytes > SD_BIG_DIFFERENCE_BYTES}
      names={sync.names}
      files={sync.files}
      build={build}
      roomName={roomName}
      onAnswer={(choice) => {
        setAnswered(true);
        onRequest({ op: "sd-sync", choice });
      }}
    />
  );
};

/** Joining loads the host's game (docs/design/room-lobby.md): the room's game has started, or this player's game
 * cannot start a lobby with the others (another card, codes its own lists do not have). Which of the player's games
 * joins and the room's, the room's codes, the warning, No / Yes. */
export const JoinWarningDialog = ({
  open,
  hostName,
  gameName,
  roomName,
  codes,
  onAnswer,
}: {
  open: boolean;
  hostName: string;
  gameName: string;
  roomName?: string;
  codes: string[];
  onAnswer: (yes: boolean) => void;
}) => (
  <Dialog open={open} maxWidth="sm" fullWidth={true}>
    <DialogTitle>{Messages.joinWarningTitle(hostName)}</DialogTitle>
    <DialogContent>
      <p className={styles.sdSyncBody}>{Messages.sdSyncGames(gameName, roomName)}</p>
      {codes.length > 0 && (
        <>
          <p className={styles.sdSyncBody}>
            <CodesChip names={codes} />
          </p>
          <div className={styles.sdSyncFiles}>
            <ul>
              {codes.map((name) => (
                <li key={name}>{name}</li>
              ))}
            </ul>
          </div>
        </>
      )}
      <p className={styles.sdSyncWarning}>{Messages.joinWarning()}</p>
    </DialogContent>
    <DialogActions>
      <Button onClick={() => onAnswer(false)}>{Messages.sdSyncNo()}</Button>
      <Button variant="contained" onClick={() => onAnswer(true)}>
        {Messages.sdSyncYes()}
      </Button>
    </DialogActions>
  </Dialog>
);

/** The SD card question (a room's card that differs from the player's): which of the player's
 * games joins and the room's, how much differs, the warning, the largest files that differ, and
 * No / Yes / Yes, and overwrite <the game>'s card. Brawl Online's own P+ has no overwrite (its card
 * stays P+'s; Sarah's board, 2026-10-29). */
export const SdCardDialog = ({
  open,
  body,
  bigDifference,
  names,
  files,
  build,
  roomName,
  onAnswer,
}: {
  open: boolean;
  body: string;
  /** Over SD_BIG_DIFFERENCE_BYTES: "If it's too big, ..." after the body. */
  bigDifference: boolean;
  /** Some of the files that differ, largest first. */
  names: string[];
  /** How many files differ in all. */
  files: number;
  /** The player's game whose card it is, when known. */
  build?: ModBuild | null;
  /** The room's game, as its host named it. */
  roomName?: string;
  onAnswer: (choice: "yes" | "overwrite" | "no") => void;
}) => {
  const shown = names.slice(0, 8);
  const more = Math.max(files, names.length) - shown.length;
  return (
    <Dialog open={open} maxWidth="sm" fullWidth={true}>
      <DialogTitle>{Messages.sdSyncTitle()}</DialogTitle>
      <DialogContent>
        {build && <p className={styles.sdSyncBody}>{Messages.sdSyncGames(build.name, roomName)}</p>}
        <p className={styles.sdSyncBody}>
          {body}
          {bigDifference && ` ${Messages.sdBigDifferenceQuestion()}`}
        </p>
        {build?.builtIn && <p className={styles.sdSyncBody}>{Messages.sdSyncBuiltInKept(build.name)}</p>}
        <p className={styles.sdSyncWarning}>{Messages.sdSyncWarning()}</p>
        {shown.length > 0 && (
          <div className={styles.sdSyncFiles}>
            <div>{Messages.sdSyncFiles()}</div>
            <ul>
              {shown.map((name) => (
                <li key={name}>{name}</li>
              ))}
            </ul>
            {more > 0 && <div>{Messages.sdSyncMoreFiles(more)}</div>}
          </div>
        )}
      </DialogContent>
      <DialogActions>
        <Button onClick={() => onAnswer("no")}>{Messages.sdSyncNo()}</Button>
        <Button variant={build?.builtIn ? "contained" : "outlined"} onClick={() => onAnswer("yes")}>
          {Messages.sdSyncYes()}
        </Button>
        {!build?.builtIn && (
          <Button variant="contained" onClick={() => onAnswer("overwrite")}>
            {build ? Messages.sdSyncOverwriteGame(build.name) : Messages.sdSyncOverwrite()}
          </Button>
        )}
      </DialogActions>
    </Dialog>
  );
};

/**
 * A public room's "2/4": hovering it lists its players, the host crowned (Sarah's board, 2026-12-04). Under the row's
 * own tooltip, as the part chips are. No list from an older server: the count alone.
 */
const RoomPlayersCount = ({ room }: { room: PublicModRoom }) => {
  const count = (
    <span className={styles.roomPlayers} data-testid="room-players">
      <PersonOutlineIcon style={{ fontSize: 16 }} />
      {Messages.roomPlayers(room.players, room.open)}
    </span>
  );
  const names = room.playerNames ?? [];
  if (names.length === 0) {
    return count;
  }
  const hostAt = names.indexOf(room.hostName);
  const list = (
    <div className={styles.roomPlayerNames}>
      {names.map((n, i) => (
        <div key={i}>
          {i === hostAt && <span className={styles.crown}>{"♛ "}</span>}
          {n}
        </div>
      ))}
    </div>
  );
  return (
    <Tooltip title={list} disableInteractive={true}>
      {count}
    </Tooltip>
  );
};

/** One part of a game as rooms compare it ("Brawl: 3f9a1c"), with how the player's compares. */
export const PartChip = ({
  label,
  hash,
  match,
  tooltip,
  onClick,
  extra,
}: {
  label: string;
  hash: string;
  /** After the hash: what joining downloads of it ("15 MB"). */
  extra?: string;
  /** null: shown as it is (the player's own game). */
  match: PartMatch | null;
  tooltip: string;
  onClick?: () => void;
}) => (
  <Tooltip title={tooltip} disableInteractive={true}>
    <span
      role={onClick ? "button" : undefined}
      tabIndex={onClick ? 0 : undefined}
      className={clsx(
        styles.partChip,
        match === "same" && styles.partSame,
        match === "differs" && styles.partDiffers,
        match === "wrong" && styles.partWrong,
        onClick && styles.partClickable,
      )}
      onClick={(e) => {
        if (onClick) {
          e.stopPropagation();
          onClick();
        }
      }}
      onKeyDown={(e) => {
        if (onClick && (e.key === "Enter" || e.key === " ")) {
          e.preventDefault();
          e.stopPropagation();
          onClick();
        }
      }}
    >
      {Messages.partHash(label, hash)}
      {extra && ` · ${extra}`}
      {match === "same" && <CheckRoundedIcon className={styles.partIcon} />}
      {match === "wrong" && <CloseRoundedIcon className={styles.partIcon} />}
      {match === "differs" && <span className={styles.partIcon}>!</span>}
    </span>
  </Tooltip>
);

const PublicRoomsBlock = ({
  rooms,
  ownCode,
  builds,
  discAlone,
  roomGames,
  onSetRoomGame,
  checkRoomCards,
  disabled,
  onJoin,
  onJoinCode,
  onMissingGame,
  onFixBuild,
  onLogIn,
  onAdminRename,
  catalogFor,
  onInstallAndJoin,
  roomArt,
  create,
}: {
  /** The bar's Create room: a room of the picked game (Home's place for it). */
  create?: ReactNode;
  rooms: ModsPublicRooms;
  /** The room this player is in: listed, marked as theirs. */
  ownCode: string | null;
  builds: ModBuild[];
  /** The build hash of each of the player's discs played alone (ModsState.discAlone). */
  discAlone?: Record<string, string>;
  /** The game the player picked for each room mod (ModsState.roomGames). */
  roomGames?: Record<string, string>;
  onSetRoomGame?: (roomHash: string, buildId: string) => void;
  checkRoomCards?: (roomRoot: string, buildIds: string[]) => Promise<Record<string, ModSdCardCheck>>;
  disabled: boolean;
  onJoin: (build: ModBuild, code: string, discOnly?: boolean) => void;
  onJoinCode: (code: string) => void;
  onMissingGame: (name: string, hash: string) => void;
  onFixBuild: (build: ModBuild, part: "disc" | "sd") => void;
  onLogIn: () => void;
  /** An admin account: each room's pencil, as its host has. */
  onAdminRename?: (code: string, name: string) => Promise<void>;
  /** The catalog game a room plays, when the player does not have it. */
  catalogFor?: (room: PublicModRoom) => GameEntry | null;
  onInstallAndJoin?: (room: PublicModRoom, entry: GameEntry) => void;
  /** The room's game's picture, before its lines. */
  roomArt?: (room: PublicModRoom) => ReactNode;
}) => {
  const [code, setCode] = useState("");
  // "Joins with": a game picked for one room only (by its code), each game's card against a
  // room's, and the open menu (`joinAfter`: opened by Join, which joins once a game is picked).
  const [pickedHere, setPickedHere] = useState<Record<string, string>>({});
  const [checks, setChecks] = useState<Record<string, CardCheckState>>({});
  const [menu, setMenu] = useState<{
    code: string;
    anchor: HTMLElement;
    joinAfter: boolean;
  } | null>(null);
  const anchors = useRef(new Map<string, HTMLElement>());
  let content: ReactNode;
  const listed = rooms.kind === "ready" ? rooms.rooms : [];
  const matchOf = (room: PublicModRoom) =>
    matchRoom(room.build, builds, (disc) => discAlone?.[disc], pickedHere[room.code] ?? roomGames?.[room.build.hash]);
  const openMenu = (room: PublicModRoom, match: RoomMatch, anchor: HTMLElement, joinAfter: boolean) => {
    setMenu({ code: room.code, anchor, joinAfter });
    const root = room.build.sd;
    if (!root || !checkRoomCards) {
      return;
    }
    // The sizes: each game whose card is not the room's, asked once (the main process compares
    // them with the room card's listing, as the SD card question at a join does).
    const need = match.choices.filter(
      (b) => b.sdPath && b.parts?.sdCard !== root && checks[cardCheckKey(root, b)] === undefined,
    );
    if (need.length === 0) {
      return;
    }
    const keyed = need.map((b) => [cardCheckKey(root, b), b.id] as const);
    setChecks((c) => ({
      ...c,
      ...Object.fromEntries(keyed.map(([k]) => [k, "checking" as const])),
    }));
    void checkRoomCards(
      root,
      need.map((b) => b.id),
    )
      .catch(() => ({} as Record<string, ModSdCardCheck>))
      .then((result) =>
        setChecks((c) => ({
          ...c,
          ...Object.fromEntries(keyed.map(([k, id]) => [k, result[id] ?? ({ kind: "unknown" } as const)])),
        })),
      );
  };
  if (rooms.kind === "logged-out") {
    content = (
      <div className={styles.centered}>
        <p>{Messages.publicRoomsLoggedOut()}</p>
        <Button variant="outlined" size="small" onClick={onLogIn}>
          {Messages.logIn()}
        </Button>
      </div>
    );
  } else if (rooms.kind === "loading") {
    content = <p className={styles.empty}>{Messages.publicRoomsLoading()}</p>;
  } else if (rooms.kind === "unreachable") {
    content = <p className={styles.empty}>{Messages.publicRoomsUnreachable()}</p>;
  } else if (listed.length === 0) {
    content = <p className={styles.empty}>{Messages.publicRoomsNone()}</p>;
  } else {
    // As Home > Overview's rooms: the whole row joins.
    content = (
      <ul className={styles.roomList}>
        {listed.map((room) => {
          const match = matchOf(room);
          // A game of the catalog the player does not have: Join downloads it first, rather than joining with
          // another game on the same disc and taking the host's card (a stranger's). Not when a game of the
          // player's is the room's (its build or its card), or the one they picked for it. A game they added and the
          // only one to join with is theirs too, unless the catalog knows the room's mod by its card or its launcher
          // (a Cobalt room whose host changed a few files of the card is Cobalt, not the player's REX). Project+
          // alone on the disc, as every new player has it, is no such game.
          const catalogGame = catalogFor?.(room) ?? null;
          const picked = pickedHere[room.code] ?? roomGames?.[room.build.hash];
          const theirs =
            match.joinable &&
            (match.sd === "same" ||
              match.build?.hash === room.build.hash ||
              (!!picked && match.build?.id === picked) ||
              (!catalogGame && match.sure && !!match.build && !match.build.builtIn));
          // A release behind: its update first, whichever game of the player's would join.
          const offer = catalogGame && (catalogGame.status === "update" || !theirs) ? catalogGame : null;
          const build = match.joinable && !offer ? match.build : null;
          // Joining with a game that is only a guess (none is the room's mod or has its card)
          // asks which one first.
          const ask = !!build && !match.sure && match.choices.length > 1;
          const cardCheck = build && room.build.sd ? checks[cardCheckKey(room.build.sd, build)] : undefined;
          const label = match.hasParts
            ? room.build.name
            : Messages.buildName(room.build.name, room.build.hash.slice(0, 8));
          const own = room.code === ownCode;
          const off = disabled || own;
          const gameId = room.build.discLabel?.split(" ")[0];
          const fix = (part: "disc" | "sd") => () => {
            if (match.build) {
              onFixBuild(match.build, part);
            } else {
              onMissingGame(room.build.name, room.build.hash);
            }
          };
          return (
            <li key={room.code}>
              <Tooltip
                title={
                  own
                    ? Messages.yourRoomTooltip()
                    : ask
                    ? Messages.joinWithPickTooltip()
                    : build
                    ? Messages.joinPublicTooltip(match.discOnly ? room.build.name : build.name)
                    : offer
                    ? Messages.megabytes(gameDownloadBytes(offer.game))
                    : match.hasParts && match.disc === "wrong"
                    ? Messages.discDiffers(room.build.discLabel)
                    : match.hasParts && match.sd === "wrong"
                    ? Messages.sdMissing()
                    : Messages.needBuild(room.build.name, room.build.hash.slice(0, 8))
                }
                placement="top"
                enterDelay={600}
                disableInteractive={true}
              >
                <button
                  type="button"
                  className={clsx(styles.roomRow, roomArt && games.roomWithArt, !build && !offer && styles.roomRowOff)}
                  aria-disabled={off}
                  data-room={room.code}
                  onClick={(e) => {
                    if (off) {
                      return;
                    }
                    if (ask) {
                      openMenu(room, match, anchors.current.get(room.code) ?? e.currentTarget, true);
                    } else if (build) {
                      if (match.discOnly) {
                        onJoin(build, room.code, true);
                      } else {
                        onJoin(build, room.code);
                      }
                    } else if (offer) {
                      onInstallAndJoin?.(room, offer);
                    } else if (match.build && match.hasParts) {
                      fix(match.disc === "wrong" ? "disc" : "sd")();
                    } else {
                      onMissingGame(room.build.name, room.build.hash);
                    }
                  }}
                >
                  {roomArt?.(room)}
                  {/* The room's name with its players and Join on one line, the host and game under it, then its
                      parts, codes and "Joins with" in one line that wraps. */}
                  <div className={games.roomBody}>
                    <div className={styles.roomTop}>
                      {onAdminRename ? (
                        <div className={styles.roomHost}>
                          <RoomNameField
                            name={room.name ?? null}
                            fallback={Messages.roomHost(room.hostName)}
                            canEdit={true}
                            onSave={async (name) => onAdminRename(room.code, name)}
                            inButton={true}
                          />
                        </div>
                      ) : (
                        // A room its host didn't name: "alice's room" in grey, so a real name stands out.
                        <div className={clsx(styles.roomHost, !room.name && styles.roomUnnamed)}>
                          {room.name ?? Messages.roomHost(room.hostName)}
                        </div>
                      )}
                      <RoomPlayersCount room={room} />
                      <span className={styles.roomAction}>
                        {own ? (
                          Messages.yourRoomLabel()
                        ) : build ? (
                          <>
                            {Messages.join()}
                            <ChevronRightIcon style={{ fontSize: 18 }} />
                          </>
                        ) : offer ? (
                          <>
                            <FileDownloadOutlinedIcon style={{ fontSize: 15 }} />
                            {Messages.join()}
                            <ChevronRightIcon style={{ fontSize: 18 }} />
                          </>
                        ) : match.hasParts && match.build && match.disc === "wrong" ? (
                          Messages.noJoinDisc()
                        ) : (
                          Messages.noGame()
                        )}
                      </span>
                    </div>
                    <div className={styles.roomGame}>
                      <span className={styles.crown} title={Messages.hostLabel()}>
                        {"♛ "}
                      </span>
                      <UserName
                        user={{
                          uid: room.hostUid,
                          displayName: room.hostName,
                          country: room.hostCountry,
                          badges: room.hostBadges,
                        }}
                        showCode={false}
                        showFlag={true}
                        badgePlace="rooms"
                        className={styles.hostName}
                      />
                      {` · ${label}`}
                    </div>
                    <div className={styles.roomChips}>
                      {match.hasParts && room.build.disc && !offer && (
                        <>
                          <PartChip
                            label={Messages.discPart(gameId)}
                            hash={room.build.disc}
                            match={match.disc}
                            tooltip={
                              match.disc === "same"
                                ? Messages.discMatches()
                                : `${
                                    gameId?.startsWith("RSB")
                                      ? Messages.discDiffers(room.build.discLabel)
                                      : Messages.discDiffersGame(room.build.discLabel)
                                  } ${Messages.fixPartTooltip()}`
                            }
                            onClick={match.disc === "same" ? undefined : fix("disc")}
                          />
                          {(room.build.sd || match.sd === "wrong") && (
                            <PartChip
                              label={Messages.sdPart()}
                              hash={room.build.sd || "-"}
                              match={match.sd}
                              extra={
                                match.sd === "differs" &&
                                cardCheck &&
                                cardCheck !== "checking" &&
                                cardCheck.kind === "differs"
                                  ? Messages.megabytes(cardCheck.bytes)
                                  : undefined
                              }
                              tooltip={
                                match.sd === "same"
                                  ? Messages.sdMatches()
                                  : match.sd === "differs"
                                  ? `${Messages.sdDiffers()} ${Messages.fixPartTooltip()}`
                                  : `${
                                      room.build.sd ? Messages.sdMissing() : Messages.sdExtra()
                                    } ${Messages.fixPartTooltip()}`
                              }
                              onClick={match.sd === "same" || !match.build ? undefined : fix("sd")}
                            />
                          )}
                          {/* The host's codes, which the room runs for everyone (room-codes.md). */}
                          {room.build.codes && room.build.codes.length > 0 && <CodesChip names={room.build.codes} />}
                        </>
                      )}
                      {!own && !offer && (
                        <JoinsWith
                          match={match}
                          anchorRef={(el) => {
                            if (el) {
                              anchors.current.set(room.code, el);
                            } else {
                              anchors.current.delete(room.code);
                            }
                          }}
                          onOpen={(anchor) => {
                            if (!off) {
                              openMenu(room, match, anchor, false);
                            }
                          }}
                        />
                      )}
                    </div>
                  </div>
                </button>
              </Tooltip>
            </li>
          );
        })}
      </ul>
    );
  }
  const menuRoom = menu ? listed.find((r) => r.code === menu.code) ?? null : null;
  const menuMatch = menuRoom ? matchOf(menuRoom) : null;
  const join = () => {
    if (code.trim() && !disabled) {
      onJoinCode(code.trim());
    }
  };
  return (
    <section className={styles.section}>
      <div className={styles.bar}>
        <h2 className={styles.heading}>{Messages.publicRooms()}</h2>
        {rooms.kind !== "logged-out" && (
          <div className={styles.codeBox}>
            <TextField
              size="small"
              variant="outlined"
              fullWidth={false}
              placeholder={Messages.roomCode()}
              value={code}
              inputProps={{ maxLength: 16, "aria-label": Messages.roomCode() }}
              onChange={(e) => setCode(e.target.value.toUpperCase())}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  join();
                }
              }}
            />
            <Tooltip title={Messages.joinTooltip()}>
              <span>
                <Button size="small" disabled={disabled || !code.trim()} onClick={join}>
                  {Messages.join()}
                </Button>
              </span>
            </Tooltip>
          </div>
        )}
        {create}
      </div>
      <div className={styles.room}>
        {content}
        <JoinWithMenu
          anchor={menuRoom ? menu!.anchor : null}
          room={menuRoom?.build ?? null}
          match={menuMatch}
          checks={checks}
          onClose={() => setMenu(null)}
          onPick={(picked, remember) => {
            const joinAfter = menu?.joinAfter;
            setMenu(null);
            if (!menuRoom) {
              return;
            }
            setPickedHere((p) => ({ ...p, [menuRoom.code]: picked.id }));
            if (remember) {
              onSetRoomGame?.(menuRoom.build.hash, picked.id);
            }
            if (joinAfter && !disabled) {
              onJoin(picked, menuRoom.code);
            }
          }}
        />
      </div>
    </section>
  );
};

/** The public switch's label: "Public" on, "Private" off (bug report #282). Both words share one
 *  grid cell, the other one hidden, so the label is as wide as the longer word in any theme's font
 *  and the switch and Host don't move when it flips. */
const PublicLabel = ({ isPublic }: { isPublic: boolean }) => (
  <span className={styles.toggleText}>
    <span className={clsx(!isPublic && styles.toggleTextOff)} aria-hidden={!isPublic}>
      {Messages.publicRoom()}
    </span>
    <span className={clsx(isPublic && styles.toggleTextOff)} aria-hidden={isPublic}>
      {Messages.privateRoom()}
    </span>
  </span>
);

export const RoomPanel = ({
  status,
  onRequest,
  onCopyCode,
  yourRoom,
  onRename,
  onAdminRename,
  onCodes,
}: {
  status: ModRoomStatus | null;
  onRequest: (request: ModRoomRequest) => void;
  onCopyCode: (code: string) => void;
  yourRoom?: YourRoom | null;
  onRename?: (code: string, name: string) => Promise<void>;
  /** An admin account: the pencil even when another player hosts the room. */
  onAdminRename?: (code: string, name: string) => Promise<void>;
  /** The host: the game's Codes dialog (locked while the room is open). */
  onCodes?: () => void;
}) => {
  const [dragFrom, setDragFrom] = useState<number | null>(null);
  // The public switch moves at the click: the room file says it only after Dolphin and the
  // server have (up to ~1.5 s of file polls plus the round trip). Back to the room's value once
  // it agrees, or when it never does (refused, lost).
  const [publicClicked, setPublicClicked] = useState<boolean | null>(null);
  const room = status?.room ?? null;
  const isHost = !!room && room.host === room.you;
  // A lobby before its start (docs/design/room-lobby.md): the host starts it.
  const lobby = !!room?.lobby && room.started === false;
  const roomPublic = room?.public;
  useEffect(() => {
    if (publicClicked === null) {
      return;
    }
    if (roomPublic === publicClicked) {
      setPublicClicked(null);
      return;
    }
    const timer = setTimeout(() => setPublicClicked(null), PUBLIC_WAIT_MS);
    return () => clearTimeout(timer);
  }, [publicClicked, roomPublic]);
  const sessionError = status?.session?.phase === "error" ? status.session.error : undefined;
  const sync = status?.session?.sd_sync;
  let syncLine: string | null = null;
  if (sync?.step === "checking" && sync.checked < 1) {
    syncLine = Messages.sdSyncChecking(Math.floor(sync.checked * 100));
  } else if (sync?.step === "downloading" && sync.total) {
    syncLine = Messages.sdSyncDownloading(
      Math.floor(((sync.done ?? 0) * 100) / sync.total),
      Messages.rate(sync.rate ?? 0),
      Messages.duration(sync.eta_s),
    );
  } else if (sync?.step === "writing") {
    syncLine = Messages.sdSyncWriting(sync.total ? Math.floor(((sync.done ?? 0) * 100) / sync.total) : 0);
  }
  let title: ReactNode = Messages.yourRoom();
  if (room) {
    // The room's name (the server's, once it lists this room), the host's pencil next to it.
    const hostName = room.slots.find((s) => s.slot === room.host)?.player?.displayName;
    const listed = yourRoom?.kind === "mods" && yourRoom.code === room.code ? yourRoom : null;
    title = (
      <RoomNameField
        name={listed?.name ?? null}
        fallback={hostName ? RoomNameMessages.defaultName(hostName) : Messages.inRoom(room.code)}
        canEdit={!!listed && ((isHost && !!onRename) || !!onAdminRename)}
        onSave={async (name) => (isHost && onRename ? onRename(room.code, name) : onAdminRename?.(room.code, name))}
      />
    );
  } else if (status?.kind === "join") {
    title = Messages.joiningRoom();
  } else if (!status) {
    title = Messages.opening();
  }
  return (
    <section className={styles.roomPanel} data-testid="mods-room-panel">
      <div className={styles.roomPanelHead}>
        <div className={styles.roomTitle}>{title}</div>
        {room && (
          <div className={styles.roomActions}>
            <Tooltip title={Messages.copyCode()}>
              <button
                type="button"
                className={styles.codeChip}
                aria-label={Messages.copyCode()}
                onClick={() => onCopyCode(room.code)}
              >
                {room.code}
                <ContentCopyRoundedIcon style={{ fontSize: 13 }} />
              </button>
            </Tooltip>
            <span className={styles.grow} />
            {isHost && (
              <Tooltip title={Messages.publicRoomTooltip()}>
                <label className={styles.toggle}>
                  <Switch
                    size="small"
                    checked={publicClicked ?? room.public}
                    onChange={(e) => {
                      setPublicClicked(e.target.checked);
                      onRequest({ op: "public", public: e.target.checked });
                    }}
                  />
                  <PublicLabel isPublic={publicClicked ?? room.public} />
                </label>
              </Tooltip>
            )}
            {isHost && lobby && (
              <Button size="small" variant="contained" onClick={() => onRequest({ op: "start" })}>
                {Messages.start()}
              </Button>
            )}
            <Tooltip title={Messages.leaveTooltip()}>
              <Button size="small" variant="outlined" color="inherit" onClick={() => onRequest({ op: "leave" })}>
                {Messages.leave()}
              </Button>
            </Tooltip>
          </div>
        )}
      </div>
      <div className={styles.room}>
        {status?.error && <div className={styles.error}>{status.error}</div>}
        {sessionError && <div className={styles.error}>{Messages.sessionError(sessionError)}</div>}
        {status?.lastRequest?.result === "failed" && status.lastRequest.error && (
          <div className={styles.error}>{status.lastRequest.error}</div>
        )}
        {status?.state === "left" && <p className={styles.empty}>{Messages.left()}</p>}
        {syncLine && (
          <div className={styles.progress}>
            <LinearProgress
              variant="determinate"
              value={
                sync?.step === "downloading" || sync?.step === "writing"
                  ? ((sync.done ?? 0) * 100) / (sync.total || 1)
                  : (sync?.checked ?? 0) * 100
              }
            />
            <span>{syncLine}</span>
          </div>
        )}
        {sync?.step === "downloading" && (sync.total ?? 0) > SD_BIG_DIFFERENCE_BYTES && (
          <div className={styles.sdBigDifference}>{Messages.sdBigDifference()}</div>
        )}
        {!room && !status?.error && <LinearProgress />}
        {room && (
          <>
            <div className={styles.roomBuild}>
              {Messages.buildName(room.build.name, room.build.hash.slice(0, 8))}
              {room.build.codes && room.build.codes.length > 0 && (
                <CodesChip names={room.build.codes} onClick={isHost ? onCodes : undefined} />
              )}
            </div>
            {lobby && !isHost && <p className={styles.empty}>{Messages.lobbyWaiting()}</p>}
            <div className={styles.slots}>
              {room.slots.map((slot) => (
                <SlotRow
                  key={slot.slot}
                  slot={slot}
                  lobby={lobby}
                  isHost={isHost}
                  dragging={dragFrom}
                  onDragFrom={setDragFrom}
                  isYou={slot.slot === room.you}
                  isRoomHost={slot.slot === room.host}
                  rttMs={status?.session?.peers?.find((p) => p.slot === slot.slot)?.rttMs}
                  onRequest={onRequest}
                />
              ))}
            </div>
          </>
        )}
      </div>
    </section>
  );
};

const SlotRow = ({
  slot,
  lobby,
  isHost,
  isYou,
  isRoomHost,
  rttMs,
  dragging,
  onDragFrom,
  onRequest,
}: {
  slot: ModRoomSlot;
  /** A lobby before its start: nobody's game runs yet, so nobody is joining it. */
  lobby: boolean;
  isHost: boolean;
  isYou: boolean;
  isRoomHost: boolean;
  rttMs: number | undefined;
  /** The slot whose player the host is dragging, if any. */
  dragging: number | null;
  onDragFrom: (slot: number | null) => void;
  onRequest: (request: ModRoomRequest) => void;
}) => {
  const p = slot.player;
  // The host drags a player to any other slot: an empty one (open or closed), or another
  // player's, and the two swap.
  const draggable = isHost && !!p;
  const target = isHost && dragging !== null && dragging !== slot.slot;
  const [over, setOver] = useState(false);
  // Open/Close shows at the click, like the public switch: the room file says it only after
  // Dolphin and the server have. Back to the room's value once it agrees, or when it never does.
  const [openClicked, setOpenClicked] = useState<boolean | null>(null);
  const roomOpen = slot.open;
  useEffect(() => {
    if (openClicked === null) {
      return;
    }
    if (roomOpen === openClicked) {
      setOpenClicked(null);
      return;
    }
    const timer = setTimeout(() => setOpenClicked(null), PUBLIC_WAIT_MS);
    return () => clearTimeout(timer);
  }, [openClicked, roomOpen]);
  const open = openClicked ?? slot.open;
  return (
    <div
      className={clsx(
        styles.slot,
        !open && styles.closed,
        draggable && styles.draggable,
        target && over && styles.dropTarget,
      )}
      draggable={draggable}
      data-slot={slot.slot}
      onDragStart={(e) => {
        e.dataTransfer.setData("text/plain", String(slot.slot));
        e.dataTransfer.effectAllowed = "move";
        window.setTimeout(() => onDragFrom(slot.slot), 0);
      }}
      onDragEnd={() => onDragFrom(null)}
      onDragOver={(e) => {
        if (target || (isHost && dragging === null)) {
          e.preventDefault();
          e.dataTransfer.dropEffect = "move";
          setOver(true);
        }
      }}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => {
        e.preventDefault();
        setOver(false);
        // The dragged slot, from the drag's data (the state may not have caught up).
        const from = dragging ?? Number(e.dataTransfer.getData("text/plain"));
        if (isHost && from >= 1 && from <= 4 && from !== slot.slot) {
          onRequest({ op: "move", from, to: slot.slot });
        }
        onDragFrom(null);
      }}
    >
      {draggable ? (
        <Tooltip title={Messages.dragTooltip()} placement="left" enterDelay={600} disableInteractive={true}>
          <DragIndicatorRoundedIcon className={styles.dragHandle} fontSize="small" />
        </Tooltip>
      ) : (
        isHost && <span className={styles.dragSpacer} />
      )}
      <span className={styles.slotLabel}>{Messages.slot(slot.slot)}</span>
      {p ? (
        <span className={styles.player}>
          <span className={styles.name}>{p.displayName}</span>
          <span className={styles.code}>{p.connectCode}</span>
          <span className={styles.badge}>
            {p.controller === "wiimote" ? Messages.wiiRemote() : Messages.gameCube()}
          </span>
          {isRoomHost && <span className={styles.badge}>{Messages.hostLabel()}</span>}
          {isYou && <span className={styles.badge}>{Messages.you()}</span>}
          {!p.connected && !lobby && <span className={styles.badge}>{Messages.joiningPlayer()}</span>}
          {rttMs !== undefined && rttMs >= 0 && !isYou && <span className={styles.ping}>{Messages.ping(rttMs)}</span>}
        </span>
      ) : (
        <span className={styles.emptySlot}>{open ? Messages.openSlot() : Messages.closedSlot()}</span>
      )}
      {isHost && !isYou && (
        <span className={styles.slotActions}>
          {p ? (
            <Tooltip title={Messages.kickTooltip()}>
              <Button
                size="small"
                color="secondary"
                sx={{ py: 0 }}
                onClick={() => onRequest({ op: "kick", slot: slot.slot })}
              >
                {Messages.kick()}
              </Button>
            </Tooltip>
          ) : (
            <Button
              size="small"
              sx={{ py: 0 }}
              onClick={() => {
                setOpenClicked(!open);
                onRequest({ op: "slot", slot: slot.slot, open: !open });
              }}
            >
              {open ? Messages.closeSlot() : Messages.openSlotAction()}
            </Button>
          )}
        </span>
      )}
    </div>
  );
};
