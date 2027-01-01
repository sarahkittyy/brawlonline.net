import { useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";

import { MainPicture } from "@/components/main_picture/main_picture";
import { PlayerSearch } from "@/components/player_search/player_search";
import { useMainPictureUrl } from "@/components/profile/character_icon";
import { useSearchText } from "@/lib/hooks/use_search_text";
import { useSocial } from "@/lib/social/use_social";
import { useServices } from "@/services";

export type PickedPlayer = { uid: string; displayName: string; connectCode: string; main?: string; mainIcon?: string };

/** A whole connect code (`ABCD#123`): the account with it is looked up, whoever it is. */
const CONNECT_CODE = /^[A-Za-z0-9]{1,8}#\d{1,5}$/;

/**
 * Picking one player (a new member of the staff, a substitute): the launcher's one player search (Match history's,
 * Replays', the leaderboard's look), suggesting the players online, the player's friends and the ones they have
 * played with whose name or code holds what is typed, and the account of a whole connect code typed in. A pick is
 * taken at once; the box is empty again.
 */
export const PlayerPicker = ({
  placeholder,
  onPick,
  disabled = false,
  testId = "player-picker",
  className,
}: {
  placeholder: string;
  onPick: (player: PickedPlayer) => void;
  disabled?: boolean;
  testId?: string;
  className?: string;
}) => {
  const { backendService } = useServices();
  const [text, setText] = useState("");
  const search = useSearchText(text);
  const online = useSocial((s) => s.state.online);
  const friends = useSocial((s) => s.state.friends.friends);
  const opponents = useQuery({
    queryKey: ["matchOpponents", search],
    queryFn: () => backendService.fetchOpponents(search),
    enabled: !disabled && search.trim() !== "",
    staleTime: 30_000,
  });
  const typedCode = CONNECT_CODE.test(search.trim()) ? search.trim().toUpperCase() : null;
  const byCode = useQuery({
    queryKey: ["playerByCode", typedCode],
    queryFn: () => backendService.fetchProfile(typedCode!),
    enabled: !disabled && typedCode != null,
    retry: false,
    staleTime: 30_000,
  });
  const options = useMemo(() => {
    const needle = search.trim().toLowerCase();
    if (needle === "") {
      return [];
    }
    const seen = new Set<string>();
    const out: PickedPlayer[] = [];
    const add = (p: PickedPlayer | undefined | null) => {
      if (p && p.connectCode && !seen.has(p.uid)) {
        seen.add(p.uid);
        out.push(p);
      }
    };
    const matches = (p: { displayName: string; connectCode: string }) =>
      p.displayName.toLowerCase().includes(needle) || p.connectCode.toLowerCase().includes(needle);
    if (byCode.data && typedCode) {
      add({ uid: byCode.data.uid, displayName: byCode.data.displayName, connectCode: byCode.data.connectCode });
    }
    online.filter(matches).forEach(add);
    friends.filter(matches).forEach(add);
    (opponents.data ?? []).forEach((p) => add({ ...p, main: p.main ?? undefined, mainIcon: p.mainIcon ?? undefined }));
    return out.slice(0, 12);
  }, [search, online, friends, opponents.data, byCode.data, typedCode]);

  return (
    <PlayerSearch<PickedPlayer>
      value={[]}
      onChange={(players) => {
        const picked = players[0];
        if (picked && !disabled) {
          onPick(picked);
        }
      }}
      options={options}
      loading={opponents.isFetching || byCode.isFetching}
      text={text}
      onTextChange={setText}
      getKey={(p) => p.uid}
      getCode={(p) => p.connectCode}
      getName={(p) => p.displayName}
      renderPicture={(p) => <Picture main={p.main} mainIcon={p.mainIcon} />}
      placeholder={placeholder}
      max={1}
      testId={testId}
      className={className}
    />
  );
};

const Picture = ({ main, mainIcon }: { main?: string | null; mainIcon?: string | null }) => {
  const url = useMainPictureUrl(main, mainIcon);
  return <MainPicture url={url ?? null} size={22} />;
};
