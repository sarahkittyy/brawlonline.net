import type { BrawlbackJoinedRoom, BrawlbackMatch } from "@dolphin/brawlback/types";
import type { QueueState, SocialPlayer } from "@social/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";

import type { HomeGame } from "@/lib/home_games/use_home_games";
import type { GameItem } from "@/pages/home/mods/game_items";
import { createServiceProvider } from "@/services";
import type { Services } from "@/services/types";

import { BrawlbackMatchBox, BrawlbackRoomBox, LauncherSearchBoxView, QueueBoxView } from "./queue_box";

const queryClient = new QueryClient();
// The searching box reads the hour's ETA from the room list; the stories give it one, so nothing is fetched.
const { ServiceProvider } = createServiceProvider({ services: {} as unknown as Services });

export default {
  title: "app/Shell/QueueBox",
  decorators: [
    (Story: React.ComponentType) => (
      <QueryClientProvider client={queryClient}>
        <ServiceProvider>
          <Story />
        </ServiceProvider>
      </QueryClientProvider>
    ),
  ],
};

const player = (displayName: string, connectCode: string): SocialPlayer => ({
  uid: connectCode,
  displayName,
  connectCode,
});

const searching = (seconds: number): QueueState => ({
  state: "searching",
  mode: "unranked",
  since: new Date(Date.now() - seconds * 1000).toISOString(),
});
const playing: QueueState = {
  state: "playing",
  mode: "unranked",
  opponents: [player("Zigs", "ZIGS#12")],
  game: 2,
  wins: [1, 0],
};
const onWii: QueueState = { ...playing, opponents: [{ ...player("Zigs", "ZIGS#12"), wii: true }] };
const match = (phase: BrawlbackMatch["phase"], opponents = ["Zigs"]): BrawlbackMatch => ({
  id: "m1",
  opponents,
  phase,
});

const joinedRoom = (name = "friday friendlies"): BrawlbackJoinedRoom => ({
  id: "r1",
  name,
  game: "project-plus",
  gameName: "Project+",
  players: 2,
  maxPlayers: 4,
  locked: false,
  playable: "yes",
  members: [
    { id: "a", name: "Zigs", host: true, me: false },
    { id: "b", name: "Sarah", host: false, me: true },
  ],
});

/** The sidebar's width inside its padding (sidebar.module.css), open and folded, side by side. */
const Pair = ({ children }: { children: (folded: boolean) => React.ReactNode }) => (
  <div style={{ display: "flex", alignItems: "flex-start", gap: 24, padding: 16 }}>
    <div style={{ width: 192 }}>{children(false)}</div>
    <div style={{ width: 48 }}>{children(true)}</div>
  </div>
);

/** A search of our own only, as before. */
export const Searching = () => (
  <Pair>{(folded) => <QueueBoxView queue={searching(42)} eta={28} folded={folded} />}</Pair>
);

/** The search also runs on Brawlback's matchmaking: Brawlback's mark after the search's line. */
export const SearchingAlsoOnBrawlback = () => (
  <Pair>{(folded) => <QueueBoxView queue={searching(42)} eta={28} folded={folded} brawlback={true} />}</Pair>
);

/** A match from our own matchmaking, as before. */
const game = (key: string, name: string): HomeGame => ({
  item: { key, name, pplus: key === "game:pplus", inQueue: 0, inGame: 0, starred: true, lastPlayed: 0 } as GameItem,
  label: name,
  caps: { online: null, unranked: true, ranked: true, twos: false, rooms: "pplus" },
});
/** A search of several games from the launcher (docs/design/every-game.md §6). */
export const SearchingSeveralGames = () => (
  <Pair>
    {(folded) => (
      <LauncherSearchBoxView
        search={{
          mode: "ranked",
          games: [game("game:pplus", "Project+"), game("catalog:rex", "REX"), game("catalog:cobalt-x", "Cobalt X")],
          since: Date.now() - 47_000,
          coversUrl: null,
        }}
        folded={folded}
        onCancel={() => undefined}
      />
    )}
  </Pair>
);
export const Playing = () => <Pair>{(folded) => <QueueBoxView queue={playing} folded={folded} />}</Pair>;

/** The opponent plays on a real Wii (docs/wii.md). */
export const PlayingAgainstAWii = () => <Pair>{(folded) => <QueueBoxView queue={onWii} folded={folded} />}</Pair>;

/** A match Brawlback made: our game is closing, then Brawlback's Dolphin starts. */
export const BrawlbackMatchClosing = () => (
  <Pair>{(folded) => <BrawlbackMatchBox match={match("closing")} folded={folded} />}</Pair>
);
export const BrawlbackMatchStarting = () => (
  <Pair>{(folded) => <BrawlbackMatchBox match={match("starting")} folded={folded} />}</Pair>
);
export const BrawlbackMatchConnecting = () => (
  <Pair>{(folded) => <BrawlbackMatchBox match={match("connecting")} folded={folded} />}</Pair>
);
export const BrawlbackMatchSynchronizing = () => (
  <Pair>{(folded) => <BrawlbackMatchBox match={match("synchronizing")} folded={folded} />}</Pair>
);

/** The game runs in Brawlback's Dolphin: the playing frame, as a match of our own. */
export const BrawlbackMatchPlaying = () => (
  <Pair>{(folded) => <BrawlbackMatchBox match={match("playing")} folded={folded} />}</Pair>
);

/** A long name is cut short, as a match of our own. */
export const BrawlbackMatchLongName = () => (
  <Pair>
    {(folded) => <BrawlbackMatchBox match={match("playing", ["TheLongestBrawlbackNameThereIs"])} folded={folded} />}
  </Pair>
);

/** In a Brawlback room (Other Games), waiting for its host to start the game: its name and players. */
export const BrawlbackRoom = () => <Pair>{(folded) => <BrawlbackRoomBox room={joinedRoom()} folded={folded} />}</Pair>;
export const BrawlbackRoomLongName = () => (
  <Pair>
    {(folded) => (
      <BrawlbackRoomBox room={joinedRoom("the longest room name Brawlback's server lets through")} folded={folded} />
    )}
  </Pair>
);

/** Every state in one column, for comparing them. */
export const AllStates = () => (
  <div style={{ display: "flex", gap: 24, padding: 16 }}>
    {[false, true].map((folded) => (
      <div key={String(folded)} style={{ width: folded ? 48 : 192 }}>
        <QueueBoxView queue={searching(42)} eta={28} folded={folded} />
        <QueueBoxView queue={searching(42)} eta={28} folded={folded} brawlback={true} />
        <QueueBoxView queue={playing} folded={folded} />
        <BrawlbackRoomBox room={joinedRoom()} folded={folded} />
        <BrawlbackMatchBox match={match("starting")} folded={folded} />
        <BrawlbackMatchBox match={match("connecting")} folded={folded} />
        <BrawlbackMatchBox match={match("playing")} folded={folded} />
      </div>
    ))}
  </div>
);
