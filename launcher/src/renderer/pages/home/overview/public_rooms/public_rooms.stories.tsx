import type { RulesetView } from "@accounts/types";
import { enqueueSnackbar } from "notistack";
import React from "react";

import { DEV_BADGE, STAR_BADGE, TROPHY_BADGE } from "@/components/name_badges/story_badges";
import { SocialMessages } from "@/components/social/social.messages";
import { ToastProvider } from "@/components/toast_provider";
import { GameArt } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";
import playStyles from "@/pages/play/play_page.module.css";
import type { PublicRoom } from "@/services/backend/types";

import type { PublicRoomsState, PublicRoomsViewProps } from "./public_rooms_view";
import { PublicRoomsView } from "./public_rooms_view";
import { RulesetBoxView } from "./ruleset_box";

export default {
  title: "pages/Home/PublicRooms",
  argTypes: {},
};

/** Every kind of row: waiting 1v1, FFA in game with an open slot, full Teams in game, long names. */
const mockRooms: PublicRoom[] = [
  {
    code: "KFQB",
    host: "Sarah",
    players: 1,
    openSlots: 2,
    mode: "1v1",
    status: "waiting",
    names: ["Sarah"],
    uids: ["u-sarah"],
    countries: ["se"],
    // A badge an admin gave (docs/design/profiles.md §10).
    badges: [[DEV_BADGE]],
    joinable: true,
    ruleset: {
      code: "KFQBTR",
      name: "NorCal Weekly",
      version: 3,
      by: "sarah",
      basedOn: null,
      bestOf: 3,
      stageChoice: "loser-picks",
    },
  },
  {
    code: "TRZM",
    host: "Wario Fan",
    players: 2,
    openSlots: 3,
    mode: "ffa",
    status: "waiting",
    names: ["Wario Fan", "Ness"],
    uids: ["u-wario", "u-ness"],
    countries: [null, "us"],
    joinable: true,
    name: "chill ffa, no camping",
  },
  {
    code: "PLNX",
    host: "Lucas",
    players: 3,
    openSlots: 4,
    mode: "ffa",
    status: "in-game",
    names: ["Lucas", "Toon Link Main", "ギガクッパ"],
    uids: ["u-lucas", "u-tl", "u-giga"],
    countries: ["se", "br", "jp"],
    wii: [false, true, false],
    badges: [[TROPHY_BADGE], [], [STAR_BADGE]],
    joinable: true,
  },
  {
    code: "QWRT",
    host: "VeryLongName123",
    players: 2,
    openSlots: 2,
    mode: "1v1",
    status: "waiting",
    names: ["VeryLongName123", "AnotherLongName"],
    joinable: false,
    ruleset: {
      code: "MNPQRS",
      name: "Wednesday Night Fights Championship",
      version: 12,
      by: "VeryLongName123",
      basedOn: null,
      bestOf: 5,
      stageChoice: "loser-picks",
    },
  },
  {
    code: "HBPL",
    host: "Mango",
    players: 4,
    openSlots: 4,
    mode: "teams",
    status: "in-game",
    names: ["Mango", "Zain", "Cody", "Hungrybox"],
    uids: ["u-1", "u-2", "u-3", "u-4"],
    countries: ["us", "us", "gb-eng", null],
    joinable: false,
    name: "Friday doubles (all welcome)",
    ruleset: {
      code: null,
      name: "Custom",
      version: 0,
      by: "",
      basedOn: "NorCal Weekly v3",
      bestOf: 0,
      stageChoice: "loser-picks",
    },
  },
  {
    code: "MXWW",
    host: "WWWWWWWWWWWWWWW",
    players: 3,
    openSlots: 4,
    mode: "teams",
    status: "waiting",
    names: ["WWWWWWWWWWWWWWW", "MMMMMMMMMMMMMMM", "Pikachu Enjoyer"],
    badges: [[TROPHY_BADGE, STAR_BADGE], [DEV_BADGE], []],
    joinable: true,
  },
];

const noop = () => undefined;
const showRuleset = (room: PublicRoom) => console.log("show ruleset", room.ruleset?.code); // eslint-disable-line no-console

/** The view on the Play page (its page padding), the page as wide as `width`. */
const Frame = ({
  width = 1100,
  ...props
}: Partial<PublicRoomsViewProps> & { state: PublicRoomsState; width?: number }) => (
  <div style={{ width, height: 560, display: "flex", background: "var(--theme-page-background)" }}>
    <div className={playStyles.page}>
      <PublicRoomsView
        onJoin={noop}
        onJoinCode={noop}
        onRetry={noop}
        onLogIn={noop}
        onShowRuleset={showRuleset}
        {...props}
      />
    </div>
  </div>
);

export const SeveralRooms = () => <Frame state={{ kind: "ready", online: 128, rooms: mockRooms }} />;

/** The player's room (PLNX, which they host) first, marked, with the pencil. */
export const YourRoom = () => (
  <Frame
    state={{ kind: "ready", online: 128, rooms: mockRooms }}
    yourRoom={{ kind: "pplus", code: "PLNX", host: true, name: null }}
    onRenameRoom={() => Promise.resolve()}
  />
);

/** The host typing its name. */
export const NamingYourRoom = () => (
  <Frame
    state={{ kind: "ready", online: 128, rooms: mockRooms }}
    yourRoom={{ kind: "pplus", code: "PLNX", host: true, name: null }}
    onRenameRoom={() => Promise.resolve()}
    forceEditText="lucas mains only"
  />
);

