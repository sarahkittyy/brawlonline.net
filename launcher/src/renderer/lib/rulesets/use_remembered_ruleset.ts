import type { RulesetView } from "@accounts/types";
import { PPLUS_ONLINE_GAME } from "@common/online_games";
import type { QueryClient } from "@tanstack/react-query";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { useAccount } from "@/lib/hooks/use_account";
import { useServices } from "@/services";

export const rememberedRulesetKey = (uid: string | undefined) => ["rememberedRuleset", uid] as const;
/** The account's latest remembered rulesets, the newest first. */
export const recentRulesetsKey = (uid: string | undefined) => ["recentRulesets", uid] as const;

/** Shows the account's new remembered ruleset (null: the default) everywhere. */
export function rememberedRulesetChanged(queryClient: QueryClient, uid: string | undefined, view: RulesetView | null) {
  queryClient.setQueryData(rememberedRulesetKey(uid), view);
  void queryClient.invalidateQueries({ queryKey: recentRulesetsKey(uid) });
  void queryClient.invalidateQueries({ queryKey: ["myRulesets", uid] });
}

/**
 * The account's remembered ruleset (docs/rulesets-protocol.md): Home's ruleset box shows it,
 * Create room and `brawlonline://room/create` links start rooms with it, and in-game Create Room
 * reads the same value from the server. `null` is P+ default.
 */
export const useRememberedRuleset = () => {
  const { backendService } = useServices();
  const uid = useAccount((s) => s.user?.uid);
  const queryClient = useQueryClient();

  const query = useQuery({
    queryKey: rememberedRulesetKey(uid),
    queryFn: () => backendService.fetchRememberedRuleset(),
    enabled: uid != null,
    retry: false,
  });

  const mutation = useMutation({
    mutationFn: (code: string | null) => backendService.setRememberedRuleset(code),
    onSuccess: (view: RulesetView | null) => rememberedRulesetChanged(queryClient, uid, view),
  });

  return {
    ruleset: query.data ?? null,
    isLoading: query.isLoading && uid != null,
    error: query.error,
    /** Sets it (null: P+ default); resolves to the new value, throws the server's error. */
    setRemembered: mutation.mutateAsync,
    saving: mutation.isPending,
  };
};

/** "NorCal Weekly v3 by sarah". */
export function rulesetTitle(view: RulesetView): string {
  const r = view.ruleset;
  return `${r.name} v${r.version}${r.by ? ` by ${r.by}` : ""}`;
}

/**
 * The remembered ruleset when it is one of `game`'s (mm's id; a ruleset's stage ids are of one build), else null: a
 * room of that game starts with its own default (mm takes no other game's ruleset, rooms.rs `apply_ruleset`).
 */
export function rulesetForGame(view: RulesetView | null, game: string): RulesetView | null {
  return view && (view.ruleset.game || PPLUS_ONLINE_GAME) === game ? view : null;
}
