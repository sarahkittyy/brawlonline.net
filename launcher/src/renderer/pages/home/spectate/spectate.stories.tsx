import type { TwitchStream } from "@accounts/types";
import Button from "@mui/material/Button";
import type { LiveGameEntry } from "@spectate/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import React, { useState } from "react";

import { TwitchGlyph } from "@/components/twitch/twitch";
import { TwitchMessages } from "@/components/twitch/twitch.messages";
import twitchStyles from "@/components/twitch/twitch.module.css";
import { GameArt } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";
import { createServiceProvider } from "@/services";
import type { BackendService, PlayerProfile } from "@/services/backend/types";
import type { Services } from "@/services/types";

import styles from "./spectate.module.css";
import type { SpectateListState, SpectateViewProps } from "./spectate_view";
import { SpectateView } from "./spectate_view";

export default {
  title: "pages/Home/Spectate",
  argTypes: {},
  // The page fills the frame, so the viewport can be set to any window size.
  parameters: { layout: "fullscreen" },
};

const NOW = Date.parse("2026-10-14T02:10:00Z");
const ME = "me";

/** Some players' flags (the others show none). */
const COUNTRIES: Record<string, string> = {
  a1: "us",
  a2: "se",
  b1: "jp",
  b2: "jp",
  c1: "br",
  c3: "de",
  d1: "fi",
  e2: "gb",
};

const player = (uid: string, displayName: string, characterId: number, wins = 0, teamId: number | null = null) => ({
  country: COUNTRIES[uid],
  uid,
  displayName,
  connectCode: `${displayName.slice(0, 4).toUpperCase()}#1`,
  characterId,
  costume: 0,
  teamId,
  wins,
});

/** Every kind of row: Ranked game 1, a Direct set at 1-1, a room between games, a 2v2, the player's own game, a long name. */
const mockGames: LiveGameEntry[] = [
  {
    id: "aaaaaaaaaaaa",
    mode: "ranked",
    room: null,
    isTeams: false,
    startedAt: "2026-10-14T02:08:30Z",
    spectators: 214,
    game: { number: 1, place: 1, startedAt: "2026-10-14T02:08:30Z", stageId: 0x02, state: "playing" },
    players: [player("a1", "Drsmsh", 0x12), player("a2", "Sarah", 0x09)],
  },
  {
    id: "bbbbbbbbbbbb",
    mode: "direct",
    room: null,
    isTeams: false,
    startedAt: "2026-10-14T02:01:00Z",
    spectators: 3,
    game: { number: 3, place: 3, startedAt: "2026-10-14T02:07:15Z", stageId: 0x1f, state: "playing" },
    players: [player("b1", "Toon Link Main", 0x1d, 1), player("b2", "ギガクッパ", 0x0d, 1)],
  },
  {
    id: "cccccccccccc",
    mode: "room",
    room: "KFQB",
    isTeams: false,
    startedAt: "2026-10-14T01:58:00Z",
    spectators: 0,
    game: { number: 2, place: 2, startedAt: "2026-10-14T02:05:00Z", stageId: 0x03, state: "between" },
    players: [player("c1", "Lucas", 0x10, 1), player("c2", "Ness", 0x0f), player("c3", "Wario Fan", 0x15)],
  },
  {
    id: "dddddddddddd",
    mode: "unranked",
    room: null,
    isTeams: true,
    startedAt: "2026-10-14T01:55:00Z",
    spectators: 1,
    game: { number: 1, place: 1, startedAt: "2026-10-14T01:55:00Z", stageId: 0x05, state: "playing" },
    players: [
      player("d1", "ann", 0x02, 0, 0),
      player("d2", "bob", 0x09, 0, 0),
      player("d3", "cy", 0x04, 0, 1),
      player("d4", "dee", 0x06, 0, 1),
    ],
  },
  {
    id: "eeeeeeeeeeee",
    mode: "direct",
    room: null,
    isTeams: false,
    startedAt: "2026-10-14T01:50:00Z",
    spectators: 6,
    game: { number: 2, place: 2, startedAt: "2026-10-14T02:06:40Z", stageId: 0x02, state: "playing" },
    players: [player(ME, "me", 0x01, 1), player("e2", "A Very Long Display Name", 0x0a)],
  },
];

/** Any name's hover card: a placed player who mains Fox. */
const profile = (uid: string): PlayerProfile => ({
  uid,
  displayName: uid,
  connectCode: "PLAY#1",
  link: null,
  ranked: {
    rank: { tier: "gold", division: 2 },
    rating: 1523,
    setsPlayed: 54,
    setsToPlace: 0,
    wins: 34,
    losses: 20,
    position: 12,
    rankedPlayers: 340,
  },
  mains: ["fox"],
  country: "se",
  socials: [],
});
const { ServiceProvider } = createServiceProvider({
  services: {
    backendService: { fetchProfile: async (uid: string) => profile(uid) } as Partial<BackendService> as BackendService,
  } as Services,
});
const queryClient = new QueryClient();

