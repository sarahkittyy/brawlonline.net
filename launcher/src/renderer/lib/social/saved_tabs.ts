import type { SocialPlayer } from "@social/types";

import type { ChatTab } from "./use_social";
import { findPlayer, useSocial } from "./use_social";

/**
 * The chat tabs along the bottom are kept per account in localStorage, so the launcher reopens the
 * chats that were up when it closed: the same tabs in the same order, each window open or minimized
 * as it was (Sarah's board: "the launcher should remember what dmschats you had opened when you
 * close and reopen it"). Each keeps the player as last seen, since someone offline with no message
 * this session is in neither the online list nor the conversations (see ChatTab).
 */
const KEY_PREFIX = "chatTabs:";
/** More than fit along the bar; a bigger list wasn't written by us. */
const MAX_TABS = 30;
const MAX_UID = 64;

const keyFor = (you: string) => `${KEY_PREFIX}${you}`;

const isPlayer = (p: any, uid: string): p is SocialPlayer =>
  p != null &&
  typeof p === "object" &&
  p.uid === uid &&
  typeof p.displayName === "string" &&
  typeof p.connectCode === "string";

/** The tabs stored for an account, leaving out any entry that doesn't parse. */
export function parseSavedTabs(raw: string | null): ChatTab[] {
  if (!raw) {
    return [];
  }
  let list: unknown;
  try {
    list = JSON.parse(raw);
  } catch {
    return [];
  }
  if (!Array.isArray(list)) {
    return [];
  }
  const out: ChatTab[] = [];
  const seen = new Set<string>();
  for (const t of list.slice(0, MAX_TABS)) {
    if (!t || typeof t !== "object" || typeof t.uid !== "string" || !t.uid || t.uid.length > MAX_UID) {
      continue;
    }
    if (seen.has(t.uid)) {
      continue;
    }
    seen.add(t.uid);
    out.push({
      uid: t.uid,
      open: t.open === true,
      z: Number.isFinite(t.z) ? Math.max(0, Math.floor(t.z)) : 0,
      ...(isPlayer(t.player, t.uid) && { player: t.player }),
    });
  }
  return out;
}

/** The tabs as stored: each with the player as the launcher knows them now. */
export function savedTabsJson(tabs: ChatTab[], find: (uid: string) => SocialPlayer | undefined): string {
  return JSON.stringify(
    tabs.slice(0, MAX_TABS).map((t) => {
      const player = find(t.uid) ?? t.player;
      return { uid: t.uid, open: t.open, z: t.z, ...(player && { player }) };
    }),
  );
}

/**
 * The tabs once an account's are read in: the stored ones first, in their order, then any the
 * launcher opened before the account was known (a message that came first), which win over a
 * stored tab of the same player.
 */
export function mergeSavedTabs(saved: ChatTab[], current: ChatTab[]): ChatTab[] {
  const have = new Set(current.map((t) => t.uid));
  const z = saved.reduce((m, t) => Math.max(m, t.z), 0);
  return [...saved.filter((t) => !have.has(t.uid)), ...current.map((t) => ({ ...t, z: t.z + z }))];
}

/**
 * Follows the social state's account: when it becomes known its tabs are read in (a different
 * account's replace the ones up), and from then on every change to the tabs is written back.
 * Returns the unsubscribe.
 */
export function installSavedTabs(storage: Storage = localStorage): () => void {
  let you: string | undefined;
  let written: string | undefined;

  const write = () => {
    if (!you) {
      return;
    }
    const { tabs, state } = useSocial.getState();
    const json = savedTabsJson(tabs, (uid) => findPlayer(state, uid));
    if (json === written) {
      return;
    }
    written = json;
    try {
      storage.setItem(keyFor(you), json);
    } catch {
      // Storage full or unavailable: the tabs just aren't remembered.
    }
  };

  const follow = () => {
    const next = useSocial.getState().state.you;
    if (!next || next === you) {
      return;
    }
    const first = you === undefined;
    you = next;
    let raw: string | null = null;
    try {
      raw = storage.getItem(keyFor(next));
    } catch {
      raw = null;
    }
    written = raw ?? undefined;
    const saved = parseSavedTabs(raw);
    // Tabs up before any account was known are this account's; another account's are not.
    useSocial.setState({ tabs: first ? mergeSavedTabs(saved, useSocial.getState().tabs) : saved });
  };

  let lastTabs = useSocial.getState().tabs;
  const unsubscribe = useSocial.subscribe(() => {
    follow();
    const tabs = useSocial.getState().tabs;
    if (tabs !== lastTabs) {
      lastTabs = tabs;
      write();
    }
  });
  follow();
  return unsubscribe;
}
