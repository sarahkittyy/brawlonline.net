import { RANK_FLOORS } from "@/lib/ranked_format";
import type { RankCounts, RankTier } from "@/services/backend/types";

import { RankChartDialog } from "./rank_chart";

export default {
  title: "pages/Leaderboard/RankChart",
};

const TIERS: RankTier[] = ["bronze", "silver", "gold", "emerald", "diamond", "master", "legendary"];
// A ladder of about 2,000 placed players, most in the middle tiers and a handful at the top.
const PLAYERS = [143, 109, 140, 151, 163, 164, 164, 140, 150, 151, 133, 100, 167, 73, 43, 16, 6, 4, 2];
const COUNTS: RankCounts = {
  ranks: RANK_FLOORS.map((floor, i) => {
    const tier = TIERS[Math.floor(i / 3)];
    return {
      rank: { tier, division: tier === "legendary" ? null : ((3 - (i % 3)) as 1 | 2 | 3) },
      floor: Number.isFinite(floor) ? floor : null,
      players: PLAYERS[i],
    };
  }),
  total: PLAYERS.reduce((a, b) => a + b, 0),
};

export const WithShares = () => <RankChartDialog open={true} counts={COUNTS} onClose={() => undefined} />;

/** Before the counts arrive, or from a server without them: the cutoffs alone. */
export const CutoffsOnly = () => <RankChartDialog open={true} onClose={() => undefined} />;