/** The page, with what the players' hover cards read. */
const Frame = ({ children }: { children: React.ReactNode }) => (
  <QueryClientProvider client={queryClient}>
    <ServiceProvider>
      <div className={styles.page} style={{ height: "100vh", width: "100vw", background: "var(--page)" }}>
        {children}
      </div>
    </ServiceProvider>
  </QueryClientProvider>
);

/** One function, as the page's: a new one each render would redraw every row (LiveGameRow is memo). */
const noWatch = () => undefined;

const props = (state: SpectateListState, extra: Partial<SpectateViewProps> = {}): SpectateViewProps => ({
  state,
  uid: ME,
  autoPlay: false,
  onAutoPlayChange: () => undefined,
  onWatch: noWatch,
  onRetry: () => undefined,
  onLogIn: () => undefined,
  now: NOW,
  ...extra,
});

export const Ready = () => (
  <Frame>
    <SpectateView {...props({ kind: "ready", games: mockGames })} />
  </Frame>
);

export const Watching = () => (
  <Frame>
    <SpectateView
      {...props(
        { kind: "ready", games: mockGames },
        { autoPlay: true, watching: { status: "watching", stream: "bbbbbbbbbbbb", waitingForGame: false } },
      )}
    />
  </Frame>
);

export const Starting = () => (
  <Frame>
    <SpectateView
      {...props(
        { kind: "ready", games: mockGames },
        {
          startingId: "aaaaaaaaaaaa",
          watching: { status: "connecting", stream: "aaaaaaaaaaaa", waitingForGame: false },
        },
      )}
    />
  </Frame>
);

export const NewGame = () => (
  <Frame>
    <SpectateView {...props({ kind: "ready", games: mockGames }, { freshIds: new Set(["aaaaaaaaaaaa"]) })} />
  </Frame>
);

export const Empty = () => (
  <Frame>
    <SpectateView {...props({ kind: "ready", games: [] })} />
  </Frame>
);

export const Loading = () => (
  <Frame>
    <SpectateView {...props({ kind: "loading" })} />
  </Frame>
);

export const LoggedOut = () => (
  <Frame>
    <SpectateView {...props({ kind: "logged-out" })} />
  </Frame>
);

export const Unreachable = () => (
  <Frame>
    <SpectateView {...props({ kind: "unreachable" })} />
  </Frame>
);

const stream = (
  uid: string,
  displayName: string,
  viewers: number,
  title = `${displayName} ranked grind`,
): TwitchStream => ({
  uid,
  displayName,
  connectCode: null,
  main: null,
  login: displayName.toLowerCase(),
  twitchName: displayName,
  title,
  game: "Super Smash Bros. Brawl",
  viewers,
  thumbnail: "",
  startedAt: "2026-10-14T02:00:00Z",
});

/** The Twitch row with Connect account (a stand-in: the real button asks the server), and its collapse arrow. */
const TwitchRow = ({ collapsed: initial, live = true }: { collapsed: boolean; live?: boolean }) => {
  const [collapsed, setCollapsed] = useState(initial);
  return (
    <Frame>
      <SpectateView
        {...props(
          { kind: "ready", games: mockGames },
          {
            streams: live
              ? [stream("a1", "Drsmsh", 40, "the great ranked climb of 2026 / !projectpool"), stream("b1", "Sarah", 3)]
              : [],
            twitchAction: (
              <Button
                size="small"
                variant="text"
                color="secondary"
                className={`${twitchStyles.connect} ${twitchStyles.rowConnect}`}
                startIcon={<TwitchGlyph size={14} />}
              >
                {TwitchMessages.connectAccount()}
              </Button>
            ),
            twitchCollapsed: collapsed,
            onTwitchCollapsedChange: setCollapsed,
            gameArt: storyGameArt,
          },
        )}
      />
    </Frame>
  );
};

export const Twitch = () => <TwitchRow collapsed={false} />;

export const TwitchCollapsed = () => <TwitchRow collapsed={true} />;

/** Nobody live: the heading and Connect account only. */
export const TwitchNoStreams = () => <TwitchRow collapsed={false} live={false} />;

