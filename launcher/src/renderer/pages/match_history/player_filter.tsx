import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { MainPicture } from "@/components/main_picture/main_picture";
import { PlayerSearch } from "@/components/player_search/player_search";
import { useMainPictureUrl } from "@/components/profile/character_icon";
import { useSearchText } from "@/lib/hooks/use_search_text";
import { getCharacterIcon } from "@/lib/utils";
import { SpectateMessages } from "@/pages/home/spectate/spectate.messages";
import { useServices } from "@/services";
import type { MatchOpponent } from "@/services/backend/types";

/** Players filtered by at once (the server's limit). */
const MAX_PLAYERS = 4;

/** Suggestions from the replays on this computer, after the server's. */
const LOCAL_SUGGESTIONS = 8;

/**
 * A tagged player: one the server knows the account played (`uid`), or one only in the replays on this computer
 * (`uid` null: a friend's folder, another account's games, or on staging every replay, which are production's
 * players), shown with their most played character.
 */
export type TaggedPlayer = Omit<MatchOpponent, "uid"> & {
  uid: string | null;
  characterId?: number | null;
  costume?: number | null;
};

/**
 * The suggestions: the server's opponents of the account, then the players of the replays here whose code none of
 * them has.
 */
export const mergeSuggestions = (
  server: readonly MatchOpponent[],
  local: readonly { connectCode: string; displayName: string; characterId: number | null; costume: number | null }[],
): TaggedPlayer[] => {
  const codes = new Set(server.map((p) => p.connectCode.toUpperCase()));
  return [
    ...server,
    ...local
      .filter((p) => p.connectCode && !codes.has(p.connectCode.toUpperCase()))
      .map((p) => ({
        uid: null,
        connectCode: p.connectCode,
        displayName: p.displayName,
        characterId: p.characterId,
        costume: p.costume,
      })),
  ];
};

/**
 * Matches & Replays' player filter (Sarah's board): typing suggests the players the player has played with (their
 * main, name and code) and the players of the replays on this computer; the page shows the sets every tagged player
 * played in.
 */
export const PlayerFilter = ({
  value,
  onChange,
}: {
  value: TaggedPlayer[];
  onChange: (players: TaggedPlayer[]) => void;
}) => {
  const { backendService, replayService } = useServices();
  const [text, setText] = useState("");
  const search = useSearchText(text);
  const full = value.length >= MAX_PLAYERS;
  const server = useQuery({
    queryKey: ["matchOpponents", search],
    queryFn: () => backendService.fetchOpponents(search),
    enabled: !full,
    staleTime: 30_000,
  });
  const local = useQuery({
    queryKey: ["replayPlayers", search],
    queryFn: () => replayService.searchPlayers(search, LOCAL_SUGGESTIONS),
    enabled: !full,
    staleTime: 30_000,
  });
  // (The server's suggestions do not wait on this computer's, nor the other way round.)
  const options = mergeSuggestions(server.data ?? [], local.data ?? []);
  return (
    <PlayerSearch
      value={value}
      onChange={onChange}
      options={options}
      loading={server.isFetching || local.isFetching}
      text={text}
      onTextChange={setText}
      getKey={playerKey}
      getCode={(p) => p.connectCode}
      getName={(p) => p.displayName}
      renderPicture={(p) => <TaggedPicture player={p} size={22} />}
      placeholder={SpectateMessages.search()}
      max={MAX_PLAYERS}
    />
  );
};

const playerKey = (p: TaggedPlayer) => p.uid ?? `code:${p.connectCode.toUpperCase()}`;

/** A tagged player's picture: their main, or for a player of the replays alone their most played character. */
export const TaggedPicture = ({ player, size }: { player: TaggedPlayer; size: number }) => {
  const url = useMainPictureUrl(player.main, player.mainIcon);
  const local = player.characterId != null ? getCharacterIcon(player.characterId, player.costume ?? 0) : null;
  return <MainPicture url={url ?? local ?? null} size={size} />;
};
