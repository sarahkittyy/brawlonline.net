import { useQuery } from "@tanstack/react-query";

import { useAccount } from "@/lib/hooks/use_account";
import { useServices } from "@/services";
import type { PlayerProfile } from "@/services/backend/types";

type OwnRank = Partial<Pick<PlayerProfile["ranked"], "rank" | "setsToPlace">>;

/**
 * The rank the sidebar's account card shows: the one of the game the player picked on their profile
 * (docs/design/profiles.md §11; bug report #1070), from the profile the card's picture is from too
 * (use_main_pictures.ts), so a new pick shows at once. Project+'s is the account's, which Home's refresh button updates. Undefined while the pick isn't known yet
 * (never another game's rank meanwhile); Project+'s when the profile can't be read or an older server has no pick.
 */
export function useOwnRank(uid: string, enabled: boolean): OwnRank | undefined {
  const { backendService } = useServices();
  const pplus = useAccount((s) => s.userData?.rankedNetplayProfile);
  const { data, isError } = useQuery({
    queryKey: ["profile", uid],
    queryFn: () => backendService.fetchProfile(uid),
    staleTime: 5 * 60_000,
    enabled,
  });
  if (!data && !isError) {
    return undefined;
  }
  return data?.primaryGame ? data.primaryRanked : pplus;
}
