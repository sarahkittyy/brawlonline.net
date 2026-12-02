import type { BrawlbackJoinedRoom, BrawlbackRoom, BrawlbackState } from "@dolphin/brawlback/types";
import { useState } from "react";

import { states } from "@/pages/settings/addons_settings/brawlback_setting.stories";

import type { BrawlbackRoomsViewProps } from "./brawlback_rooms_view";
import { BrawlbackPasswordDialog, BrawlbackRoomsView } from "./brawlback_rooms_view";

export default {
  title: "pages/Home/BrawlbackRooms",
  // The fixtures (other mockups read them) are no stories.
  excludeStories: ["roomStates", "brawlbackRooms"],
};

const noop = () => undefined;
const MB = 1_000_000;

const room = (id: string, over: Partial<BrawlbackRoom> = {}): BrawlbackRoom => ({
  id,
  name: "friday friendlies",
  game: "project-plus",
  gameName: "Project+",
  players: 2,
  maxPlayers: 4,
  locked: false,
  playable: "yes",
  ...over,
});

/** One room of each kind: joinable, locked, a game to download first, full, a game this launcher can't start. */
export const brawlbackRooms: BrawlbackRoom[] = [
  room("r1"),
  room("r2", { name: "Zigs' lab", players: 1, maxPlayers: 2, locked: true }),
  room("r3", { name: "vanilla ditto night", game: "brawl", gameName: "Brawl", players: 3, playable: "download" }),
  room("r4", { name: "doubles, full house", players: 4 }),
  room("r5", {
    name: "kart cup",
    game: "dolphin:RMCE01",
    gameName: "Mario Kart Wii",
    players: 2,
    playable: "no",
  }),
];

const joined = (members: BrawlbackJoinedRoom["members"], over: Partial<BrawlbackRoom> = {}): BrawlbackJoinedRoom => ({
  ...brawlbackRooms[0],
  players: members.length,
  ...over,
  members,
});

const ready = states.ready;

export const roomStates: Record<string, BrawlbackState> = {
  signedOut: states.signedOut,
  signingIn: states.signingIn,
  // The set-up runs: the rooms are listed already, and can't be joined yet.
  settingUp: {
    ...states.cardDownloading,
    rooms: brawlbackRooms.slice(0, 3).map((r) => ({ ...r, playable: "setUp" as const })),
  },
  settingUpNoRoomsYet: states.dolphinDownloading,
  setUpNeedsDisc: states.needsDisc,
  setUpError: states.cardError,
  setUpCancelled: states.dolphinCancelled,
  // Brawlback's Dolphin refuses this launcher's tickets: the rooms may still be listed, none of them to join.
  outdated: { ...states.outdated, rooms: brawlbackRooms.map((r) => ({ ...r, playable: "setUp" as const })) },
  outdatedNoRooms: states.outdated,
  loading: ready,
  empty: { ...ready, rooms: [] },
  list: { ...ready, rooms: brawlbackRooms },
  // The switch on the Add-ons card is about Unranked's search: the rooms are listed all the same.
  listCrossplayOff: { ...states.off, rooms: brawlbackRooms },
  inRoom: {
    ...ready,
    rooms: brawlbackRooms,
    room: joined([
      { id: "a", name: "Zigs", host: true, me: false },
      { id: "b", name: "Sarah", host: false, me: true },
    ]),
  },
  inRoomFour: {
    ...ready,
    rooms: brawlbackRooms,
    room: joined(
      [
        { id: "a", name: "Zigs", host: true, me: false },
        { id: "b", name: "Sarah", host: false, me: true },
        { id: "c", name: "TheLongestBrawlbackNameThereIs", host: false, me: false },
        { id: "d", name: "Kim", host: false, me: false },
      ],
      { name: "a room with a name long enough to need a second line here", locked: true },
    ),
  },
  inRoomAlone: {
    ...ready,
    rooms: [],
    room: joined([{ id: "b", name: "Sarah", host: true, me: true }]),
  },
  // Join was clicked on a room whose game is a download away: its files first.
  downloading: {
    ...ready,
    rooms: brawlbackRooms,
    job: { kind: "game", phase: "download", current: 148 * MB, total: 412 * MB },
  },
  // The Dolphin's own match after the host started: nothing can be joined.
  inMatch: {
    ...ready,
    rooms: brawlbackRooms,
    match: { id: "m", opponents: ["Zigs"], phase: "playing" },
  },
};

const section =
  (state: BrawlbackState | null, over: Partial<BrawlbackRoomsViewProps> = {}) =>
  () =>
    (
      // The left column of Other Games at the launcher's smallest window.
      <div style={{ width: 352, padding: 16, display: "flex", flexDirection: "column" }}>
        <BrawlbackRoomsView
          state={state}
          onConnect={noop}
          onCancelConnect={noop}
          onSetUp={noop}
          onJoin={noop}
          onLeave={noop}
          onCancelJob={noop}
          {...over}
        />
      </div>
    );

/** No account connected: the mark, the name and Connect account, nothing else. */
export const SignedOut = section(roomStates.signedOut);
export const SigningIn = section(roomStates.signingIn);
/** The set-up runs by itself: what it does, on one line; rooms listed, Join off. */
export const SettingUp = section(roomStates.settingUp);
export const SettingUpNoRoomsYet = section(roomStates.settingUpNoRoomsYet);
/** The set-up waits for the player: why, and Set up (to Settings > Add-ons). */
export const SetUpNeedsDisc = section(roomStates.setUpNeedsDisc);
export const SetUpError = section(roomStates.setUpError);
/** Cancel was clicked on the card: Set up beside the title, nothing under them. */
export const SetUpCancelled = section(roomStates.setUpCancelled);
/** Brawlback's Dolphin refuses this launcher's tickets: its own words where the set-up would be. */
export const Outdated = section(roomStates.outdated);
export const OutdatedNoRooms = section(roomStates.outdatedNoRooms);
/** Brawlback's server has not answered yet. */
export const Loading = section(roomStates.loading);
export const Empty = section(roomStates.empty);
/** Joinable, locked, a game to download first (the arrow by Join), full, and a game this launcher can't start. */
export const List = section(roomStates.list);
export const ListCrossplayOff = section(roomStates.listCrossplayOff);
/** In a room: it is on top with its members, Waiting and Leave; the others can't be joined. */
export const InRoom = section(roomStates.inRoom);
export const InRoomFourMembers = section(roomStates.inRoomFour);
export const InRoomAlone = section(roomStates.inRoomAlone);
/** Join was clicked: the server has not answered yet. */
export const Joining = section(roomStates.list, { joiningId: "r1" });
/** Join was clicked on Brawl's room: its files download first, with Cancel. */
export const DownloadingForRoom = section(roomStates.downloading, { joiningId: "r3" });
/** The page was opened during the download: the room it is for is not known here. */
export const DownloadingRoomUnknown = section(roomStates.downloading);
export const InMatch = section(roomStates.inMatch);
/** This platform has no Brawlback release, or main has not answered: no section. */
export const Hidden = section(null);

/** A locked room's Join asks for its password first. */
export const PasswordPrompt = section(roomStates.list, { initialPasswordFor: brawlbackRooms[1] });

/** The dialog alone, opened and closed by its buttons. */
export const PasswordDialog = () => {
  const [open, setOpen] = useState(true);
  return (
    <BrawlbackPasswordDialog
      room={open ? brawlbackRooms[1] : null}
      onClose={() => setOpen(false)}
      onJoin={() => setOpen(false)}
    />
  );
};
