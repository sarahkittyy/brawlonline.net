import type { SocialModsRoom, SocialPlayer, SocialRoom, SocialState } from "@social/types";
import { replaceEqualDeep } from "@tanstack/react-query";
import { create } from "zustand";
import { combine } from "zustand/middleware";

/**
 * A chat tab in the bar along the bottom of the window. `z` orders the open windows where they
 * overlap: the one raised last (opened or clicked) is drawn over the others. `player` is who it
 * was opened for, when that came from elsewhere (a profile's Message): someone offline with no
 * conversation yet is in neither the online list nor the conversations. `fresh`: opened by a click on
 * the player, who has been sent nothing from it yet, so its window's minus closes the tab.
 */
export type ChatTab = { uid: string; open: boolean; z: number; player?: SocialPlayer; fresh?: true };

/** The open window drawn over the others, if any. */
export function frontTab(tabs: ChatTab[]): string | null {
  let front: ChatTab | null = null;
  for (const t of tabs) {
    if (t.open && (!front || t.z > front.z)) {
      front = t;
    }
  }
  return front?.uid ?? null;
}

const topZ = (tabs: ChatTab[]) => tabs.reduce((z, t) => Math.max(z, t.z), 0) + 1;

/** Opens (on top) or minimizes a tab's window. */
const toggled = (tabs: ChatTab[], uid: string) =>
  tabs.map((t) => (t.uid === uid ? { ...t, open: !t.open, z: t.open ? t.z : topZ(tabs) } : t));

const raised = (tabs: ChatTab[], uid: string) =>
  frontTab(tabs) === uid ? tabs : tabs.map((t) => (t.uid === uid ? { ...t, z: topZ(tabs) } : t));

/**
 * Home's "Create room" was clicked and the room isn't there yet: invites sent meanwhile wait for it
 * (they go to the new room, not to a Direct 1v1). `fromCode` is the room the player was in when
 * clicking (the game leaves it), so only a different room counts as the new one.
 */
export type PendingRoom = { since: number; fromCode: string | null; invites: SocialPlayer[] };

/** How long a room the player asked for may take to show up (the game may have to start first). */
export const PENDING_ROOM_MS = 120_000;

const emptyState: SocialState = {
  status: "off",
  online: [],
  room: null,
  ignored: [],
  conversations: {},
  invites: [],
  friends: { loaded: false, friends: [], incoming: [], outgoing: [] },
  requestPopups: [],
};

/**
 * The social state from the app (docs/social-protocol.md) and the chat tabs, which only
 * the renderer has: tabs open from the bottom left to the right, in the order they were opened.
 */
/** The online list is held (holdOnlineList), and the latest list that came meanwhile. */
let onlineHeld = false;
let heldOnline: SocialPlayer[] | null = null;

