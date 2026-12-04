import type { ModsState } from "@dolphin/mods/types";
import React, { useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";

import { useGames, watchGames } from "@/lib/games/use_games";
import { useRoomList } from "@/lib/social/use_room_list";
import { buildGameItems } from "@/pages/home/mods/game_items";
import type { OtherGamesLocationState } from "@/pages/home/mods/mods_tab";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";
import { useServices } from "@/services";

import { OtherGamesBlockView } from "./other_games_block_view";

/** The games the player starred in the sidebar of Other Games (mods_view.tsx): first here too. */
const STARRED_KEY = "OTHER_GAMES_STARRED";

function readStarred(): string[] {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(STARRED_KEY) ?? "[]");
    return Array.isArray(parsed) ? parsed.filter((k): k is string => typeof k === "string") : [];
  } catch {
    return [];
  }
}

/** Play: the Other Games block. The games of the player and of the catalog, starred first, then by who plays now. */
export const OtherGamesBlock = React.memo(function OtherGamesBlock() {
  const { modsService } = useServices();
  const [mods, setMods] = useState<Pick<ModsState, "builds" | "discAlone" | "roomGames">>({ builds: [] });
  const builds = mods.builds;
  const games = useGames((store) => store.state);
  const { uid, query } = useRoomList();
  const navigate = useNavigate();
  useEffect(() => {
    watchGames();
    let alive = true;
    void modsService
      .getState()
      .then((state) => alive && setMods(state))
      .catch(() => undefined);
    const stop = modsService.onEvent((event) => {
      if (event.type === "state") {
        setMods(event.state);
      }
    });
    return () => {
      alive = false;
      stop();
    };
  }, [modsService]);
  const rooms = uid && !query.isError ? query.data?.modRooms : undefined;
  const items = useMemo(
    () =>
      buildGameItems({
        builds,
        games,
        rooms: rooms ?? [],
        starred: readStarred(),
        recent: {},
        order: "players",
        catalogDisc: builds.find((b) => b.builtIn && !b.catalogId && b.parts)?.parts?.disc ?? null,
        discAlone: mods.discAlone,
        roomGames: mods.roomGames,
      }).filter((item) => !item.pplus),
    [builds, mods.discAlone, mods.roomGames, games, rooms],
  );
  const open = (game?: string) => {
    const state: OtherGamesLocationState = game ? { game } : null;
    navigate(OTHER_GAMES_PATH, { state });
  };
  return (
    <OtherGamesBlockView
      items={items}
      coversUrl={games?.coversUrl ?? null}
      onOpen={() => open()}
      onPick={(item) => open(item.key)}
    />
  );
});
