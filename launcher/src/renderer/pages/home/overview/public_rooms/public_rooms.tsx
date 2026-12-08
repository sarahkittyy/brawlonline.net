import type { PublicModRoom, PublicRoom } from "@accounts/types";
import { onlineGame, PPLUS_ONLINE_GAME } from "@common/online_games";
import type { Ruleset } from "@common/rulesets";
import React, { useState } from "react";
import { useNavigate } from "react-router-dom";

import { useGames } from "@/lib/games/use_games";
import type { HomeGame, HomeGames } from "@/lib/home_games/use_home_games";
import { useIsAdmin } from "@/lib/hooks/use_account";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useLoginModal } from "@/lib/hooks/use_login_modal";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { rulesetForGame, useRememberedRuleset } from "@/lib/rulesets/use_remembered_ruleset";
import { useCreateRoom } from "@/lib/social/use_create_room";
import { useRoomList } from "@/lib/social/use_room_list";
import { useRoomName } from "@/lib/social/use_room_name";
import { GameArt } from "@/pages/home/mods/game_art";
import { roomGame } from "@/pages/home/mods/game_items";
import type { OtherGamesLocationState } from "@/pages/home/mods/mods_tab";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";
import { RulesetChip } from "@/pages/play/ruleset_chip";
import { RulesetPreviewDialog } from "@/pages/rulesets/ruleset_preview_dialog";

import { PublicRoomsMessages as Messages } from "./public_rooms.messages";
import type { PublicRoomsState } from "./public_rooms_view";
import { PublicRoomsView } from "./public_rooms_view";
import { roomCustomRuleset } from "./room_ruleset";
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
 * chips (`home`, docs/design/every-game.md §1): the rooms of the ticked games only, the lobbies of ticked machine
 * games among them, and each room's game as a picture when several games are ticked.
 */
export const PublicRooms = React.memo(function PublicRooms({
  home,
  onCreateLobby,
}: {
  home?: HomeGames;
  /** Create room with only machine games ticked: a lobby of the first, on the Games page. */
  onCreateLobby?: (game: HomeGame) => void;
} = {}) {
  const navigate = useNavigate();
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
  const several = ticked.length > 1;
  const pluginOf = (room: PublicRoom) =>
    pluginTicked.find((g) => g.caps.online!.id === (room.game || PPLUS_ONLINE_GAME));
  const lobbyGameOf = (room: PublicModRoom) => {
    if (!home || lobbyTicked.length === 0) {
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
    return game ? lobbyTicked.find((g) => g.item.key === game.key) : undefined;
  };
  // A room's game: what its picture shows, and which game the client plays to join it.
  const lobbies = new Map<string, HomeGame>();
  const artOf = (room: PublicRoom) => {
    const g = room.lobby ? lobbies.get(room.code) : pluginOf(room);
    return g ? <GameArt item={g.item} coversUrl={home?.library.coversUrl ?? null} size={28} /> : null;
  };
  // A room is created in the client's game: with several plugin games ticked, the first of them unless the client
  // already plays one of them (the last Play's).
  const createIn = pluginTicked.find((g) => g.caps.online!.id === clientGame.id) ?? pluginTicked[0];
  const createGame = createIn ? onlineGame(createIn.caps.online!.id) : clientGame;
  // The game Create room opens, as a picture on the button (several games can be ticked; a machine game alone makes
  // a lobby of it).
  const createItem = createIn ?? lobbyTicked[0];
  const createArt = createItem ? (
    <GameArt item={createItem.item} coversUrl={home?.library.coversUrl ?? null} size={20} />
  ) : undefined;
  // The room starts with the ruleset in the box (docs/rulesets-protocol.md §4): the remembered one only when it is
  // the room's game's (mm refuses another game's), else the game's default.
  const create = () => {
    setHasCreatedRoom(true);
    void (async () => {
      if (createGame.id !== clientGame.id) {
        await setGame(createGame.id);
      }
      await createRoom(rulesetForGame(ruleset, createGame.id)?.code);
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
    let rooms: PublicRoom[] = query.data.rooms.map((r) => ({ ...r, name: shown(r.code, r.name) }));
    if (home) {
      rooms = rooms.filter((r) => pluginOf(r));
      for (const room of query.data.modRooms ?? []) {
        const g = lobbyGameOf(room);
        if (g) {
          lobbies.set(room.code, g);
          rooms.push(lobbyRow(room));
        }
      }
    }
    // The rooms one can join first, every game's mixed; full rooms below all the others, of every game (2026-12-07);
    // each kind in the server's order.
    const rank = (r: PublicRoom) => (!r.joinable ? 2 : r.status === "in-game" ? 1 : 0);
    rooms = rooms
      .map((room, at) => ({ room, at }))
      .sort((x, y) => rank(x.room) - rank(y.room) || x.at - y.at)
      .map((x) => x.room);
    state = { kind: "ready", online: query.data.online, rooms };
  } else if (query.isError) {
    state = { kind: "unreachable" };
  } else {
    state = { kind: "loading" };
  }

  const yourRoom = query.data?.yourRoom?.kind === "pplus" ? query.data.yourRoom : null;

  return (
    <>
      <PublicRoomsView
        state={state}
        yourRoom={yourRoom}
        onRenameRoom={rename}
        onAdminRenameRoom={isAdmin ? adminRename : undefined}
        joiningCode={joiningCode}
        onJoin={(room) => {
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
        }}
        roomArt={several ? artOf : undefined}
        onJoinCode={async (code) => {
          setJoiningByCode(true);
          try {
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
            : lobbyTicked[0] && onCreateLobby
            ? () => {
                setHasCreatedRoom(true);
                onCreateLobby(lobbyTicked[0]);
              }
            : undefined
        }
        creating={creating}
        createArt={home ? createArt : undefined}
        rulesetBox={!home || pluginTicked.length === 1 ? <RulesetChip game={createGame} /> : undefined}
        highlightCreate={!hasCreatedRoom}
        onShowRuleset={(room) => {
          if (room.ruleset?.code) {
            setShowRuleset(room.ruleset.code);
          } else {
            setShowCustom(roomCustomRuleset(room));
          }
        }}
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