const NAMES = ["Drsmsh", "Sarah", "Toon Link Main", "ギガクッパ", "Lucas", "Ness", "Wario Fan", "ann", "bob", "Kirbo"];
/** A busy evening: 100 live games and two streams, the clocks ticking (for scrolling the whole list). */
const manyGames: LiveGameEntry[] = Array.from({ length: 100 }, (_, i) => {
  const teams = i % 9 === 4;
  const started = new Date(Date.now() - (i * 37 + 20) * 1000).toISOString();
  return {
    id: `many${String(i).padStart(8, "0")}`,
    mode: (["ranked", "unranked", "direct", "room", "twos"] as const)[i % 5],
    room: null,
    isTeams: teams,
    startedAt: started,
    spectators: (i * 7) % 13,
    game: {
      number: 1 + (i % 3),
      place: 1,
      startedAt: started,
      stageId: [0x02, 0x1f, 0x03, 0x05][i % 4],
      state: "playing",
    },
    players: (teams ? [0, 1, 2, 3] : [0, 1]).map((k) =>
      player(
        `m${i}-${k}`,
        `${NAMES[(i + k * 3) % NAMES.length]} ${i}`,
        (i * 5 + k * 11) % 0x20,
        k % 2,
        teams ? k % 2 : null,
      ),
    ),
  };
});

/** One list, as the page's (a new one each render would redraw every name). */
const manyStreams = [stream("m0-0", "Drsmsh", 40), stream("m1-0", "Sarah", 3)];

const ManyGamesPage = () => {
  const [now, setNow] = useState(() => Date.now());
  React.useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);
  return (
    <Frame>
      <SpectateView
        {...props(
          { kind: "ready", games: manyGames },
          {
            now,
            showFeatured: true,
            streams: manyStreams,
          },
        )}
      />
    </Frame>
  );
};

export const ManyGames = () => <ManyGamesPage />;

/** The catalog's pictures of the games (brawlonline.net's store), Project+'s logo for P+. */
const STORE_ART: Record<string, string> = {
  "rex-0.5": "art/rex-28cee4fb.png",
  "vbrawl-v4": "art/vbrawl-8911ff98.png",
  "cobalt-1.35": "art/cobalt-x-b486e8ac.png",
};
const storyGameArt = (game: string, size: number, round?: boolean) => {
  const file = STORE_ART[game];
  const item = {
    key: game,
    pplus: game === "pplus",
    ...(file ? { art: { url: `https://brawlonline.net/downloads/games/${file}`, cover: game === "vbrawl-v4" } } : {}),
  } as unknown as GameItem;
  return <GameArt item={item} coversUrl={null} size={size} round={round} />;
};

/** Games of four games: the filter's icons right of Live games, and REX's own fighters (Cloud, Sephiroth) as its
 * picture beside a REX Roy with P+'s icon. */
const severalGames: LiveGameEntry[] = [
  ...mockGames,
  {
    id: "rrrrrrrrrrrr",
    mode: "unranked",
    room: null,
    isTeams: false,
    startedAt: "2026-10-14T02:07:00Z",
    spectators: 3,
    build: "rex-0.5",
    game: { number: 6, place: 1, startedAt: "2026-10-14T02:08:33Z", stageId: 0x07, state: "playing" },
    players: [player("r1", "zenkraken", 0x4f, 2), player("r2", "probirrational", 0x95, 1)],
  },
  {
    id: "ssssssssssss",
    mode: "ranked",
    room: null,
    isTeams: false,
    startedAt: "2026-10-14T02:05:00Z",
    spectators: 1,
    build: "rex-0.5",
    game: { number: 2, place: 1, startedAt: "2026-10-14T02:07:10Z", stageId: 0x07, state: "playing" },
    players: [player("s1", "Sephiroth Main", 0x8b, 1), player("s2", "Marth Main", 0x13, 0)],
  },
  {
    id: "vvvvvvvvvvvv",
    mode: "direct",
    room: null,
    isTeams: false,
    startedAt: "2026-10-14T02:06:00Z",
    spectators: 0,
    build: "vbrawl-v4",
    game: { number: 1, place: 1, startedAt: "2026-10-14T02:06:00Z", stageId: 0x09, state: "playing" },
    players: [player("v1", "vanilla", 0x18), player("v2", "brawler", 0x15)],
  },
  {
    id: "cccccccccccx",
    mode: "unranked",
    room: null,
    isTeams: false,
    startedAt: "2026-10-14T02:09:00Z",
    spectators: 0,
    build: "cobalt-1.35",
    game: { number: 1, place: 1, startedAt: "2026-10-14T02:09:00Z", stageId: 0x07, state: "playing" },
    players: [player("k1", "cobalt fan", 0x4f), player("k2", "ike", 0x49)],
  },
];

export const SeveralGames = () => (
  <Frame>
    <SpectateView {...props({ kind: "ready", games: severalGames }, { showFeatured: true, gameArt: storyGameArt })} />
  </Frame>
);
