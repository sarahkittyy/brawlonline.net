import type { PublicModRoom, PublicRoom } from "@accounts/types";
import { onlineGame, PPLUS_ONLINE_GAME } from "@common/online_games";
import type { Ruleset } from "@common/rulesets";
import type { RoomVisibility } from "@dolphin/hand_off_target";
import { ROOM_VISIBILITIES } from "@dolphin/hand_off_target";
import log from "electron-log";
import React, { useRef, useState } from "react";
import { useNavigate } from "react-router-dom";

import { useGames } from "@/lib/games/use_games";
import { useGameChips } from "@/lib/home_games/use_game_chips";
import type { HomeGame, HomeGames } from "@/lib/home_games/use_home_games";
import { useIsAdmin } from "@/lib/hooks/use_account";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useLoginModal } from "@/lib/hooks/use_login_modal";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useStableCallback } from "@/lib/hooks/use_stable_callback";
import { rulesetForGame, useRememberedRuleset } from "@/lib/rulesets/use_remembered_ruleset";
import { useCreateRoom } from "@/lib/social/use_create_room";
import { useRoomList } from "@/lib/social/use_room_list";
import { useRoomName } from "@/lib/social/use_room_name";
import { GameArt } from "@/pages/home/mods/game_art";
import { playableHere, roomGame } from "@/pages/home/mods/game_items";
import type { OtherGamesLocationState } from "@/pages/home/mods/mods_tab";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";
import { roomRulesName, RulesetChip } from "@/pages/play/ruleset_chip";
import { RulesetPreviewDialog } from "@/pages/rulesets/ruleset_preview_dialog";
import { useServices } from "@/services";

import { PublicRoomsMessages as Messages } from "./public_rooms.messages";
import type { PublicRoomsState } from "./public_rooms_view";
import { PublicRoomsView } from "./public_rooms_view";
import { orderRooms } from "./room_order";
import { roomCustomRuleset } from "./room_ruleset";
import { LOBBY_VISIBILITIES, useDefaultVisibility, visibilityAmong } from "./room_visibility";
import { useJoinRoom } from "./use_join_room";

/** How long a list stays shown while polls fail. */
const STALE_AFTER_MS = 15_000;
/** Set once the player clicks "Create room"; until then the button glows. */
const CREATED_ROOM_STORAGE_KEY = "HAS_CREATED_ROOM";

/** A lobby of a machine game as a row of Home's list (docs/design/every-game.md §1). */
function lobbyRow(room: PublicModRoom): PublicRoom {
  const names = room.playerNames?.length ? room.playerNames : [room.hostName];
  return {
    code: room.code,
    host: room.hostName,
    players: room.players,
    openSlots: room.open,
    mode: "ffa",
    status: room.started ? "in-game" : "waiting",
    names,
    ...(room.hostUid && names.length === 1 ? { uids: [room.hostUid] } : {}),
    ...(room.hostCountry !== undefined && names.length === 1 ? { countries: [room.hostCountry] } : {}),
    joinable: room.players < room.open,
    ...(room.name ? { name: room.name } : {}),
    lobby: true,
  };
}

/**
 * Players online and the public rooms, polled every few seconds while Home > Overview is open. With Home's game
 * chips (`home`, docs/design/every-game.md §1): the rooms of the ticked games first, the lobbies of ticked machine
 * games among them, then under a separator every other game's rooms and lobbies (board card, 2026-12-09: they were
 * hidden; the lobbies of machine games no chip has are the Games page's alone). Each room's game is a picture before it, ticked or not (board card, 2026-12-09: with one game ticked its
 * rooms had none, beside the other games' that had theirs).
 */
