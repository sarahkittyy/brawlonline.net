import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { RANK_FLOORS } from "@/lib/ranked_format";
import type { RankCounts, RankTier } from "@/services/backend/types";

import { RankChartDialog, topShare } from "./rank_chart";

const TIERS: RankTier[] = ["bronze", "silver", "gold", "emerald", "diamond", "master", "legendary"];

function counts(players: number[]): RankCounts {
  return {
    ranks: RANK_FLOORS.map((floor, i) => {
      const tier = TIERS[Math.floor(i / 3)];
      return {
        rank: { tier, division: tier === "legendary" ? null : ((3 - (i % 3)) as 1 | 2 | 3) },
        floor: Number.isFinite(floor) ? floor : null,
        players: players[i] ?? 0,
      };
    }),
    total: players.reduce((a, b) => a + b, 0),
  };
}

describe("topShare", () => {
  it("is the share at that rank or higher, to two decimals", () => {
    // 1,000 players: 10 per rank up to Master 1 (index 17), 830 in Bronze 3.
    const c = counts([830, ...Array.from({ length: 17 }, () => 10), 0]);
    expect(topShare(c, 0)).toBe("100%");
    expect(topShare(c, 12)).toBe("6.00%"); // Diamond 3 and up: 6 ranks of 10
    expect(topShare(c, 18)).toBe("0.00%");
  });

  it("says <0.01% for a share that would round to nothing", () => {
    const c = counts([99_999, ...Array.from({ length: 17 }, () => 0), 1]);
    expect(topShare(c, 18)).toBe("<0.01%");
  });

  it("is null without counts or players", () => {
    expect(topShare(undefined, 3)).toBeNull();
    expect(topShare(counts([]), 3)).toBeNull();
  });
});

describe("RankChartDialog", () => {
  it("shows every tier's cutoffs, the shares once the counts are in, and closes on its X", () => {
    const onClose = vi.fn();
    const { rerender } = render(<RankChartDialog open={true} onClose={onClose} />);
    expect(screen.getByText("Rank ELO Chart")).toBeTruthy();
    // Each rank's threshold alone, no ranges; Bronze 3 (where everyone starts) none.
    expect(screen.getByText("1050")).toBeTruthy();
    expect(screen.getByText("1625")).toBeTruthy();
    expect(screen.getByText("2250")).toBeTruthy();
    expect(screen.queryByText(/[–<+]/)).toBeNull();
    expect(screen.queryByText(/^Top /)).toBeNull();

    rerender(
      <RankChartDialog open={true} onClose={onClose} counts={counts([90, ...Array.from({ length: 18 }, () => 5)])} />,
    );
    expect(screen.getByTestId("rank-chart-legendary").textContent).toContain("Top 2.78%");
    expect(screen.getByTestId("rank-chart-emerald").textContent).toContain("Top 27.78%");
    // Below Emerald, no share.
    for (const tier of ["bronze", "silver", "gold"]) {
      expect(screen.getByTestId(`rank-chart-${tier}`).textContent).not.toContain("Top");
    }

    fireEvent.click(screen.getByTestId("rank-chart-close"));
    expect(onClose).toHaveBeenCalled();
  });
});
