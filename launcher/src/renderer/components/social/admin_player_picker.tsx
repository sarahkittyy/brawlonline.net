import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { MainPicture } from "@/components/main_picture/main_picture";
import { PlayerSearch } from "@/components/player_search/player_search";
import { useMainPictureUrl } from "@/components/profile/character_icon";
import { useSearchText } from "@/lib/hooks/use_search_text";
import { useServices } from "@/services";
import type { AdminPlayer } from "@/services/backend/types";

import { AdminMessages as Messages } from "./admin.messages";

/** Players the search suggests. */
const SUGGESTIONS = 8;

/** One player, found by name or code among every account (an admin's search). `player`: the one picked so far. */
export const AdminPlayerPicker = ({
  player = null,
  onChange,
  without,
  testId,
}: {
  player?: AdminPlayer | null;
  onChange: (player: AdminPlayer | null) => void;
  /** The accounts not to suggest. */
  without?: ReadonlySet<string>;
  testId: string;
}) => {
  const { backendService } = useServices();
  const [text, setText] = useState("");
  const search = useSearchText(text);
  const { data, isFetching } = useQuery({
    queryKey: ["adminPlayers", search],
    queryFn: () => backendService.adminPlayers(search || undefined),
    enabled: player == null,
    staleTime: 30_000,
  });
  return (
    <PlayerSearch
      value={player ? [player] : []}
      onChange={(players) => onChange(players[0] ?? null)}
      options={(data ?? []).filter((p) => !without?.has(p.uid)).slice(0, SUGGESTIONS)}
      loading={isFetching}
      text={text}
      onTextChange={setText}
      getKey={(p) => p.uid}
      getCode={(p) => p.connectCode}
      getName={(p) => p.displayName}
      renderPicture={(p) => <PlayerPicture main={p.main} />}
      placeholder={Messages.findPlayer()}
      max={1}
      testId={testId}
    />
  );
};

export const PlayerPicture = ({ main }: { main?: string }) => (
  <MainPicture url={useMainPictureUrl(main, undefined) ?? null} size={22} />
);