export const useSocial = create(
  combine({ state: emptyState, tabs: [] as ChatTab[], pendingRoom: null as PendingRoom | null }, (set, get) => {
    const setState = (incoming: SocialState) => {
      // Every change comes from the app all new (IPC): what is the same as before keeps its
      // object, so the lists drawn from it (the online list's rows, memoized) draw again only what changed. With
      // hundreds of players online every player's change drew the whole list again, 90-230 ms a frame, and the page
      // beside it stuttered as it scrolled (bug reports #629 and #632, launcher 0.2.45).
      const shown = get().state;
      const state = replaceEqualDeep(shown, incoming);
      // While the launcher is quiet (launcher_quiet.ts) the online list keeps the players it had: everything else
      // comes in at once (messages, invites, the room), the list once the window is looked at again.
      if (onlineHeld && state.status === "online" && shown.status === "online") {
        heldOnline = state.online;
        set({ state: { ...state, online: shown.online } });
        return;
      }
      heldOnline = null;
      set({ state });
    };
    return {
      setState,
      /**
       * The parts of the state that changed (social_stateChanged), over the state shown (the online list as it really
       * is while held): what did not change keeps its objects, so it is not compared again.
       */
      applyChanges: (changes: Partial<SocialState>) => {
        const shown = get().state;
        const latest = onlineHeld && heldOnline ? { ...shown, online: heldOnline } : shown;
        setState({ ...latest, ...changes });
      },
      startPendingRoom: () =>
        set({ pendingRoom: { since: Date.now(), fromCode: get().state.room?.code ?? null, invites: [] } }),
      /** Ends the wait and hands back the invites that waited for the room. */
      endPendingRoom: (): SocialPlayer[] => {
        const invites = get().pendingRoom?.invites ?? [];
        set({ pendingRoom: null });
        return invites;
      },
      queueInvite: (player: SocialPlayer) => {
        const pending = get().pendingRoom;
        if (pending && !pending.invites.some((p) => p.uid === player.uid)) {
          set({ pendingRoom: { ...pending, invites: [...pending.invites, player] } });
        }
      },
      /** Opens (and expands, unless `expand` is false) the player's tab, adding it if needed. */
      openTab: (uid: string, expand = true, player?: SocialPlayer) => {
        const tabs = get().tabs;
        const existing = tabs.find((t) => t.uid === uid);
        if (existing) {
          if (expand && (!existing.open || frontTab(tabs) !== uid)) {
            set({ tabs: tabs.map((t) => (t.uid === uid ? { ...t, open: true, z: topZ(tabs) } : t)) });
          }
          return;
        }
        set({
          tabs: [
            ...tabs,
            { uid, open: expand, z: topZ(tabs), ...(player && { player }), ...(expand && { fresh: true }) },
          ],
        });
      },
      /** A window's minus and Esc: minimizes it, or closes the whole tab while nothing was sent from it. */
      minimizeTab: (uid: string) => {
        const tabs = get().tabs;
        const fresh = tabs.some((t) => t.uid === uid && t.fresh);
        set({
          tabs: fresh
            ? tabs.filter((t) => t.uid !== uid)
            : tabs.map((t) => (t.uid === uid ? { ...t, open: false } : t)),
        });
      },
      /** A message was sent from the tab: from now on its minus minimizes. */
      keepTab: (uid: string) =>
        set({ tabs: get().tabs.map((t) => (t.uid === uid && t.fresh ? { ...t, fresh: undefined } : t)) }),
      /** Draws an open window over the others. */
      raiseTab: (uid: string) => set({ tabs: raised(get().tabs, uid) }),
      /** A tab's header: brings its window to the front if another covers it, else opens or minimizes it. */
      clickTab: (uid: string) => {
        const tabs = get().tabs;
        const covered = tabs.some((t) => t.uid === uid && t.open) && frontTab(tabs) !== uid;
        set({ tabs: covered ? raised(tabs, uid) : toggled(tabs, uid) });
      },
      closeTab: (uid: string) => set({ tabs: get().tabs.filter((t) => t.uid !== uid) }),
    };
  }),
);

/** The new room, once the room the player asked for has shown up. */
export function arrivedRoom(pending: PendingRoom | null, room: SocialRoom | null): SocialRoom | null {
  return pending && room && room.code !== pending.fromCode ? room : null;
}

/** Whether an invite now waits for a room the player asked for. */
export function waitsForRoom(pending: PendingRoom | null, room: SocialRoom | null): boolean {
  return pending != null && arrivedRoom(pending, room) == null;
}

/** Why "Invite to game" is greyed out, or undefined when it can be used: the room an invite is to (the P+ room,
 * else the Other Games room) has no empty open slot. */
export function inviteBlocked(room: SocialRoom | null, modsRoom?: SocialModsRoom | null): "full" | undefined {
  const to = room ?? modsRoom;
  return to && !to.joinable ? "full" : undefined;
}

/** The Other Games room an invite is to now: the player's, when they are in no P+ room (bug report #470). */
export function modsRoomInvite(state: SocialState): SocialModsRoom | null {
  return state.room ? null : state.modsRoom ?? null;
}

const onlineIndexes = new WeakMap<SocialPlayer[], Map<string, SocialPlayer>>();

/**
 * The online list by uid, made once per list (a change brings a new list): the rows that ask whether their player is
 * online look it up, where each scanned the whole list, hundreds of rows over hundreds of players on every change of
 * the social state.
 */
export function onlineByUid(online: SocialPlayer[]): Map<string, SocialPlayer> {
  let index = onlineIndexes.get(online);
  if (!index) {
    index = new Map();
    for (const p of online) {
      if (!index.has(p.uid)) {
        index.set(p.uid, p);
      }
    }
    onlineIndexes.set(online, index);
  }
  return index;
}

/** Whether the player is in the online list. */
export function isOnline(state: SocialState, uid: string): boolean {
  return onlineByUid(state.online).has(uid);
}

/** A player by uid: the online list first, then the conversations (players who left). */
export function findPlayer(state: SocialState, uid: string): SocialPlayer | undefined {
  return onlineByUid(state.online).get(uid) ?? state.conversations[uid]?.player;
}

/**
 * Holds the online list as it is (`hold`) while the launcher is quiet (launcher_quiet.ts), so the lists that show it
 * don't draw again on every player's change beside a game; letting go shows the latest list.
 */
export function holdOnlineList(hold: boolean): void {
  onlineHeld = hold;
  if (!hold && heldOnline) {
    const online = heldOnline;
    heldOnline = null;
    useSocial.setState((s) => ({ state: { ...s.state, online } }));
  }
}