export const PublicRooms = React.memo(function PublicRooms({
  home,
  onCreateLobby,
}: {
  home?: HomeGames;
  /** Create room with only machine games ticked: a lobby of the first, on the Games page. */
  onCreateLobby?: (game: HomeGame, isPublic: boolean) => void;
} = {}) {
  const navigate = useNavigate();
  const { backendService } = useServices();
  const { game: clientGame, setGame } = useOnlineGame();
  const gamesState = useGames((store) => store.state);
  const { uid, query } = useRoomList();
  const openLogin = useLoginModal((s) => s.openModal);
  const { join, joiningCode } = useJoinRoom();
  const { create: createRoom, creating } = useCreateRoom();
  const { ruleset } = useRememberedRuleset();
  const { rename, adminRename, shown } = useRoomName("pplus");
  const isAdmin = useIsAdmin();
  /** The ruleset whose rules are shown (a click on a room's ruleset). */
  const [showRuleset, setShowRuleset] = useState<string | null>(null);
  /** A room's custom rules being shown (a click on its "Custom"). */
  const [showCustom, setShowCustom] = useState<Ruleset | null>(null);
  /** The join in progress came from the room code box. */
  const [joiningByCode, setJoiningByCode] = useState(false);
  const [hasCreatedRoom, setHasCreatedRoom] = useLocalStorage(CREATED_ROOM_STORAGE_KEY, false);
  // The ticked games: plugin games by mm's id (P+'s rooms have none), machine games by the library's key.
  const ticked = home?.tickedGames ?? [];
  const pluginTicked = ticked.filter((g) => g.caps.online);
  const lobbyTicked = ticked.filter((g) => !g.caps.online);
  const isTicked = (g: HomeGame | undefined) => !!g && !!home?.ticked.includes(g.item.key);
  // A room's game among the chips, ticked or not (a plugin game no chip has is not listed).
  const pluginOf = (room: PublicRoom) =>
    home?.chips.find((g) => g.caps.online?.id === (room.game || PPLUS_ONLINE_GAME));
  // A lobby's game: a machine game's chip. A machine game no chip has (Brawl Minus, Brawl's own disc, a game the
  // player added) is the Games page's alone: its lobbies are listed there, not on Home (board card, 2026-12-09).
  const lobbyGameOf = (room: PublicModRoom): HomeGame | undefined => {
    if (!home) {
      return undefined;
    }
    const lib = home.library;
    const game = roomGame(room, {
      builds: lib.mods.builds.filter((b) => !b.missing),
      entries: gamesState?.games ?? [],
      catalogDisc: lib.catalogDisc,
      discAlone: lib.mods.discAlone,
      roomGames: lib.mods.roomGames,
      icons: gamesState?.icons,
    });
    if (!game) {
      return undefined;
    }
    const chip = home.chips.find((g) => g.item.key === game.key);
    return chip && !chip.caps.online ? chip : undefined;
  };
  // A room's game: what its picture shows, and which game the client plays to join it.
  const lobbies = new Map<string, HomeGame>();
  const gameOf = (room: PublicRoom) => (room.lobby ? lobbies.get(room.code) : pluginOf(room));
  // Each row is drawn again only when its own props change (RoomRow is memoized): the same room, picture and handlers
  // over a poll that did not change it. Before, every poll (4 s) drew every row again, a frame of 80-100 ms with 60
  // rooms in Storybook, a hitch in the list's scrolling each time (bug report #629, launcher 0.2.45).
  const artCache = useRef(new WeakMap<HomeGame["item"], { coversUrl: string | null; art: React.ReactElement }>());
  const lobbyRows = useRef(new WeakMap<PublicModRoom, PublicRoom>());
  const artOf = (room: PublicRoom) => {
    const g = gameOf(room);
    if (!g) {
      return null;
    }
    const coversUrl = home?.library.coversUrl ?? null;
    const kept = artCache.current.get(g.item);
    if (kept && kept.coversUrl === coversUrl) {
      return kept.art;
    }
    const art = <GameArt item={g.item} coversUrl={coversUrl} size={28} />;
    artCache.current.set(g.item, { coversUrl, art });
    return art;
  };
  // The game Create room makes a room in: the one picked in its menu, any chip's game, ticked or not (board cards,
  // 2026-12-08 and 2026-12-09), until the ticks change; else the ticked plugin game the client plays (the last
  // Play's), the first ticked plugin game, else a machine game alone (a lobby of it).
  const roomPick = useGameChips((s) => s.roomGame);
  const setRoomPick = useGameChips((s) => s.setRoomGame);
  const chips = home?.chips ?? [];
  const createItem =
    chips.find((g) => g.item.key === roomPick) ??
    pluginTicked.find((g) => g.caps.online!.id === clientGame.id) ??
    pluginTicked[0] ??
    lobbyTicked[0];
  const createIn = createItem?.caps.online ? createItem : undefined;
  const createGame = createIn ? onlineGame(createIn.caps.online!.id) : clientGame;
  // Its picture on the button; with several chips, the picture and an arrow open the menu of every chip's game (not
  // only the ticked ones), each with the rules its room starts with.
  const createArt = createItem ? (
    <GameArt item={createItem.item} coversUrl={home?.library.coversUrl ?? null} size={20} />
  ) : undefined;
  const createPick =
    home && chips.length > 1 && createItem
      ? {
          items: chips.map((g) => ({
            key: g.item.key,
            label: g.label,
            art: <GameArt item={g.item} coversUrl={home.library.coversUrl} size={28} />,
            ...(g.caps.online ? { sub: roomRulesName(ruleset, g.caps.online) } : {}),
          })),
          picked: createItem.item.key,
          onPick: setRoomPick,
        }
      : undefined;
  // The kind of room Create room opens: the box ticked in its menu. A lobby has two kinds only.
  const [defaultVisibility, setDefaultVisibility] = useDefaultVisibility();
  const visibilities = !home || createIn ? ROOM_VISIBILITIES : LOBBY_VISIBILITIES;
  // The room starts with the ruleset in the box (docs/rulesets-protocol.md §4): the remembered one only when it is
  // the room's game's (mm refuses another game's), else the game's default.
  const create = (visibility: RoomVisibility) => {
    setHasCreatedRoom(true);
    void (async () => {
      if (createGame.id !== clientGame.id) {
        await setGame(createGame.id);
      }
      await createRoom(rulesetForGame(ruleset, createGame.id)?.code, visibility);
    })();
  };

  // A failed poll keeps the last list for a little while (the next poll usually replaces it);
  // after that the list is too old to click on.
  const outdated = query.isError && Date.now() - query.dataUpdatedAt > STALE_AFTER_MS;
  let state: PublicRoomsState;
  if (!uid) {
    state = { kind: "logged-out" };
  } else if (query.data && !outdated) {
    // A name just given shows at once, before mm has it in the list.
    // (A room keeps its object, which the query keeps over polls that did not change it, unless its name is new.)
    let rooms: PublicRoom[] = query.data.rooms.map((r) => {
      const name = shown(r.code, r.name);
      return (name ?? null) === (r.name ?? null) ? r : { ...r, name };
    });
    let others: PublicRoom[] = [];
    if (home) {
      rooms = rooms.filter((r) => pluginOf(r));
      for (const room of query.data.modRooms ?? []) {
        const g = lobbyGameOf(room);
        if (g) {
          lobbies.set(room.code, g);
          let row = lobbyRows.current.get(room);
          if (!row) {
            row = lobbyRow(room);
            lobbyRows.current.set(room, row);
          }
          rooms.push(row);
        }
      }
      // The ticked games' rooms on top; the other games' below the separator.
      others = rooms.filter((r) => !isTicked(gameOf(r)));
      rooms = rooms.filter((r) => isTicked(gameOf(r)));
    }
    // Each room's game: on this computer, or a download first (room_order.ts).
    const here = (r: PublicRoom) => {
      const g = gameOf(r);
      return !g || playableHere(g.item);
    };
    state = {
      kind: "ready",
      online: query.data.online,
      rooms: orderRooms(rooms, here),
      others: orderRooms(others, here),
    };
  } else if (query.isError) {
    state = { kind: "unreachable" };
  } else {
    state = { kind: "loading" };
  }

  const yourRoom = query.data?.yourRoom?.kind === "pplus" ? query.data.yourRoom : null;

  const onJoin = useStableCallback((room: PublicRoom) => {
    if (!room.joinable) {
      return;
    }
    if (room.lobby) {
      // A lobby joins on the Games page, which has its download and its "joins with" (mods_tab.tsx).
      const next: OtherGamesLocationState = { join: room.code };
      navigate(OTHER_GAMES_PATH, { state: next });
      return;
    }
    const want = room.game || PPLUS_ONLINE_GAME;
    void (async () => {
      if (home && want !== clientGame.id) {
        await setGame(want);
      }
      await join(room.code);
    })();
  });
  const onShowRuleset = useStableCallback((room: PublicRoom) => {
    if (room.ruleset?.code) {
      setShowRuleset(room.ruleset.code);
    } else {
      setShowCustom(roomCustomRuleset(room));
    }
  });

  return (
    <>
      <PublicRoomsView
        state={state}
        yourRoom={yourRoom}
        onRenameRoom={rename}
        onAdminRenameRoom={isAdmin ? adminRename : undefined}
        joiningCode={joiningCode}
        onJoin={onJoin}
        roomArt={home ? artOf : undefined}
        onJoinCode={async (code) => {
          setJoiningByCode(true);
          try {
            // An Other Games room's code (bug report #767: a player hosted P+ in Other Games and gave out its code)
            // joins on the Games page, as a click on its lobby does; a lookup that fails leaves the code to the game.
            const otherGames = await backendService.isOtherGamesRoom(code).catch((err) => {
              log.warn(`Could not look up room ${code}: ${err}`);
              return false;
            });
            if (otherGames) {
              const next: OtherGamesLocationState = { join: code };
              navigate(OTHER_GAMES_PATH, { state: next });
              return true;
            }
            return await join(code);
          } finally {
            setJoiningByCode(false);
          }
        }}
        joiningByCode={joiningByCode}
        onRetry={() => void query.refetch()}
        onLogIn={openLogin}
        onCreate={
          !home || createIn
            ? create
            : createItem && onCreateLobby
            ? (visibility) => {
                setHasCreatedRoom(true);
                onCreateLobby(createItem, visibility === "public");
              }
            : undefined
        }
        visibility={visibilityAmong(defaultVisibility, visibilities)}
        visibilities={visibilities}
        onVisibility={setDefaultVisibility}
        creating={creating}
        createArt={home ? createArt : undefined}
        createPick={createPick}
        rulesetBox={!home || createIn ? <RulesetChip game={createGame} /> : undefined}
        highlightCreate={!hasCreatedRoom}
        onShowRuleset={onShowRuleset}
      />
      <RulesetPreviewDialog open={showRuleset !== null} code={showRuleset} onClose={() => setShowRuleset(null)} />
      <RulesetPreviewDialog
        open={showCustom !== null}
        custom={showCustom && { title: Messages.customRuleset(), ruleset: showCustom }}
        onClose={() => setShowCustom(null)}
      />
    </>
  );
});
