import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import React from "react";

import { DEV_BADGE, STAR_BADGE, STORY_ICONS, TROPHY_BADGE } from "@/components/name_badges/story_badges";
import { RANK_FLOORS } from "@/lib/ranked_format";
import { createServiceProvider } from "@/services";
import type { BackendService, LeaderboardEntry, RankTier } from "@/services/backend/types";
import type { Services } from "@/services/types";

import { LeaderboardPage } from "./leaderboard_page";

const tiers: RankTier[] = ["legendary", "master", "diamond", "emerald", "gold", "silver", "bronze"];
const players: LeaderboardEntry[] = Array.from({ length: 6163 }, (_, i) => {
  const setsPlayed = 5 + ((i * 37) % 120);
  const wins = Math.round(setsPlayed * (0.75 - i / 20_000));
  return {
    position: i + 1,
    uid: `p${i + 1}`,
    displayName: `Player ${i + 1}`,
    connectCode: `PLYR#${100 + i}`,
    rating: 2300 - i * 0.25,
    setsPlayed,
    wins,
    losses: setsPlayed - wins,
    rank: {
      tier: tiers[Math.min(tiers.length - 1, Math.floor(i / 900))],
      division: i < 20 ? null : ((1 + (i % 3)) as 1 | 2 | 3),
    },
    setsToPlace: 0,
    positionChange: [0, 2, -1, 0, 5, -3, 1, 0, -1, 11, 1][i % 11],
    // Badges and a custom main icon an admin gave (docs/design/profiles.md §10).
    ...(i === 0 && { badges: [DEV_BADGE, TROPHY_BADGE], mainIcon: STORY_ICONS.heart }),
    ...(i === 2 && { badges: [STAR_BADGE] }),
    // Long names with flags: in a narrow window their codes give way before the names are cut.
    ...(i === 0 && { displayName: "Player 1 with a long name", country: "us" }),
    ...(i === 1 && { displayName: "Player 2 longer still", country: "cn" }),
  };
});

/** The server's search: name or code contains it, positions on the whole board, pages of 50. */
const backendService = {
  async fetchLeaderboard(after?: string, search?: string) {
    await new Promise((resolve) => setTimeout(resolve, 300));
    const q = search?.toLowerCase() ?? "";
    const rows = players.filter(
      (e) => e.displayName.toLowerCase().includes(q) || e.connectCode.toLowerCase().includes(q),
    );
    const start = after ? Number(after) : 0;
    return {
      entries: rows.slice(start, start + 50),
      next: start + 50 < rows.length ? String(start + 50) : null,
      total: players.length,
    };
  },
  async fetchLeaderboardFrom(from: number, limit: number) {
    await new Promise((resolve) => setTimeout(resolve, 300));
    return { entries: players.slice(from - 1, from - 1 + limit), next: null, total: players.length };
  },
  async fetchRankCounts() {
    const ranks = RANK_FLOORS.map((floor, i) => ({
      rank: { tier: tiers[6 - Math.floor(i / 3)], division: i === 18 ? null : ((3 - (i % 3)) as 1 | 2 | 3) },
      floor: Number.isFinite(floor) ? floor : null,
      players: i < 18 ? 7 : 2,
    }));
    return { ranks, total: ranks.reduce((sum, r) => sum + r.players, 0) };
  },
} as Partial<BackendService> as BackendService;
const services = { backendService } as Services;
const { ServiceProvider } = createServiceProvider({ services });

export default {
  title: "pages/Leaderboard",
  decorators: [
    (Story: React.FC) => (
      <QueryClientProvider client={new QueryClient()}>
        <ServiceProvider>
          <div style={{ display: "flex", height: 640, background: "var(--surface-0, #161616)" }}>
            <Story />
          </div>
        </ServiceProvider>
      </QueryClientProvider>
    ),
  ],
};

export const WholeBoard = () => <LeaderboardPage />;

/** Types `text` into the search box once the page is up, as a player would. */
const Searching = ({ text }: { text: string }) => {
  const ref = React.useRef<HTMLDivElement>(null);
  React.useEffect(() => {
    const input = ref.current?.querySelector<HTMLInputElement>("[data-testid=leaderboard-search]");
    if (input) {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, text);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    }
  }, [text]);
  return (
    <div ref={ref} style={{ display: "flex", flex: 1, minWidth: 0 }}>
      <LeaderboardPage />
    </div>
  );
};

export const SearchByName = () => <Searching text="player 1" />;
export const SearchByCode = () => <Searching text="plyr#12" />;
export const NoMatch = () => <Searching text="zzz" />;
