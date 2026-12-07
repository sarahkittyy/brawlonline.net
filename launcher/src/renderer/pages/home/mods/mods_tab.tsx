import type { PublicModRoom } from "@accounts/types";
import { withoutIpcPrefix } from "@common/disk_space";
import { BRAWL_NTSC_U_DISC } from "@dolphin/brawl_disc";
import type { GameEntry } from "@dolphin/games/types";
import type {
  ModBuild,
  ModBuildCodes,
  ModBuildFile,
  ModBuildFiles,
  ModBuildInput,
  ModCodeLists,
  ModRoomRequest,
  ModSaveInfo,
  ModSdCardCheck,
  ModsJoinByCodeResult,
  ModsJoinResult,
  ModsSdChoice,
  ModsState,
} from "@dolphin/mods/types";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";

import {
  brawlbackConnected,
  cancelBrawlbackConnect,
  cancelBrawlbackJob,
  connectBrawlback,
  joinBrawlbackRoom,
  leaveBrawlbackRoom,
  useBrawlbackState,
  watchBrawlbackRooms,
} from "@/lib/brawlback/use_brawlback";
import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { usePlay, usePlayDialogs } from "@/lib/dolphin/use_play";
import { cancelGameDownload, installGame, refreshGames, removeGame, useGames, watchGames } from "@/lib/games/use_games";
import { useAccount, useIsAdmin } from "@/lib/hooks/use_account";
import { useLoginModal } from "@/lib/hooks/use_login_modal";
import { useSettings } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useRoomList } from "@/lib/social/use_room_list";
import { useRoomName } from "@/lib/social/use_room_name";
import { ADDONS_SETTINGS_PATH, BRAWLBACK_FLASH_STATE } from "@/pages/settings/addons_settings/paths";
import { useServices } from "@/services";

import type { AddBuildInitial, SaveSectionProps } from "./add_build_dialog";
import { AddBuildDialog, formatSaveSummary } from "./add_build_dialog";
import type { DatabaseCodes } from "./codes_dialog";
import { CodesDialog } from "./codes_dialog";
import type { GameItem } from "./game_items";
import { buildGameItems, roomMod, roomToJoin } from "./game_items";
import { ModsMessages as Messages } from "./mods.messages";
import type { ModsPublicRooms } from "./mods_view";
import { JoinWarningDialog, ModsView, SD_BIG_DIFFERENCE_BYTES, SdCardDialog } from "./mods_view";

/** What Home's tile hands the page: the game to pick (a GameItem key); an accepted invite: the room to join by its
 * code (bug report #470). */
/** What another page asks of this one: a game picked, a room code to join, or one of the two Add dialogs (Home's
 * chips' "+" panel, docs/design/every-game.md §1). */
export type OtherGamesLocationState = {
  game?: string;
  join?: string;
  add?: "game" | "folder";
  /** With `game`: Play it (Home's Play of a machine game), open a room of it (Home's Create room) or play it offline
   * (Home's Launch). */
  play?: "play" | "create" | "offline";
} | null;

/** How long a list stays shown while polls fail (as Home > Overview). */
const STALE_AFTER_MS = 15_000;

// The main process's message, without Electron's "Error invoking remote method '…': Error: ".
const errorText = (err: unknown) => withoutIpcPrefix(err instanceof Error ? err.message : String(err));

type MissingGame = Pick<
  Extract<ModsJoinByCodeResult, { outcome: "no-game" }>,
  "name" | "hash" | "discLabel" | "closest"
>;

/** What keeps the player out of a room: their game's part that differs (as the public rooms'
 * chips say it), or no game of it at all. */
function missingText(missing: MissingGame): string {
  const closest = missing.closest;
  if (!closest) {
    return Messages.noMatchingGame(missing.name, missing.hash);
  }
  if (closest.part === "sd") {
    return closest.roomHasCard ? Messages.sdMissing() : Messages.sdExtra();
  }
  return missing.discLabel?.startsWith("RSB")
    ? Messages.discDiffers(missing.discLabel)
    : Messages.discDiffersGame(missing.discLabel);
}

