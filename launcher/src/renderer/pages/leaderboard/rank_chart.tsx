import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import Dialog from "@mui/material/Dialog";
import IconButton from "@mui/material/IconButton";
import { useQuery } from "@tanstack/react-query";
import React, { useState } from "react";

import { RankBadge } from "@/components/rank_badge/rank_badge";
import { RANK_FLOORS } from "@/lib/ranked_format";
import { useServices } from "@/services";
import type { Rank, RankCounts, RankTier } from "@/services/backend/types";

import { LeaderboardPageMessages as Messages } from "./leaderboard_page.messages";
import styles from "./rank_chart.module.css";

/** The tiers left to right, each with the colour sampled from its badge (Legendary's frame gold). */
const TIERS: { tier: RankTier; color: string }[] = [
  { tier: "bronze", color: "#c08d4f" },
  { tier: "silver", color: "#94a3a9" },
  { tier: "gold", color: "#dfb73a" },
  { tier: "emerald", color: "#3bb08f" },
  { tier: "diamond", color: "#48caf6" },
  { tier: "master", color: "#ef5b4d" },
  { tier: "legendary", color: "#f6c448" },
];

/** The first tier whose column shows its "Top %" (Emerald): the ones below it show none (Sarah's board). */
const SHARE_FROM_TIER = 3;

/** How long the counts are shown again without asking (they change a set at a time). */
const COUNTS_STALE_MS = 5 * 60_000;

/**
 * The leaderboard's Rank head: the word (`label`) with a small grey "?" just after it that opens the rank chart for the
 * leaderboard's game (`game`, mm's ladder id; Project+'s without it).
 */
export const RankChartHead = React.memo(function RankChartHead({ label, game }: { label: string; game?: string }) {
  const [open, setOpen] = useState(false);
  const { backendService } = useServices();
  const counts = useQuery({
    queryKey: ["rankCounts", game ?? ""],
    queryFn: () => backendService.fetchRankCounts(game),
    enabled: open,
    staleTime: COUNTS_STALE_MS,
    retry: false,
  });
  return (
    <span className={styles.head}>
      {label}
      <button
        type="button"
        className={styles.help}
        aria-label={Messages.rankChart()}
        onClick={() => setOpen(true)}
        data-testid="rank-chart-open"
      >
        <svg viewBox="0 0 14 14" fill="none" aria-hidden="true">
          <circle cx="7" cy="7" r="6.5" stroke="currentColor" strokeWidth="1" />
          <g className={styles.helpMark}>
            <path
              d="M5.15 5.5a1.85 1.85 0 1 1 2.6 1.7c-.5.22-.75.6-.75 1.1v.35"
              stroke="currentColor"
              strokeWidth="1.3"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
            <circle cx="7" cy="10.15" r=".78" fill="currentColor" />
          </g>
        </svg>
      </button>
      <RankChartDialog open={open} counts={counts.data} onClose={() => setOpen(false)} />
    </span>
  );
});

/** Each rank's lowest rating, Bronze 3 first (null for Bronze 3): the server's, else the launcher's copy. */
function floorsOf(counts: RankCounts | undefined): (number | null)[] {
  if (counts && counts.ranks.length === RANK_FLOORS.length) {
    return counts.ranks.map((r) => r.floor);
  }
  return RANK_FLOORS.map((f) => (Number.isFinite(f) ? f : null));
}

/** The share of placed players holding rank `index` or higher, as "4.12%" (`<0.01%`, `100%`); null without counts. */
export function topShare(counts: RankCounts | undefined, index: number): string | null {
  if (!counts || counts.total <= 0 || counts.ranks.length !== RANK_FLOORS.length) {
    return null;
  }
  const atOrAbove = counts.ranks.slice(index).reduce((sum, r) => sum + r.players, 0);
  const pct = (atOrAbove / counts.total) * 100;
  if (pct >= 99.995) {
    return "100%";
  }
  if (pct > 0 && pct < 0.005) {
    return "<0.01%";
  }
  return `${pct.toFixed(2)}%`;
}

/** The rating that reaches a rank (`1625`); empty for Bronze 3, where every placed player starts. */
function thresholdOf(floors: (number | null)[], index: number): string {
  const floor = floors[index];
  return floor != null ? String(floor) : "";
}

/**
 * The rank chart: one column per tier, rising left to right like steps, each with its divisions' badges (1 at the top)
 * and the rating that reaches each (no ranges, Sarah's board), and, from Emerald up, at its foot the share of placed
 * players at that tier or higher ("Top 4.12%", once the counts are in; an older server has none). No words but the
 * title (Sarah's board).
 */
export const RankChartDialog = ({
  open,
  counts,
  onClose,
}: {
  open: boolean;
  counts?: RankCounts;
  onClose: () => void;
}) => {
  const floors = floorsOf(counts);
  return (
    <Dialog open={open} onClose={onClose} maxWidth={false} data-testid="rank-chart">
      <div className={styles.box}>
        <IconButton
          aria-label={Messages.close()}
          onClick={onClose}
          size="small"
          className={styles.close}
          data-testid="rank-chart-close"
        >
          <CloseRoundedIcon fontSize="small" />
        </IconButton>
        <h2 className={styles.title}>{Messages.rankChart()}</h2>
        <div className={styles.chart}>
          {TIERS.map(({ tier, color }, t) => {
            const lowest = t * 3;
            const ranks: { rank: Rank; index: number }[] =
              tier === "legendary"
                ? [{ rank: { tier, division: null }, index: lowest }]
                : ([1, 2, 3] as const).map((division) => ({ rank: { tier, division }, index: lowest + 3 - division }));
            const top = t >= SHARE_FROM_TIER ? topShare(counts, lowest) : null;
            return (
              <div
                key={tier}
                className={styles.column}
                style={{ "--tier": color, "--step": t } as React.CSSProperties}
                data-testid={`rank-chart-${tier}`}
              >
                <div className={styles.pillar}>
                  {ranks.map(({ rank, index }) => (
                    <div
                      key={index}
                      className={tier === "legendary" ? `${styles.division} ${styles.legendary}` : styles.division}
                    >
                      <RankBadge rank={rank} size={tier === "legendary" ? "large" : "small"} />
                      <span className={styles.range}>{thresholdOf(floors, index) || "\u00a0"}</span>
                    </div>
                  ))}
                  <div className={styles.riser} />
                  <div className={styles.top} data-shown={top != null || undefined}>
                    {top != null ? Messages.top(top) : " "}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      </div>
    </Dialog>
  );
};
