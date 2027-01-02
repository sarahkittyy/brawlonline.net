/**
 * `brawlonline://` links (docs/rulesets-protocol.md §4). The website's `/r/<code>` page opens
 * `brawlonline://room/create?ruleset=<code>`: the launcher makes the code the account's remembered
 * ruleset and creates a room with it, as Home's Create room does; `&private=1` (the page's CREATE
 * PRIVATE ROOM) makes the room private. The OS hands the link to the
 * launcher on the command line (Windows, Linux; a running launcher gets it as `second-instance`) or
 * as `open-url` (macOS). The Discord activity's buttons (renderer/lib/discord) go through the website
 * (`/?join=<code>`, `/?watch=<stream>`) to `brawlonline://room/join?code=<code>` (the launcher joins
 * the room, as Join their room does) and `brawlonline://watch?stream=<stream>` (it watches that live
 * game on the Spectate tab). `brawlonline://play` starts the game as the Play button does, with P+ booted (Theatre's
 * Brawl Online button on a TV PC). `brawlonline://mod?id=<id>` opens that GameBanana mod's page on the Skins page
 * (the copied link `/?mod=<id>` goes through the website to it), `bo<number>` one of our own server's, `nu<number>` SSBM Nucleus's. `brawlonline://ruleset/use?code=<code>` (the website's
 * ENABLE THIS RULESET) makes the code the remembered ruleset and opens it on the Rulesets page. `brawlonline://wii` (the
 * website's /wii) opens the Wii page. The website's `/t/<code>` page (docs/design/tournaments-ui.md §8) opens
 * `brawlonline://tournament/<code>?event=<n>`: the launcher shows that tournament on that event; with `&set=<id>` the
 * set's panel is open, and with `&watch=1` too the launcher watches the set's game (or waits for it to start). Nothing
 * else is acted on; anything else in the scheme is logged and dropped.
 * The app parses links itself (src-tauri/crates/common/src/brawl_link.rs); this is the page's copy of the same rules.
 */

import { BASE_DOMAIN, URL_SCHEME } from "@common/product";
import { parseRulesetCode } from "@common/rulesets";

export type BrawlLink =
  | {
      kind: "create-room";
      /** The ruleset code, normalized; null: the remembered one stays. */
      ruleset: string | null;
      /** `private=1` (or `true`): a private room, joinable by its code only. */
      isPrivate: boolean;
    }
  | {
      kind: "tournament";
      /** The tournament's code, normalized (the alphabet of a ruleset's). */
      code: string;
      /** The event shown (its number, from 1); null: the tournament's first. */
      event: number | null;
      /** A set (its id) whose panel is open; null: none. */
      set: number | null;
      /** `watch=1` with a set: its game is watched, or waited for. */
      watch: boolean;
    }
  | {
      kind: "join-room";
      /** 4 letters, no vowels or Y. */
      code: string;
    }
  | {
      /** Play, with the game booted. */
      kind: "play";
    }
  | {
      kind: "watch";
      /** A /v1/live stream id (12 hex digits). */
      stream: string;
    }
  | {
      /** A mod's page on the Skins page. */
      kind: "mod";
      /** GameBanana's id of it, `bo<number>`: one on our own server, or `nu<number>`: SSBM Nucleus's. */
      id: string;
    }
  | {
      /** The ruleset new rooms start with from now on. */
      kind: "use-ruleset";
      /** Normalized. */
      code: string;
    }
  | {
      /** The Wii page, where an SD card for a real Wii is made. */
      kind: "wii";
    };

/** The web link to a mod's page, for others to open in their launcher (website/script.js launcherLink). */
export const modUrl = (id: string) => `https://${BASE_DOMAIN}/?mod=${id}`;

/** Whether a command-line argument (or an open-url) is one of our links. */
export function isBrawlLink(arg: string): boolean {
  return arg.toLowerCase().startsWith(`${URL_SCHEME}:`);
}

/** The first of our links on a command line, if any. */
export function findBrawlLink(argv: readonly string[]): string | undefined {
  return argv.find(isBrawlLink);
}

/** Reads a link; null for anything we don't act on (another path, a bad ruleset code). */
export function parseBrawlLink(link: string): BrawlLink | null {
  let url: URL;
  try {
    url = new URL(link);
  } catch {
    return null;
  }
  if (url.protocol !== `${URL_SCHEME}:`) {
    return null;
  }
  // `brawlonline://room/create`: host "room", path "/create" (a trailing slash is fine).
  const target = `${url.hostname}${url.pathname}`.replace(/\/+$/, "").toLowerCase();
  // `brawlonline://tournament/<code>`: host "tournament", the code its only path part.
  const tournament = /^tournament\/([^/]+)$/.exec(target);
  if (tournament) {
    const code = parseRulesetCode(tournament[1]!);
    if (!code) {
      return null;
    }
    // A small whole number, or nothing: an event's number (from 1), a set's id (from 0).
    const whole = (name: string, least: number): number | null => {
      const raw = url.searchParams.get(name) ?? "";
      const n = /^\d{1,6}$/.test(raw) ? Number(raw) : NaN;
      return Number.isInteger(n) && n >= least ? n : null;
    };
    const set = whole("set", 0);
    const watching = (url.searchParams.get("watch") ?? "").toLowerCase();
    return {
      kind: "tournament",
      code,
      event: whole("event", 1),
      set,
      watch: set != null && (watching === "1" || watching === "true"),
    };
  }
  if (target === "room/join") {
    const code = (url.searchParams.get("code") ?? "").toUpperCase();
    return /^[BCDFGHJKLMNPQRSTVWXZ]{4}$/.test(code) ? { kind: "join-room", code } : null;
  }
  if (target === "play") {
    return { kind: "play" };
  }
  if (target === "wii") {
    return { kind: "wii" };
  }
  if (target === "watch") {
    const stream = (url.searchParams.get("stream") ?? "").toLowerCase();
    return /^[0-9a-f]{12}$/.test(stream) ? { kind: "watch", stream } : null;
  }
  if (target === "mod") {
    const id = url.searchParams.get("id") ?? "";
    return /^(bo|nu)?[1-9][0-9]{0,9}$/.test(id) ? { kind: "mod", id } : null;
  }
  if (target === "ruleset/use") {
    const code = parseRulesetCode(url.searchParams.get("code") ?? "");
    return code ? { kind: "use-ruleset", code } : null;
  }
  if (target !== "room/create") {
    return null;
  }
  const priv = (url.searchParams.get("private") ?? "").toLowerCase();
  const isPrivate = priv === "1" || priv === "true";
  const raw = url.searchParams.get("ruleset");
  if (raw === null || raw === "") {
    return { kind: "create-room", ruleset: null, isPrivate };
  }
  const ruleset = parseRulesetCode(raw);
  return ruleset ? { kind: "create-room", ruleset, isPrivate } : null;
}