/** Home > Other Games: the games, mods and the room, from the main process's ModsManager. */
export const ModsTab = React.memo(function ModsTab() {
  const { modsService, backendService } = useServices();
  const currentUser = useAccount((store) => store.user);
  const userData = useAccount((store) => store.userData);
  const { setActivateOnlineOpen } = usePlayDialogs();
  const play = usePlay();
  const { showError, showSuccess } = useToasts();
  const isoPath = useSettings((store) => store.settings.isoPath);
  const [state, setState] = useState<ModsState | null>(null);
  const [hashProgress, setHashProgress] = useState<Record<string, number | null>>({});
  const [startingBuildId, setStartingBuildId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  // The add dialog: closed, a game (a disc), a mod (found in a folder, on the Brawl disc), or a
  // game being edited (editingId).
  const [adding, setAdding] = useState<AddBuildInitial | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);
  const { uid, query } = useRoomList();
  const { rename: renameRoom, adminRename: adminRenameRoom, shown: shownRoomName } = useRoomName("mods");
  const isAdmin = useIsAdmin();
  // The edited Wii game's save in rooms (null: no save section), and a save picked to replace it.
  const [saveInfo, setSaveInfo] = useState<SaveSectionProps["info"] | null>(null);
  const [saveBusy, setSaveBusy] = useState(false);
  const [replacing, setReplacing] = useState<{ source: string; current: ModSaveInfo } | null>(null);
  // The game whose save is being read: an answer for another one (opened before) is dropped.
  const saveFor = useRef<string | null>(null);
  // The page is open: a Play that downloads first starts its room only if the player is still here once the
  // download is whole (Sarah's board, 2026-12-02: "the download should probably continue when you leave and come
  // back, but the play should not").
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  // A room whose game the player does not have (a code typed in, or a public room), or has with
  // a part that differs (`closest`: a code typed in; the public rooms' list shows that itself).
  const [missing, setMissing] = useState<MissingGame | null>(null);
  // A room whose SD card differs from the player's: asked before Dolphin starts (sd_listing.ts).
  const [sdAsk, setSdAsk] = useState<{
    buildId: string;
    code: string;
    check: ModSdCardCheck;
    roomName?: string;
  } | null>(null);
  // Joining loads the host's game (docs/design/room-lobby.md): asked before Dolphin starts.
  const [warnAsk, setWarnAsk] = useState<
    (Extract<ModsJoinResult, { outcome: "warning" }> & { search?: boolean }) | null
  >(null);
  // The Codes dialog (docs/design/room-codes.md): the game, its codes as last kept, its lists.
  const [codesFor, setCodesFor] = useState<string | null>(null);
  const [codes, setCodes] = useState<ModBuildCodes>({ on: [], yours: [] });
  const [codeLists, setCodeLists] = useState<ModCodeLists | null>(null);
  const [databaseCodes, setDatabaseCodes] = useState<DatabaseCodes>({ kind: "idle" });
  const codesForRef = useRef<string | null>(null);
  const openLogin = useLoginModal((s) => s.openModal);
  // Brawlback's rooms, in their own section under ours (docs/design/brawlback-crossplay.md): main lists them while
  // this page is open, and again once an account is connected from here.
  const brawlback = useBrawlbackState();
  const brawlbackSignedIn = brawlbackConnected(brawlback);
  const [brawlbackBusy, setBrawlbackBusy] = useState(false);
  const [brawlbackJoining, setBrawlbackJoining] = useState<string | null>(null);
  // Cancel was clicked on the download a join waits for: that join's refusal is no error to show.
  const brawlbackCancelled = useRef(false);
  const navigate = useNavigate();
  useEffect(() => {
    watchBrawlbackRooms(true);
    return () => watchBrawlbackRooms(false);
  }, []);
  // The catalog's games (dolphin/games): read again each time the page opens, so a new release shows.
  const games = useGames((store) => store.state);
  useEffect(() => {
    watchGames();
    void refreshGames(true);
  }, []);
  const [starting, setStarting] = useState<{ key: string; action: "play" | "create" | "offline" | "download" } | null>(
    null,
  );
  const location = useLocation();
  const initialGame = (location.state as OtherGamesLocationState)?.game ?? null;
  useEffect(() => {
    if (brawlbackSignedIn) {
      watchBrawlbackRooms(true);
    }
  }, [brawlbackSignedIn]);
  const outdated = query.isError && Date.now() - query.dataUpdatedAt > STALE_AFTER_MS;
  let publicRooms: ModsPublicRooms;
  if (!uid) {
    publicRooms = { kind: "logged-out" };
  } else if (query.data && !outdated) {
    // A name just given shows at once, before mm has it in the list.
    const rooms = (query.data.modRooms ?? []).map((r) => ({ ...r, name: shownRoomName(r.code, r.name) }));
    publicRooms = { kind: "ready", rooms };
  } else if (query.isError) {
    publicRooms = { kind: "unreachable" };
  } else {
    publicRooms = { kind: "loading" };
  }
  // The rooms as they are now, for a Play that waited for a download (its own render's list is old by then).
  const latestRooms = useRef(publicRooms);
  latestRooms.current = publicRooms;
  // The disc the catalog's mods are on (Brawl Online's own Brawl), as the room list matches them.
  const catalogDisc = state?.builds.find((b) => b.builtIn && !b.catalogId && b.parts)?.parts?.disc ?? null;
  // The list as the page shows it, for a Play another page asked for (Home's chips).
  const listItems = useMemo(
    () =>
      buildGameItems({
        builds: state?.builds ?? [],
        games,
        rooms: publicRooms.kind === "ready" ? publicRooms.rooms : [],
        starred: [],
        recent: {},
        order: "players",
        catalogDisc,
        discAlone: state?.discAlone,
        roomGames: state?.roomGames,
      }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [state, games, query.data, catalogDisc],
  );

  useEffect(() => {
    let alive = true;
    // The hashes running come with the state (a check started before this tab opened shows), and
    // their progress between states as events.
    void modsService.getState().then((s) => {
      if (alive) {
        setState(s);
        setHashProgress(s.hashing);
      }
    });
    const stop = modsService.onEvent((event) => {
      if (event.type === "state") {
        setState(event.state);
        setHashProgress(event.state.hashing);
      } else if (event.type === "duplicate") {
        showError(Messages.duplicate(event.name));
      } else if (event.type === "hashFailed") {
        showError(Messages.hashFailed(event.name, event.error));
      } else {
        const { id, fraction } = event.progress;
        setHashProgress((p) => ({ ...p, [id]: fraction }));
      }
    });
    return () => {
      alive = false;
      stop();
    };
  }, [modsService, showError]);

  // Brawl Online's own P+ comes and goes with the Brawl disc and P+'s install: asked again when
  // either changes (its state comes as an event).
  const netplayStatus = useDolphinStore((store) => store.netplayStatus);
  useEffect(() => {
    void modsService.getState().catch(() => undefined);
  }, [modsService, isoPath, netplayStatus]);

  // A room needs the player's login in Dolphin (its online connection): logged in, with an online
  // code, and the play key on disk, as Play makes sure (use_play.ts).
  const ensureOnline = useCallback(async (): Promise<boolean> => {
    if (!currentUser) {
      openLogin();
      return false;
    }
    if (!userData?.playKey) {
      setActivateOnlineOpen(true);
      return false;
    }
    await backendService.assertPlayKey(userData.playKey);
    return true;
  }, [currentUser, userData, openLogin, setActivateOnlineOpen, backendService]);

  const start = useCallback(
    async (build: ModBuild, run: () => Promise<void>) => {
      setError(null);
      // A file the player picked that is gone (moved, renamed): the game's edit window, that field red, to pick it
      // again (Sarah's board, 2026-12-02), not a line over the page.
      const files = build.builtIn ? null : await checkFiles(build);
      if (files && files.missing.length > 0) {
        openEdit(files.build, undefined, files.missing);
        return;
      }
      try {
        if (!(await ensureOnline())) {
          return;
        }
      } catch (err) {
        setError(errorText(err));
        return;
      }
      setStartingBuildId(build.id);
      try {
        await run();
      } catch (err) {
        setError(errorText(err));
      } finally {
        setStartingBuildId(null);
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [ensureOnline],
  );

  // Joins a room; one whose SD card differs comes back to ask first (Dolphin starts on Yes).
  // `search`: Play's join of a player waiting; a room gone by then opens the player's own search room instead.
  const joinRoom = async (
    buildId: string,
    code: string,
    sdSync?: ModsSdChoice,
    discOnly?: boolean,
    search?: boolean,
    trustHost?: boolean,
  ) => {
    const result = await modsService.join({
      buildId,
      code,
      uid: uid ?? undefined,
      sdSync,
      discOnly,
      ...(search ? { search: true } : {}),
      ...(trustHost ? { trustHost: true } : {}),
    });
    if (result.outcome === "sd-card") {
      setSdAsk({ buildId: result.buildId, code: result.code, check: result.check, roomName: result.roomName });
    } else if (result.outcome === "warning") {
      setWarnAsk({ ...result, ...(search ? { search: true } : {}) });
    }
  };

  // A code typed by the public rooms: the room's game is looked up, then joined with the player's
  // game with the same hash (or the popup says there is none).
  const joinCode = async (code: string) => {
    setError(null);
    try {
      if (!uid || !(await ensureOnline())) {
        return;
      }
      const result = await modsService.joinByCode({ uid, code });
      if (result.outcome === "no-game") {
        // A catalog game the player does not have, or has a release behind: its download, then the join, as the room
        // list's Join does.
        // The catalog as main has it now (an invite's join runs as the page opens, maybe before it was read).
        if (result.room && !useGames.getState().state) {
          await refreshGames(false);
        }
        const catalog = useGames.getState().state;
        const entry = result.room
          ? roomMod(result.room, catalog?.games ?? [], catalog?.icons, catalogDisc)?.entry
          : null;
        if (result.room && entry && entry.status !== "installed") {
          await installAndJoin(result.room, entry);
        } else {
          setMissing(result);
        }
      } else if (result.outcome === "sd-card") {
        setSdAsk({ buildId: result.buildId, code: result.code, check: result.check, roomName: result.roomName });
      } else if (result.outcome === "warning") {
        setWarnAsk(result);
      }
    } catch (err) {
      setError(errorText(err));
    }
  };

  /** The game's files on this computer and current: its download first when it needs one. Null when it did not
   * get there (cancelled, failed: the panel says why; or no Brawl disc is set). */
  const readyBuild = async (entry: GameEntry | undefined, build: ModBuild | undefined): Promise<ModBuild | null> => {
    if (!entry || entry.status === "installed") {
      return build ?? null;
    }
    if (!isoPath) {
      showError(Messages.needsBrawlDisc());
      return null;
    }
    if (!(await installGame(entry.game.id))) {
      return null;
    }
    // The download told the games manager: its list has the game now.
    const fresh = await modsService.getState();
    setState(fresh);
    return fresh.builds.find((b) => b.catalogId === entry.game.id) ?? null;
  };

  /**
   * Play: a search made of rooms (docs/design/play-anything.md section 5), Project+'s too: not Unranked, only its
   * whole-machine rooms (Sarah's board, 2026-12-02: "this shouldn't queue you into unranked"). It joins the public
   * room of the game where a player waits, else opens a public room and waits in the game. Create room opens the
   * player's own.
   */
  const playGame = async (item: GameItem, action: "play" | "create", isPublic: boolean) => {
    if (starting) {
      return;
    }
    setError(null);
    setStarting({ key: item.key, action });
    try {
      const build = await readyBuild(item.entry, item.build);
      if (!build || !mounted.current) {
        return;
      }
      const rooms = latestRooms.current;
      const waiting =
        action === "play" && rooms.kind === "ready"
          ? roomToJoin({ ...item, build }, rooms.rooms, state?.status?.room?.code ?? null, uid)
          : null;
      // A search that opens its own room: a room for two (main closes its other slots once it is open).
      const host = () =>
        modsService.host({
          buildId: build.id,
          public: action === "play" ? true : isPublic,
          uid: uid ?? undefined,
          ...(action === "play" ? { search: true } : {}),
        });
      // The player waiting there left before the join (the room is gone): the search goes on in a room of its own.
      await start(build, () =>
        waiting ? joinRoom(build.id, waiting.code, undefined, undefined, true).catch(host) : host(),
      );
    } catch (err) {
      setError(errorText(err));
    } finally {
      setStarting(null);
    }
  };

  /** Download (the panel's button for a catalog game not on this computer): the download alone, Play after it. */
  const downloadGame = async (item: GameItem) => {
    if (starting) {
      return;
    }
    setError(null);
    setStarting({ key: item.key, action: "download" });
    try {
      await readyBuild(item.entry, item.build);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setStarting(null);
    }
  };

  /**
   * "Play offline" (the games sidebar's right click; Sarah's board, 2026-12-02): the game alone, nothing online, so no
   * login. Project+ is the Play offline of the sidebar's Play (P+'s own card and save); any other game plays on its
   * rooms' save (mods_manager.ts playOffline), what is here as it is, a catalog game not here downloaded first.
   */
  const playOffline = async (item: GameItem) => {
    if (starting) {
      return;
    }
    setError(null);
    if (item.pplus) {
      await play({ offlineOnly: true, bootGame: true });
      return;
    }
    setStarting({ key: item.key, action: "offline" });
    try {
      const build = item.build && !item.missing ? item.build : await readyBuild(item.entry, item.build);
      if (!build || !mounted.current) {
        return;
      }
      // A file the player picked that is gone: its edit window, as for a room.
      const files = build.builtIn ? null : await checkFiles(build);
      if (files && files.missing.length > 0) {
        openEdit(files.build, undefined, files.missing);
        return;
      }
      setStartingBuildId(build.id);
      try {
        await modsService.playOffline(build.id);
      } finally {
        setStartingBuildId(null);
      }
    } catch (err) {
      setError(errorText(err));
    } finally {
      setStarting(null);
    }
  };

  // Two searches waiting alone in their own rooms of the same game become one room: main does it
  // (mods_manager.ts findSearchToJoin), as the launcher's window is behind Dolphin's then.

  /** Join on a room of a catalog game the player does not have: its download, then the join. */
  const installAndJoin = async (room: PublicModRoom, entry: GameEntry) => {
    if (starting) {
      return;
    }
    setError(null);
    setStarting({ key: `catalog:${entry.game.id}`, action: "play" });
    try {
      const build = await readyBuild(entry, undefined);
      if (build && mounted.current) {
        await start(build, () => joinRoom(build.id, room.code));
      }
    } catch (err) {
      setError(errorText(err));
    } finally {
      setStarting(null);
    }
  };

  // An invite accepted (invite_notifications.tsx): the room joins as a code typed here, once per arrival.
  const joinAsked = useRef<string | null>(null);
  useEffect(() => {
    const join = (location.state as OtherGamesLocationState)?.join;
    if (!join || joinAsked.current === location.key) {
      return;
    }
    joinAsked.current = location.key;
    // Off the address, so going back here does not join again.
    navigate(location.pathname, { replace: true, state: null });
    void joinCode(join);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [location.key]);

  // Home's "+" panel: Add game or Add mod folder opens here, once per arrival.
  const addAsked = useRef<string | null>(null);
  useEffect(() => {
    const add = (location.state as OtherGamesLocationState)?.add;
    if (!add || addAsked.current === location.key) {
      return;
    }
    addAsked.current = location.key;
    navigate(location.pathname, { replace: true, state: null });
    if (add === "folder") {
      void onAddFolder();
    } else {
      setEditingId(null);
      setAdding({ kind: "game", name: "", discPath: null, launcherPath: null, sdPath: null, brawlDisc: isoPath });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [location.key]);

  // Home's Play or Launch of a machine game (docs/design/every-game.md): that game's Play here, once per arrival,
  // when the list has it.
  const playAsked = useRef<string | null>(null);
  const playWanted = (location.state as OtherGamesLocationState)?.play;
  const playKey = (location.state as OtherGamesLocationState)?.game;
  useEffect(() => {
    if (!playWanted || !playKey || playAsked.current === location.key) {
      return;
    }
    const item = listItems.find((i) => i.key === playKey);
    if (!item) {
      return;
    }
    playAsked.current = location.key;
    navigate(location.pathname, { replace: true, state: { game: playKey } });
    if (playWanted === "offline") {
      void playOffline(item);
    } else {
      void playGame(item, playWanted, true);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [location.key, listItems]);

  const openGameFolder = (item: GameItem) => {
    const file = item.build?.sdPath ?? item.build?.launcherPath ?? item.build?.discPath;
    if (file) {
      window.electron.shell.showItemInFolder(file);
    }
  };

  const sdAskBody = (check: ModSdCardCheck) => {
    if (check.kind !== "differs") {
      return Messages.sdAskBodyUnknown();
    }
    const mb = Messages.megabytes(check.bytes);
    return check.filesKnown ? Messages.sdAskBody(mb, check.files) : Messages.sdAskBodyNoFiles(mb);
  };

  const onSdAnswer = (choice: "yes" | "overwrite" | "no") => {
    const ask = sdAsk;
    setSdAsk(null);
    const build = ask && state?.builds.find((b) => b.id === ask.buildId);
    if (!ask || !build || choice === "no") {
      return;
    }
    void start(build, () => joinRoom(ask.buildId, ask.code, choice));
  };

  const onWarnAnswer = (yes: boolean) => {
    const ask = warnAsk;
    setWarnAsk(null);
    const build = ask && state?.builds.find((b) => b.id === ask.buildId);
    if (!ask || !build || !yes) {
      return;
    }
    void start(build, () => joinRoom(ask.buildId, ask.code, undefined, false, ask.search, true));
  };

  // The Add a game dialog's codes line: the codesets on a mod's SD card (stable, so the dialog looks once a card).
  const findCardCodes = useCallback(
    (sdPath: string, discPath: string) => modsService.cardCodesets(sdPath, discPath),
    [modsService],
  );

  const onAdd = async (input: ModBuildInput) => {
    try {
      if (editingId) {
        // A disc not shown is left as it is (it follows the Settings disc).
        const { discPath: _disc, ...rest } = input;
        await modsService.updateBuild(editingId, adding?.settingsDisc ? rest : input);
      } else {
        await modsService.addBuild(input);
      }
      setAdding(null);
    } catch (err) {
      showError(err);
    }
  };

  const onAddFolder = async () => {
    const result = await window.electron.common.showOpenDialog({ properties: ["openDirectory"] });
    const folder = result.canceled ? null : result.filePaths[0];
    if (!folder) {
      return;
    }
    try {
      const parts = await modsService.inspectFolder(folder);
      setEditingId(null);
      setAdding({
        kind: "mod",
        name: parts.name,
        discPath: isoPath,
        settingsDisc: true,
        launcherPath: parts.launcherPath,
        sdPath: parts.sdPath,
      });
    } catch (err) {
      showError(err);
    }
  };

  // The game as it is now and its files that are gone; as it was, none gone, when the check fails or takes long (a
  // drive that does not answer).
  const checkFiles = (build: ModBuild): Promise<ModBuildFiles> => {
    const asIs: ModBuildFiles = { build, missing: [] };
    return Promise.race([
      modsService.checkFiles(build.id).catch(() => asIs),
      new Promise<ModBuildFiles>((resolve) => setTimeout(() => resolve(asIs), 2000)),
    ]);
  };

  // The edit window: the game's files (any that are gone in red), and a Wii game's save.
  const editBuild = async (build: ModBuild) => {
    if (build.builtIn) {
      openEdit(build);
      return;
    }
    const files = await checkFiles(build);
    openEdit(files.build, undefined, files.missing);
  };
  const openEdit = (build: ModBuild, highlight?: AddBuildInitial["highlight"], missing?: ModBuildFile[]) => {
    setEditingId(build.id);
    // A name the launcher picked shows empty, so it keeps following the game's files.
    setAdding({
      kind: "edit",
      builtIn: build.builtIn,
      name: build.autoName && !build.builtIn ? "" : build.name,
      discPath: build.discPath,
      launcherPath: build.launcherPath ?? null,
      sdPath: build.sdPath ?? null,
      cardCodes: build.cardCodes ?? null,
      highlight,
      missing,
      settingsDisc:
        !build.builtIn && !!isoPath && build.discPath === isoPath && build.parts?.disc === BRAWL_NTSC_U_DISC,
    });
    saveFor.current = build.id;
    setSaveInfo("loading");
    modsService
      .saveInfo(build.id)
      .then((info) => saveFor.current === build.id && setSaveInfo(info ?? "not-ready"))
      .catch((err) => {
        if (saveFor.current === build.id) {
          setSaveInfo(null);
          showError(errorText(err));
        }
      });
  };

  const runImport = async (source: string) => {
    if (!editingId) {
      return;
    }
    setSaveBusy(true);
    try {
      const result = await modsService.importSave(editingId, source);
      if (saveFor.current === editingId) {
        setSaveInfo(result.save);
      }
      showSuccess(Messages.saveImported());
    } catch (err) {
      showError(errorText(err));
    } finally {
      setSaveBusy(false);
    }
  };

  const editingGameCube = state?.builds.find((b) => b.id === editingId)?.platform === "gamecube";

  const importOrConfirm = async (source: string) => {
    // A save the game has already is replaced only once the player says so (it is kept aside).
    if (saveInfo && typeof saveInfo === "object" && saveInfo.files > 0) {
      setReplacing({ source, current: saveInfo });
      return;
    }
    await runImport(source);
  };

  const onImportSave = async (from: "file" | "folder" | "own") => {
    const own = from === "own" && saveInfo && typeof saveInfo === "object" ? saveInfo.ownDolphin : null;
    if (own) {
      await importOrConfirm(own.folder);
      return;
    }
    const filter = editingGameCube
      ? { name: Messages.gcSaveFileFilter(), extensions: ["gci", "raw", "gcp"] }
      : { name: Messages.saveFileFilter(), extensions: ["bin"] };
    const result = await window.electron.common.showOpenDialog(
      from === "file" ? { properties: ["openFile"], filters: [filter] } : { properties: ["openDirectory"] },
    );
    const source = result.canceled ? null : result.filePaths[0];
    if (source) {
      await importOrConfirm(source);
    }
  };

  const openCodes = (build: ModBuild) => {
    codesForRef.current = build.id;
    setCodesFor(build.id);
    setCodes(build.codes ?? { on: [], yours: [] });
    setCodeLists(null);
    setDatabaseCodes({ kind: "idle" });
    modsService
      .codeLists(build.id)
      .then((result) => {
        if (codesForRef.current === build.id) {
          setCodes(result.codes);
          setCodeLists(result.lists);
        }
      })
      .catch((err) => {
        showError(errorText(err));
        setCodesFor(null);
      });
  };

  // Each change is kept at once; the main process's checked codes come back.
  const changeCodes = (next: ModBuildCodes) => {
    const id = codesFor;
    if (!id) {
      return;
    }
    const before = codes;
    setCodes(next);
    modsService
      .setCodes(id, next)
      .then((kept) => codesForRef.current === id && setCodes(kept))
      .catch((err) => {
        showError(errorText(err));
        if (codesForRef.current === id) {
          setCodes(before);
        }
      });
  };

  const loadDatabaseCodes = () => {
    const id = codesFor;
    if (!id) {
      return;
    }
    setDatabaseCodes({ kind: "loading" });
    modsService
      .databaseCodes(id)
      .then((list) => codesForRef.current === id && setDatabaseCodes({ kind: "ready", codes: list }))
      .catch((err) => codesForRef.current === id && setDatabaseCodes({ kind: "failed", error: errorText(err) }));
  };

  const codesBuild = state?.builds.find((b) => b.id === codesFor) ?? null;

  const onRequest = (request: ModRoomRequest) => {
    void modsService.request(request).catch(showError);
  };

  // The player's game of the room that differs from it (still in the list).
  const missingGame = (missing?.closest && state?.builds.find((b) => b.id === missing.closest!.buildId)) || null;

  return (
    <>
      <ModsView
        state={state}
        publicRooms={publicRooms}
        onLogIn={openLogin}
        hashProgress={hashProgress}
        startingBuildId={startingBuildId}
        error={error}
        onControllerChange={(controller) => void modsService.setController(controller).catch(showError)}
        onConfigureControllers={() => void modsService.configureControllers().catch(showError)}
        onRefreshControllers={() => void modsService.refreshControllers().catch(() => undefined)}
        onDismissError={() => void modsService.dismissError().catch(() => undefined)}
        onAddBuild={() => {
          setEditingId(null);
          setAdding({ kind: "game", name: "", discPath: null, launcherPath: null, sdPath: null, brawlDisc: isoPath });
        }}
        onEditBuild={(build) => void editBuild(build)}
        onAddFolder={() => void onAddFolder()}
        onRemoveBuild={(build) => void modsService.removeBuild(build.id).catch(showError)}
        onCodes={openCodes}
        onHost={(build, isPublic) =>
          void start(build, () => modsService.host({ buildId: build.id, public: isPublic, uid: uid ?? undefined }))
        }
        onJoin={(build, code, discOnly) => void start(build, () => joinRoom(build.id, code, undefined, discOnly))}
        onJoinCode={(code) => void joinCode(code)}
        onSetRoomGame={(roomHash, buildId) => void modsService.setRoomGame(roomHash, buildId).catch(showError)}
        checkRoomCards={
          uid ? (roomRoot, buildIds) => modsService.checkRoomCards({ uid, roomRoot, buildIds }) : undefined
        }
        onMissingGame={(name, hash) => setMissing({ name, hash })}
        // The room's part that differs: the game's edit window, that field pulsing gold.
        onFixBuild={(build, part) => openEdit(build, part)}
        onRequest={onRequest}
        yourRoom={
          query.data?.yourRoom?.kind === "mods"
            ? { ...query.data.yourRoom, name: shownRoomName(query.data.yourRoom.code, query.data.yourRoom.name) }
            : null
        }
        onRenameRoom={renameRoom}
        onAdminRenameRoom={isAdmin ? adminRenameRoom : undefined}
        onCopyCode={(code) => {
          void navigator.clipboard.writeText(code).then(() => showSuccess(Messages.copied()));
        }}
        games={games}
        initialGame={initialGame}
        starting={starting}
        onPlay={(item) => void playGame(item, "play", true)}
        onPlayOffline={(item) => void playOffline(item)}
        onDownload={(item) => void downloadGame(item)}
        onCreate={(item, isPublic) => void playGame(item, "create", isPublic)}
        onCancelDownload={cancelGameDownload}
        onDeleteGame={(item) => {
          if (item.build?.catalogId) {
            void removeGame(item.build.catalogId).catch((err) => showError(errorText(err)));
          }
        }}
        onOpenGameFolder={openGameFolder}
        onInstallAndJoin={(room, entry) => void installAndJoin(room, entry)}
        brawlback={{
          state: brawlback,
          joiningId: brawlbackJoining,
          busy: brawlbackBusy,
          onConnect: () => {
            setBrawlbackBusy(true);
            void connectBrawlback().finally(() => setBrawlbackBusy(false));
          },
          onCancelConnect: cancelBrawlbackConnect,
          onSetUp: () => navigate(ADDONS_SETTINGS_PATH, { state: BRAWLBACK_FLASH_STATE }),
          // Main's reason (full, a wrong password, gone, a game that can't be played here), as it gives it.
          onJoin: (room, password) => {
            setBrawlbackJoining(room.id);
            brawlbackCancelled.current = false;
            joinBrawlbackRoom(room.id, password)
              .catch((err) => !brawlbackCancelled.current && showError(err))
              .finally(() => setBrawlbackJoining((id) => (id === room.id ? null : id)));
          },
          onLeave: leaveBrawlbackRoom,
          onCancelJob: () => {
            brawlbackCancelled.current = true;
            cancelBrawlbackJob();
          },
        }}
      />
      <CodesDialog
        open={codesBuild !== null}
        game={codesBuild?.name ?? ""}
        gameId={codesBuild?.gameId}
        codes={codes}
        lists={codeLists}
        database={databaseCodes}
        locked={!!state?.running && state.runningBuildId === codesFor}
        onChange={changeCodes}
        onLoadDatabase={loadDatabaseCodes}
        onClose={() => {
          codesForRef.current = null;
          setCodesFor(null);
        }}
      />
      <AddBuildDialog
        initial={adding}
        onClose={() => setAdding(null)}
        onAdd={onAdd}
        findCardCodes={findCardCodes}
        save={
          saveInfo && editingId
            ? {
                gamecube: editingGameCube,
                info: saveInfo,
                busy: saveBusy,
                onImport: (from) => void onImportSave(from).catch((err) => showError(errorText(err))),
                onOpenFolder: () =>
                  void modsService.openSaveFolder(editingId).catch((err) => showError(errorText(err))),
              }
            : null
        }
      />
      <Dialog open={replacing !== null} onClose={() => setReplacing(null)} maxWidth="xs" fullWidth={true}>
        <DialogTitle>{Messages.replaceSaveTitle()}</DialogTitle>
        <DialogContent>{replacing && Messages.replaceSave(formatSaveSummary(replacing.current))}</DialogContent>
        <DialogActions>
          <Button onClick={() => setReplacing(null)}>{Messages.cancel()}</Button>
          <Button
            variant="contained"
            onClick={() => {
              const source = replacing?.source;
              setReplacing(null);
              if (source) {
                void runImport(source);
              }
            }}
          >
            {Messages.replace()}
          </Button>
        </DialogActions>
      </Dialog>
      <SdCardDialog
        open={sdAsk !== null}
        body={sdAsk ? sdAskBody(sdAsk.check) : ""}
        bigDifference={sdAsk?.check.kind === "differs" && sdAsk.check.bytes > SD_BIG_DIFFERENCE_BYTES}
        names={sdAsk?.check.kind === "differs" ? sdAsk.check.names : []}
        files={sdAsk?.check.kind === "differs" ? sdAsk.check.files : 0}
        build={sdAsk ? state?.builds.find((b) => b.id === sdAsk.buildId) : null}
        roomName={sdAsk?.roomName}
        onAnswer={onSdAnswer}
      />
      <JoinWarningDialog
        open={warnAsk !== null}
        hostName={warnAsk?.hostName ?? ""}
        gameName={warnAsk?.gameName ?? ""}
        roomName={warnAsk?.roomName}
        codes={warnAsk?.codes ?? []}
        onAnswer={onWarnAnswer}
      />
      <Dialog open={missing !== null} onClose={() => setMissing(null)} maxWidth="xs" fullWidth={true}>
        <DialogTitle>{missingGame ? Messages.gameDiffersTitle() : Messages.noMatchingGameTitle()}</DialogTitle>
        <DialogContent>{missing && missingText(missing)}</DialogContent>
        <DialogActions>
          {missingGame && missing?.closest && (
            <Button
              onClick={() => {
                const part = missing.closest!.part;
                setMissing(null);
                openEdit(missingGame, part);
              }}
            >
              {Messages.changeGame()}
            </Button>
          )}
          <Button onClick={() => setMissing(null)}>{Messages.ok()}</Button>
        </DialogActions>
      </Dialog>
    </>
  );
});