/** A member's room, named by its host: no pencil. */
export const YourRoomAsMember = () => (
  <Frame
    state={{ kind: "ready", online: 128, rooms: mockRooms }}
    yourRoom={{ kind: "pplus", code: "TRZM", host: false, name: "chill ffa, no camping" }}
    onRenameRoom={() => Promise.resolve()}
  />
);

export const OneRoom = () => <Frame state={{ kind: "ready", online: 1, rooms: mockRooms.slice(0, 1) }} />;

export const Empty = () => <Frame state={{ kind: "ready", online: 12, rooms: [] }} onCreate={noop} />;

/** A player who has never created a room: "Create room" glows. */
export const FirstRoom = () => (
  <Frame state={{ kind: "ready", online: 12, rooms: [] }} onCreate={noop} highlightCreate={true} />
);

/** The ruleset code box beside Create room: empty (its placeholder), and with a ruleset. */
export const RulesetBoxEmpty = () => (
  <Frame
    state={{ kind: "ready", online: 12, rooms: mockRooms }}
    onCreate={noop}
    rulesetBox={<RulesetBoxView ruleset={null} busy={false} onSubmit={noop} onClear={noop} />}
  />
);

export const RulesetBoxSet = () => (
  <Frame
    state={{ kind: "ready", online: 12, rooms: mockRooms }}
    onCreate={noop}
    rulesetBox={
      <RulesetBoxView
        ruleset={{ code: "QBHFSM", ruleset: { name: "NorCal Weekly", version: 1, by: "bob" } } as RulesetView}
        busy={false}
        onSubmit={noop}
        onClear={noop}
      />
    }
  />
);

/** Home's game chips: Create room shows the picture of the game it opens (Project+; a game without art: its disc). */
export const CreateRoomGameArt = () => (
  <>
    {[
      { key: "pplus", name: "Project+", pplus: true },
      { key: "cobalt", name: "Cobalt X", pplus: false },
    ].map((item) => (
      <Frame
        key={item.key}
        state={{ kind: "ready", online: 12, rooms: mockRooms.slice(0, 1) }}
        onCreate={noop}
        createArt={<GameArt item={item as GameItem} coversUrl={null} size={20} />}
        rulesetBox={<RulesetBoxView ruleset={null} busy={false} onSubmit={noop} onClear={noop} />}
      />
    ))}
  </>
);

/**
 * Home with Project+ ticked: its rooms first, then under a line the other games' rooms, each with its game's picture
 * (board card, 2026-12-09). With no Project+ room, the other games' rooms are listed with no line above them.
 */
export const OtherGamesRooms = () => {
  const games: Record<string, GameItem> = {
    TRZM: { key: "catalog:vbrawl", name: "vBrawl" } as GameItem,
    QWRT: { key: "catalog:cobalt-x", name: "Cobalt X" } as GameItem,
    HBPL: { key: "catalog:rex", name: "REX" } as GameItem,
  };
  const art = (room: PublicRoom) => {
    const item = games[room.code];
    return item ? <GameArt item={item} coversUrl={null} size={28} /> : null;
  };
  const mine = mockRooms.filter((r) => !games[r.code]);
  const others = mockRooms.filter((r) => games[r.code]);
  return (
    <>
      <Frame state={{ kind: "ready", online: 128, rooms: mine, others }} roomArt={art} />
      <Frame state={{ kind: "ready", online: 128, rooms: [], others }} roomArt={art} />
    </>
  );
};

export const Loading = () => <Frame state={{ kind: "loading" }} />;

export const Unreachable = () => <Frame state={{ kind: "unreachable" }} />;

export const LoggedOut = () => <Frame state={{ kind: "logged-out" }} />;

/** A joinable room under the mouse, and one being pressed. */
export const HoveredRow = () => (
  <Frame state={{ kind: "ready", online: 128, rooms: mockRooms }} forceRowState={{ code: "KFQB", state: "hover" }} />
);

export const PressedRow = () => (
  <Frame state={{ kind: "ready", online: 128, rooms: mockRooms }} forceRowState={{ code: "PLNX", state: "pressed" }} />
);

/** The click is being handed to the game. */
export const Joining = () => <Frame state={{ kind: "ready", online: 128, rooms: mockRooms }} joiningCode="TRZM" />;

/** The game is in a match: the launcher refuses with its message (a toast, as Play's errors are). */
export const GameBusy = () => {
  React.useEffect(() => {
    enqueueSnackbar(SocialMessages.finishGameFirst(), { variant: "warning", persist: true });
  }, []);
  return (
    <ToastProvider>
      <Frame state={{ kind: "ready", online: 128, rooms: mockRooms }} />
    </ToastProvider>
  );
};

/** A window of 900 px (the launcher allows 980 px; a larger Interface Size is narrower still). */
export const NarrowWindow = () => <Frame width={900} state={{ kind: "ready", online: 128, rooms: mockRooms }} />;

/** A narrow page (a small window with the sidebar and players rail open): the rows' cells as wide as they need, the
 * rest for the room's name. */
export const NarrowPage = () => <Frame width={640} state={{ kind: "ready", online: 128, rooms: mockRooms }} />;

/** The narrowest window with the whole header: a long ruleset name, its code and Create room. */
export const NarrowWindowRulesetSet = () => (
  <Frame
    width={900}
    state={{ kind: "ready", online: 7, rooms: mockRooms }}
    onCreate={noop}
    rulesetBox={
      <RulesetBoxView
        ruleset={
          {
            code: "HBXLTQ",
            ruleset: { name: "final destination all items", version: 1, by: "sarahkitty" },
          } as RulesetView
        }
        busy={false}
        onSubmit={noop}
        onClear={noop}
        onDetails={noop}
      />
    }
  />
);
