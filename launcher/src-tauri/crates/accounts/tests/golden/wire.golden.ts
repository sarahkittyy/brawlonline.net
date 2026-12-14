/**
 * What src/accounts really sends and how it reads every answer: each case is one call of the accounts manager (or of
 * the HTTP client) against plain TCP servers on this computer that answer with the case's bytes. Written out: the
 * requests as their lines arrived (the request line, the headers in order, the body), what the call resolved to (as the
 * page's bridge writes it, src/tauri/codec.ts) or threw, and the stored sessions when the call changed them. For
 * crates/accounts (tests/wire.rs), which makes the same calls against servers that send the same bytes:
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/accounts/tests/golden/wire.golden.ts > src-tauri/crates/accounts/tests/golden/wire.json
 *
 * It takes about 20 s: the cases marked `slow` wait for the client's own 15 s timeout.
 *
 * In the file: `<port>` and `<portB>` are the two servers' ports; an answer's `raw` is its bytes, one character each;
 * `then` says what the server does after writing them (`end`: closes the connection, `stall`: nothing, ever; without
 * it: waits for the next request). An argument `{"$undefined":true}` is `undefined`, `{"$bytes":"<hex>"}` a
 * Uint8Array, `{"$logs":"<hex>"}` a function that resolves to those bytes and `{"$logsError":"..."}` one that throws.
 */
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "fs";
import net from "net";
import os from "os";
import path from "path";
import zlib from "zlib";

import { AccountsManager } from "../../../../../src/accounts/accounts_manager";
import { AccountsHttpClient } from "../../../../../src/accounts/client";
import { SessionStore } from "../../../../../src/accounts/session_store";
import { defaultRuleset } from "../../../../../src/common/rulesets";
import { encode } from "../../../../../src/tauri/codec";

// On this PC Node gives a connection to 127.0.0.1 up after 250 ms unless this is off.
net.setDefaultAutoSelectFamily(false);

const UID = "0b6f2a5e-0000-4000-8000-000000000001";
const OTHER = "0b6f2a5e-0000-4000-8000-000000000002";
/** Every kind of character a path or a query has to escape. */
const ODD = "a b/c?d#e&f=g%h+i'j(k)*l!m~n.o_p-q\"r<s>t\\u|v^w`x{y}z@:;,$[]ñねこ😀";
const USER_AGENT = "brawl-online-launcher/0.2.44";
const SEED: Record<string, string> = { [UID]: "plain:tok-1", [OTHER]: "plain:tok-2" };

type Answer = { raw: string; then?: "end" | "stall" };
type Case = {
  name: string;
  /** `client`: a method of AccountsHttpClient; else of AccountsManager. */
  target?: "client";
  method: string;
  args: unknown[];
  answers?: Answer[];
  answersB?: Answer[];
  /** The base URL when it is not server A's (`<port>`, `<closed>` are filled in). */
  baseUrl?: string;
  /** Waits for the client's timeout: run beside the others of its kind. */
  slow?: boolean;
};

const REASONS: Record<number, string> = {
  200: "OK",
  201: "Created",
  204: "No Content",
  205: "Reset Content",
  301: "Moved Permanently",
  302: "Found",
  303: "See Other",
  307: "Temporary Redirect",
  308: "Permanent Redirect",
  400: "Bad Request",
  401: "Unauthorized",
  403: "Forbidden",
  404: "Not Found",
  409: "Conflict",
  413: "Payload Too Large",
  422: "Unprocessable Entity",
  429: "Too Many Requests",
  500: "Internal Server Error",
  502: "Bad Gateway",
  503: "Service Unavailable",
};

const latin1 = (bytes: Buffer) => bytes.toString("latin1");

/** An answer with a body of these bytes. */
function answer(status: number, body: Buffer | string | null, headers: string[] = [], then?: Answer["then"]): Answer {
  const bytes = body === null ? null : typeof body === "string" ? Buffer.from(body, "utf8") : body;
  const lines = [`HTTP/1.1 ${status} ${REASONS[status] ?? "Status"}`, ...headers];
  if (bytes !== null && !headers.some((h) => /^(content-length|transfer-encoding):/i.test(h))) {
    lines.push(`content-length: ${bytes.length}`);
  }
  const raw = `${lines.join("\r\n")}\r\n\r\n${bytes === null ? "" : latin1(bytes)}`;
  return then ? { raw, then } : { raw };
}
const json = (status: number, body: unknown, headers: string[] = []) =>
  answer(status, JSON.stringify(body), ["content-type: application/json", ...headers]);
const text = (status: number, body: string, headers: string[] = []) =>
  answer(status, body, ["content-type: text/plain; charset=utf-8", ...headers]);
/** No body: a 204 as it is; another status says so with a length of 0 (without one the body would last until the connection closes). */
const noBody = (status: number) => answer(status, status === 204 ? null : "");
const error = (status: number, code: string, message: string, headers: string[] = []) =>
  json(status, { error: { code, message } }, headers);
const redirect = (status: number, location: string) => answer(status, "", [`location: ${location}`]);

const me = {
  uid: UID,
  email: "alice@example.test",
  emailVerified: true,
  emailVerificationRequired: true,
  displayName: "alice",
  connectCode: "ALIC#1",
  playKey: "pk",
  latestVersion: "0.1.0",
  role: "user",
  userJson: { uid: UID, playKey: "pk", connectCode: "ALIC#1", displayName: "alice", latestVersion: "0.1.0" },
};
const U = { $undefined: true };
const bytes = (hex: string) => ({ $bytes: hex });
const ruleset = defaultRuleset();
const stamina = {
  ...ruleset,
  game: "rex-0.5",
  name: "Stamina ねこ",
  rules: { ...ruleset.rules, special: { stamina: "stamina", size: "off" }, staminaType: 2, damageGauge: false },
};
const view = {
  code: "BCDFGH",
  ruleset,
  hash: "ab",
  createdAt: "2026-10-09T12:00:00Z",
  newer: null,
  link: "l",
  games: 3,
};
const draft = { id: "d1", basedOn: null, ruleset, problem: null, createdAt: "c", updatedAt: "u" };
const adminUser = {
  uid: OTHER,
  displayName: "bob",
  connectCode: "BOB#2",
  muted: false,
  nameLocked: false,
  socialsLocked: false,
  socials: [],
  banned: false,
  admin: false,
};
const profile = { uid: UID, displayName: "alice", connectCode: "ALIC#1", link: null, ranked: { rank: null } };
const zip = "504b0506000102fdfeff";

/** Every method, with the arguments the launcher gives it and others that have to be escaped. */
const calls: Case[] = [
  {
    name: "signUp",
    method: "signUp",
    args: [{ email: "new@example.test", password: 'a "long" pass\\word ねこ', displayName: "new", extra: "dropped" }],
    answers: [json(201, { sessionToken: "tok-new", user: { ...me, uid: "uid-new" } })],
  },
  {
    name: "signUp without a field",
    method: "signUp",
    args: [{ password: "p", email: "e" }],
    answers: [error(400, "bad_request", "A display name is needed")],
  },
  {
    name: "login",
    method: "login",
    args: ["alice@example.test", "päss wörd \u{1f600}"],
    answers: [json(200, { sessionToken: "tok-9", user: me })],
  },
  {
    name: "login refused",
    method: "login",
    args: ["a@b.c", "nope"],
    answers: [error(401, "bad_credentials", "Wrong email or password")],
  },
  { name: "logout", method: "logout", args: [UID], answers: [noBody(204)] },
  { name: "logout, the server refusing", method: "logout", args: [UID], answers: [error(500, "internal", "Oops")] },
  { name: "logout without a session", method: "logout", args: ["nobody"] },
  { name: "hasSession", method: "hasSession", args: [UID] },
  { name: "hasSession of nobody", method: "hasSession", args: ["nobody"] },
  { name: "me", method: "me", args: [UID], answers: [json(200, me)] },
  { name: "me without a session", method: "me", args: ["nobody"] },
  {
    name: "me with a session the server refuses",
    method: "me",
    args: [UID],
    answers: [error(401, "unauthorized", "Not logged in")],
  },
  { name: "resendVerification", method: "resendVerification", args: [UID], answers: [noBody(204)] },
  { name: "changeEmail", method: "changeEmail", args: [UID, "alice@right.test"], answers: [json(200, me)] },
  {
    name: "requestPasswordReset",
    method: "requestPasswordReset",
    args: ["alice@example.test"],
    answers: [noBody(204)],
  },
  { name: "initNetplay", method: "initNetplay", args: [UID, "ALIC"], answers: [json(200, me)] },
  { name: "rename", method: "rename", args: [UID, "alïce ネコ"], answers: [json(200, me)] },
  { name: "userJson", target: "client", method: "userJson", args: ["tok-1"], answers: [json(200, me.userJson)] },
  { name: "publicUser", method: "publicUser", args: [UID], answers: [json(200, { uid: UID, displayName: "alice" })] },
  { name: "publicUser of a game", method: "publicUser", args: [UID, "vbrawl-v4"], answers: [json(200, { uid: UID })] },
  { name: "publicUser, escaped", method: "publicUser", args: [ODD, ODD], answers: [json(200, { uid: UID })] },
  { name: "publicUser, an empty game", method: "publicUser", args: [UID, ""], answers: [json(200, { uid: UID })] },
  {
    name: "updateProfile",
    method: "updateProfile",
    args: [
      UID,
      {
        mains: ["mario", "fox"],
        country: null,
        showCountry: true,
        socials: { twitch: "@sarah", discord: null },
        primaryGame: "",
      },
    ],
    answers: [json(200, profile)],
  },
  { name: "updateProfile with nothing", method: "updateProfile", args: [UID, {}], answers: [json(200, profile)] },
  { name: "profile", method: "profile", args: ["ALIC#1"], answers: [json(200, profile)] },
  { name: "profile of a game", method: "profile", args: [UID, "cobalt-1.35"], answers: [json(200, profile)] },
  { name: "profile, escaped", method: "profile", args: [ODD, ODD], answers: [json(200, profile)] },
  { name: "profile, an empty game", method: "profile", args: [UID, ""], answers: [json(200, profile)] },
  { name: "profile of two dots", method: "profile", args: [".."], answers: [json(200, profile)] },
  {
    name: "cooldownNotice",
    method: "cooldownNotice",
    args: [UID],
    answers: [json(200, { notice: { id: 3, reason: "desync", endsAt: "2026-10-09T12:00:00Z" } })],
  },
  { name: "cooldownNotice, none", method: "cooldownNotice", args: [UID], answers: [json(200, { notice: null })] },
  { name: "dismissCooldownNotice", method: "dismissCooldownNotice", args: [UID], answers: [noBody(204)] },
  {
    name: "twitchLink",
    method: "twitchLink",
    args: [UID],
    answers: [json(200, { available: true, linked: null, handle: "sarah" })],
  },
  {
    name: "twitchConnect",
    method: "twitchConnect",
    args: [UID],
    answers: [json(200, { url: "https://id.twitch.tv/x" })],
  },
  { name: "twitchDisconnect", method: "twitchDisconnect", args: [UID], answers: [noBody(204)] },
  {
    name: "twitchStreams",
    method: "twitchStreams",
    args: [UID],
    answers: [json(200, { streams: [{ uid: OTHER, viewers: 12 }] })],
  },
  { name: "launcherSettings", method: "launcherSettings", args: [], answers: [json(200, { tournamentsUrl: null })] },
  {
    name: "leaderboard",
    method: "leaderboard",
    args: [{}],
    answers: [json(200, { entries: [], next: null, total: 0 })],
  },
  {
    name: "leaderboard, every field",
    method: "leaderboard",
    args: [{ limit: 50, after: "a+b/c", q: "beef#5 ", game: "vbrawl-v4" }],
    answers: [json(200, { entries: [], next: "Y3Vy", total: 0 })],
  },
  {
    name: "leaderboard, odd values",
    method: "leaderboard",
    args: [{ limit: 0, after: "", q: ODD, game: U }],
    answers: [json(200, { entries: [], next: null, total: 0 })],
  },
  {
    name: "leaderboard, a fraction",
    method: "leaderboard",
    args: [{ limit: 2.5, q: "é ネ*-._~" }],
    answers: [json(200, {})],
  },
  {
    name: "matchHistory",
    method: "matchHistory",
    args: [UID, { mode: "ranked", limit: U, before: "Yz", opponent: U }],
    answers: [json(200, { matches: [], next: null })],
  },
  {
    name: "matchHistory, every field",
    method: "matchHistory",
    args: [UID, { mode: "all", limit: 20, before: "a=b&c", opponent: `${OTHER},${UID}` }],
    answers: [json(200, { matches: [], next: null })],
  },
  { name: "opponents", method: "opponents", args: [UID, "bo b"], answers: [json(200, { players: [{ uid: OTHER }] })] },
  { name: "opponents, an empty search", method: "opponents", args: [UID, ""], answers: [json(200, { players: [] })] },
  {
    name: "friendsLeaderboard",
    method: "friendsLeaderboard",
    args: [UID],
    answers: [json(200, { entries: [], next: null, total: 4 })],
  },
  {
    name: "friendsLeaderboard of a game",
    method: "friendsLeaderboard",
    args: [UID, "rex-0.5"],
    answers: [json(200, { entries: [] })],
  },
  {
    name: "rooms",
    method: "rooms",
    args: [UID],
    answers: [json(200, { online: 3, rooms: [], updatedAt: "2026-10-09T12:00:00.000Z" })],
  },
  { name: "startSearch", method: "startSearch", args: [UID, "ranked", ["pplus", "vbrawl-v4"]], answers: [noBody(204)] },
  { name: "cancelSearch", method: "cancelSearch", args: [UID], answers: [noBody(204)] },
  {
    name: "searchStatus, searching",
    method: "searchStatus",
    args: [UID],
    answers: [json(200, { state: "searching", found: 1 })],
  },
  {
    name: "searchStatus, found",
    method: "searchStatus",
    args: [UID],
    answers: [
      json(200, {
        state: "found",
        found: {
          type: "x",
          pair: 12,
          mode: "ranked",
          game: "pplus",
          opponent: { uid: OTHER, displayName: "bob", connectCode: "BOB#2", more: 1 },
        },
      }),
    ],
  },
  {
    name: "searchStatus, found without a pair",
    method: "searchStatus",
    args: [UID],
    answers: [
      json(200, {
        state: "found",
        found: { mode: "unranked", game: "g", opponent: { uid: "u", displayName: "", connectCode: "" } },
      }),
    ],
  },
  {
    name: "searchStatus, found something else",
    method: "searchStatus",
    args: [UID],
    answers: [json(200, { state: "found", found: { mode: "twos", game: "g" } })],
  },
  { name: "searchStatus, none", method: "searchStatus", args: [UID], answers: [json(200, { state: "none" })] },
  {
    name: "setRoomName",
    method: "setRoomName",
    args: [UID, "pplus", "friendlies ネコ"],
    answers: [json(200, { kind: "pplus", name: "friendlies" })],
  },
  {
    name: "setRoomName, none",
    method: "setRoomName",
    args: [UID, "mods", null],
    answers: [json(200, { kind: "mods", name: null })],
  },
  { name: "adminPlayers", method: "adminPlayers", args: [UID], answers: [json(200, { players: [] })] },
  {
    name: "adminPlayers, searched",
    method: "adminPlayers",
    args: [UID, "bo#b"],
    answers: [json(200, { players: [{ uid: OTHER, banned: false }] })],
  },
  { name: "adminUser", method: "adminUser", args: [UID, OTHER], answers: [json(200, adminUser)] },
  {
    name: "adminUser, escaped",
    method: "adminUser",
    args: [UID, ODD],
    answers: [error(404, "not_found", "Not found")],
  },
  { name: "adminSetMuted", method: "adminSetMuted", args: [UID, OTHER, true], answers: [json(200, adminUser)] },
  { name: "adminSetBanned", method: "adminSetBanned", args: [UID, OTHER, false], answers: [json(200, adminUser)] },
  {
    name: "adminUpdateUser",
    method: "adminUpdateUser",
    args: [
      UID,
      OTHER,
      { displayName: "bobby", connectCode: "BOB#3", nameLocked: true, socialsLocked: false, clearSocials: true },
    ],
    answers: [json(200, adminUser)],
  },
  {
    name: "adminUpdateUser, a taken code",
    method: "adminUpdateUser",
    args: [UID, OTHER, { connectCode: "ALIC#1" }],
    answers: [error(409, "code_taken", "That code is taken")],
  },
  {
    name: "adminCodeOwner",
    method: "adminCodeOwner",
    args: [UID, "BOB#2"],
    answers: [json(200, { code: "BOB#2", uid: OTHER, displayName: "bob" })],
  },
  {
    name: "adminRenameRoom",
    method: "adminRenameRoom",
    args: [UID, "KFQB", "a room"],
    answers: [json(200, { kind: "pplus", name: "a room" })],
  },
  {
    name: "adminRenameRoom, none, escaped",
    method: "adminRenameRoom",
    args: [UID, ODD, null],
    answers: [json(200, { kind: "mods", name: null })],
  },
  {
    name: "modRoom",
    method: "modRoom",
    args: [UID, "KFQB"],
    answers: [json(200, { code: "KFQB", build: { hash: "h", name: "n" }, hostName: "alice", players: 1, open: 4 })],
  },
  {
    name: "uploadSdListing",
    method: "uploadSdListing",
    args: [UID, "ab".repeat(32), bytes("04000000010203040000ff807f")],
    answers: [noBody(201)],
  },
  {
    name: "uploadSdListing, nothing",
    method: "uploadSdListing",
    args: [UID, "ab".repeat(32), bytes("")],
    answers: [noBody(201)],
  },
  {
    name: "sdListing",
    method: "sdListing",
    args: [UID, "ab".repeat(32)],
    answers: [
      answer(200, Buffer.from("04000000010203040000ff807f", "hex"), ["content-type: application/octet-stream"]),
    ],
  },
  {
    name: "sdListing, none",
    method: "sdListing",
    args: [UID, "ab".repeat(32)],
    answers: [error(404, "not_found", "Not found")],
  },
  {
    name: "sdListing, empty",
    method: "sdListing",
    args: [UID, ODD],
    answers: [answer(200, "", ["content-type: application/octet-stream"])],
  },
  {
    name: "uploadRoomSave",
    method: "uploadRoomSave",
    args: [UID, "cd".repeat(32), bytes("00ff10")],
    answers: [noBody(204)],
  },
  {
    name: "roomSave",
    method: "roomSave",
    args: [UID, "cd".repeat(32)],
    answers: [answer(200, Buffer.from("00ff10", "hex"), ["content-type: application/octet-stream"])],
  },
  { name: "roomSave, none", method: "roomSave", args: [UID, ODD], answers: [error(404, "not_found", "Not found")] },
  { name: "ruleset", method: "ruleset", args: ["BCDFGH"], answers: [json(200, view)] },
  { name: "ruleset, escaped", method: "ruleset", args: [ODD], answers: [error(404, "not_found", "Not found")] },
  {
    name: "latestChangelog",
    method: "latestChangelog",
    args: [],
    answers: [json(200, { changelog: { id: 4, html: "<p>ネコ</p>", publishedAt: "p" } })],
  },
  { name: "latestChangelog, none", method: "latestChangelog", args: [], answers: [json(200, { changelog: null })] },
  { name: "changelogs", method: "changelogs", args: [{}], answers: [json(200, { changelogs: [], next: null })] },
  {
    name: "changelogs, every field",
    method: "changelogs",
    args: [{ limit: 10, before: "2026-11-12T10:00:00.000Z", after: "bz0x", emissary: 1 }],
    answers: [json(200, { changelogs: [], next: null })],
  },
  { name: "browseRulesets", method: "browseRulesets", args: [{}], answers: [json(200, { rulesets: [], next: "cjE" })] },
  {
    name: "browseRulesets, every field",
    method: "browseRulesets",
    args: [{ q: "nor cal", game: "rex-0.5", limit: 30, after: "cjE" }],
    answers: [json(200, { rulesets: [view], next: null })],
  },
  {
    name: "myRulesets",
    method: "myRulesets",
    args: [UID],
    answers: [json(200, { drafts: [draft], published: [view] })],
  },
  {
    name: "recentRulesets",
    method: "recentRulesets",
    args: [UID],
    answers: [json(200, { rulesets: [{ ...view, usedAt: "u" }] })],
  },
  {
    name: "publishRuleset, a ruleset",
    method: "publishRuleset",
    args: [UID, { ruleset, basedOn: null }],
    answers: [json(200, view)],
  },
  {
    name: "publishRuleset, special rows",
    method: "publishRuleset",
    args: [UID, { basedOn: "BCDFGH", ruleset: stamina }],
    answers: [json(200, view)],
  },
  {
    name: "publishRuleset, a draft",
    method: "publishRuleset",
    args: [UID, { draftId: "d1" }],
    answers: [json(200, view)],
  },
  { name: "setRulesetHidden", method: "setRulesetHidden", args: [UID, "BCDFGH", true], answers: [noBody(204)] },
  {
    name: "createRulesetDraft",
    method: "createRulesetDraft",
    args: [UID, { ruleset, basedOn: "BCDFGH" }],
    answers: [json(200, draft)],
  },
  {
    name: "createRulesetDraft, special rows",
    method: "createRulesetDraft",
    args: [UID, { ruleset: stamina }],
    answers: [json(200, draft)],
  },
  {
    name: "updateRulesetDraft",
    method: "updateRulesetDraft",
    args: [UID, "d1", { ruleset: stamina, basedOn: null }],
    answers: [json(200, draft)],
  },
  {
    name: "updateRulesetDraft, escaped",
    method: "updateRulesetDraft",
    args: [UID, ODD, { ruleset }],
    answers: [error(404, "not_found", "Not found")],
  },
  { name: "deleteRulesetDraft", method: "deleteRulesetDraft", args: [UID, "d1"], answers: [noBody(204)] },
  { name: "rememberedRuleset", method: "rememberedRuleset", args: [UID], answers: [json(200, { ruleset: view })] },
  {
    name: "rememberedRuleset, none",
    method: "rememberedRuleset",
    args: [UID],
    answers: [json(200, { ruleset: null })],
  },
  {
    name: "setRememberedRuleset",
    method: "setRememberedRuleset",
    args: [UID, "BCDFGH"],
    answers: [json(200, { ruleset: view })],
  },
  {
    name: "setRememberedRuleset, none",
    method: "setRememberedRuleset",
    args: [UID, null],
    answers: [json(200, { ruleset: null })],
  },
  {
    name: "sendBugReport, logged in",
    method: "sendBugReport",
    args: [UID, { description: "froze ネコ", launcherVersion: "1.0.0", platform: "Windows 11 x64" }, { $logs: zip }],
    answers: [json(201, { id: 7, uploadToken: "up-7" }), noBody(204)],
  },
  {
    name: "sendBugReport, logged out, the zip refused",
    method: "sendBugReport",
    args: [null, { description: "d", launcherVersion: "v", platform: "p" }, { $logs: zip }],
    answers: [json(201, { id: 8, uploadToken: "up-8" }), error(413, "too_large", "The logs are larger than 32 MB.")],
  },
  {
    name: "sendBugReport, no zip made",
    method: "sendBugReport",
    args: [null, { description: "d", launcherVersion: "v", platform: "p" }, { $logsError: "disk full" }],
    answers: [json(201, { id: 9, uploadToken: "up-9" })],
  },
  {
    name: "sendBugReport, of an account without a session",
    method: "sendBugReport",
    args: ["nobody", { description: "d", launcherVersion: "v", platform: "p" }, { $logs: "" }],
    answers: [json(201, { id: 10, uploadToken: "up-10" }), noBody(204)],
  },
  {
    name: "sendBugReport, the text refused",
    method: "sendBugReport",
    args: [UID, { description: "", launcherVersion: "v", platform: "p" }, { $logs: zip }],
    answers: [error(400, "bad_request", "Say what happened")],
  },
  {
    name: "sendBugReport, the session refused",
    method: "sendBugReport",
    args: [UID, { description: "d", launcherVersion: "v", platform: "p" }, { $logs: zip }],
    answers: [error(401, "unauthorized", "Not logged in")],
  },
  { name: "sessionToken", method: "sessionToken", args: [OTHER] },
  { name: "sessionToken of nobody", method: "sessionToken", args: ["nobody"] },
  {
    name: "a base URL with a path",
    method: "me",
    args: [UID],
    baseUrl: "http://127.0.0.1:<port>/api/x",
    answers: [json(200, me)],
  },
];

/** A body every method reads something from. */
const ANY = {
  notice: { id: 1 },
  streams: [{ uid: "x" }],
  players: [1],
  name: "n",
  kind: "pplus",
  changelog: { id: 2 },
  state: "searching",
  ruleset: { code: "C" },
  rulesets: [{ code: "D" }],
  sessionToken: "tok-any",
  user: { uid: "uid-any" },
  id: 7,
  uploadToken: "up-7",
};
const long = (n: number) => "x".repeat(n);
const gz = zlib.gzipSync(Buffer.from(JSON.stringify(ANY)));
const chunked = (parts: string[]) =>
  `${parts.map((p) => `${Buffer.byteLength(p).toString(16)}\r\n${p}\r\n`).join("")}0\r\n\r\n`;

/** How an answer is read: each of these with each of `READERS`. */
const responses: { name: string; answer: Answer }[] = [
  { name: "200, every field", answer: json(200, ANY) },
  { name: "201, every field", answer: json(201, ANY) },
  { name: "200, an empty object", answer: json(200, {}) },
  { name: "200, null", answer: json(200, null) },
  { name: "200, a list", answer: json(200, [1, 2]) },
  { name: "200, a text", answer: json(200, "text") },
  { name: "200, a number", answer: json(200, 5) },
  { name: "200, true", answer: json(200, true) },
  { name: "200, false", answer: json(200, false) },
  {
    name: "200, fields that are null",
    answer: json(200, {
      notice: null,
      streams: null,
      players: null,
      name: null,
      changelog: null,
      state: null,
      ruleset: null,
      rulesets: null,
      sessionToken: null,
      user: null,
      id: null,
      uploadToken: null,
    }),
  },
  {
    name: "200, fields of other types",
    answer: json(200, {
      notice: 0,
      streams: "s",
      players: {},
      name: 5,
      changelog: false,
      state: "found",
      found: "f",
      ruleset: [],
      rulesets: 1,
      sessionToken: 5,
      user: { uid: 12 },
      id: "x/y",
      uploadToken: true,
    }),
  },
  { name: "200, a user without a uid", answer: json(200, { sessionToken: "t", user: {} }) },
  { name: "200, a user that is a text", answer: json(200, { sessionToken: "t", user: "u" }) },
  { name: "200, no body", answer: answer(200, "") },
  { name: "200, white space", answer: text(200, " \r\n\t ") },
  { name: "200, not JSON", answer: text(200, "{oops") },
  { name: "200, a page", answer: answer(200, "<html><body>hi</body></html>", ["content-type: text/html"]) },
  {
    name: "200, JSON after a byte order mark",
    answer: answer(200, Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.from(JSON.stringify(ANY))])),
  },
  { name: "200, JSON in white space", answer: text(200, ` \n${JSON.stringify(ANY)}\n `) },
  { name: "200, other letters", answer: json(200, { ...ANY, name: "ネコ \u{1f600} é", user: { uid: "u-ネコ" } }) },
  {
    name: "200, numbers",
    answer: text(
      200,
      '{"id":7.0,"name":1e3,"big":12345678901234567890,"small":1.5e-7,"neg":-12,"user":{"uid":"u"},"sessionToken":"t","uploadToken":"u"}',
    ),
  },
  {
    name: "200, a key twice",
    answer: text(200, '{"name":"first","id":1,"name":"second","user":{"uid":"a","uid":"b"},"sessionToken":"t"}'),
  },
  { name: "200, gzip", answer: answer(200, gz, ["content-type: application/json", "content-encoding: gzip"]) },
  {
    name: "200, in pieces",
    answer: answer(200, chunked([JSON.stringify(ANY).slice(0, 10), JSON.stringify(ANY).slice(10)]), [
      "content-type: application/json",
      "transfer-encoding: chunked",
    ]),
  },
  { name: "204", answer: noBody(204) },
  { name: "204 with headers of a body", answer: answer(204, null, ["content-type: application/json"]) },
  { name: "205", answer: answer(205, "") },
  { name: "301 without a place", answer: text(301, "moved") },
  { name: "400, an error", answer: error(400, "bad", "Bad thing") },
  { name: "400, a number for a code", answer: json(400, { error: { code: 42, message: "m" } }) },
  { name: "400, no code", answer: json(400, { error: { message: "only a message" } }) },
  { name: "400, a code that is null", answer: json(400, { error: { code: null, message: "m" } }) },
  { name: "400, a code that is a list", answer: json(400, { error: { code: [1, null, "a"], message: "m" } }) },
  { name: "400, a code that is an object", answer: json(400, { error: { code: {}, message: "" } }) },
  { name: "400, a code that is false", answer: json(400, { error: { code: false, message: "m" } }) },
  { name: "400, a message that is a number", answer: json(400, { error: { code: "x", message: 5 } }) },
  { name: "400, an error that is a text", answer: json(400, { error: "text" }) },
  { name: "400, an error that is null", answer: json(400, { error: null }) },
  { name: "400, a list", answer: json(400, []) },
  { name: "400, null", answer: json(400, null) },
  { name: "400, more fields", answer: json(400, { error: { code: "bad", message: "Bad ネコ", detail: 1 }, other: 2 }) },
  { name: "400, no body", answer: answer(400, "") },
  { name: "401, an error", answer: error(401, "unauthorized", "Not logged in") },
  { name: "401, another code", answer: error(401, "banned", "This account is banned") },
  { name: "401, a text", answer: text(401, "Unauthorized") },
  { name: "401, no body", answer: answer(401, "") },
  { name: "403", answer: error(403, "not_admin", "Admins only") },
  { name: "404, an error", answer: error(404, "not_found", "Not found") },
  { name: "404, a text", answer: text(404, "404 page not found\n") },
  { name: "409", answer: error(409, "email_taken", "An account with this email exists") },
  { name: "413", answer: error(413, "too_large", "The logs are larger than 32 MB.") },
  {
    name: "422, axum's own",
    answer: text(
      422,
      "Failed to deserialize the JSON body into the target type: missing field `email` at line 1 column 2",
    ),
  },
  {
    name: "429 with a wait",
    answer: error(429, "rate_limited", "Too many requests. Try again in 17 s.", ["retry-after: 17"]),
  },
  { name: "429, a wait in spaces", answer: error(429, "rate_limited", "Slow down", ["retry-after:    17  "]) },
  { name: "429, a fraction", answer: error(429, "rate_limited", "Slow down", ["Retry-After: 1.5"]) },
  { name: "429, zero", answer: error(429, "rate_limited", "Slow down", ["retry-after: 0"]) },
  { name: "429, negative", answer: error(429, "rate_limited", "Slow down", ["retry-after: -1"]) },
  { name: "429, words", answer: error(429, "rate_limited", "Slow down", ["retry-after: soon"]) },
  { name: "429, empty", answer: error(429, "rate_limited", "Slow down", ["retry-after:"]) },
  {
    name: "429, a date",
    answer: error(429, "rate_limited", "Slow down", ["retry-after: Wed, 21 Oct 2026 07:28:00 GMT"]),
  },
  { name: "429, hex", answer: error(429, "rate_limited", "Slow down", ["retry-after: 0x10"]) },
  { name: "429, an exponent", answer: error(429, "rate_limited", "Slow down", ["retry-after: 1e1"]) },
  { name: "429, forever", answer: error(429, "rate_limited", "Slow down", ["retry-after: Infinity"]) },
  { name: "429, two waits", answer: error(429, "rate_limited", "Slow down", ["retry-after: 3", "retry-after: 4"]) },
  { name: "429, a wait and a text", answer: text(429, "Too Many Requests", ["retry-after: 30"]) },
  { name: "429 without a wait", answer: error(429, "rate_limited", "Slow down") },
  { name: "500, an error", answer: error(500, "internal", "Something broke") },
  { name: "500, a short text", answer: text(500, "  Internal Server Error \n") },
  { name: "500, 299 letters", answer: text(500, long(299)) },
  { name: "500, 300 letters", answer: text(500, long(300)) },
  { name: "500, 299 letters and spaces", answer: text(500, `${long(298)}  `) },
  { name: "500, 150 letters of two units each", answer: text(500, "\u{1f600}".repeat(150)) },
  { name: "500, 149 letters of two units each", answer: text(500, "\u{1f600}".repeat(149)) },
  { name: "500, white space", answer: text(500, "  \n ") },
  { name: "500, bytes that are no text", answer: answer(500, Buffer.from([0x62, 0x61, 0x64, 0xff, 0xfe, 0x21])) },
  { name: "502, a page", answer: answer(502, `<html>${long(400)}</html>`, ["content-type: text/html"]) },
  { name: "503", answer: error(503, "mm_unavailable", "The matchmaking server is not answering. Try again later.") },
  { name: "503 with a wait", answer: error(503, "mm_unavailable", "Later", ["retry-after: 5"]) },
];

/** The calls each of `responses` is read by. */
const READERS: { method: string; target?: "client"; args: unknown[] }[] = [
  { method: "me", args: [UID] },
  { method: "launcherSettings", args: [] },
  { method: "signUp", args: [{ email: "e", password: "p", displayName: "d" }] },
  { method: "login", args: ["e", "p"] },
  { method: "logout", args: [UID] },
  { method: "resendVerification", args: [UID] },
  { method: "dismissCooldownNotice", args: [UID] },
  { method: "cooldownNotice", args: [UID] },
  { method: "twitchStreams", args: [UID] },
  { method: "opponents", args: [UID, "q"] },
  { method: "searchStatus", args: [UID] },
  { method: "setRoomName", args: [UID, "pplus", "n"] },
  { method: "adminPlayers", args: [UID] },
  { method: "adminRenameRoom", args: [UID, "KFQB", null] },
  { method: "latestChangelog", args: [] },
  { method: "recentRulesets", args: [UID] },
  { method: "setRulesetHidden", args: [UID, "C", true] },
  { method: "rememberedRuleset", args: [UID] },
  { method: "setRememberedRuleset", args: [UID, "C"] },
  { method: "sdListing", args: [UID, "root"] },
  { method: "uploadRoomSave", args: [UID, "key", bytes("00")] },
  { method: "sendBugReport", args: [UID, { description: "d" }, { $logs: "00" }] },
  { method: "userJson", target: "client", args: ["tok-1"] },
  { method: "cooldownNotice", target: "client", args: ["tok-1"] },
  { method: "uploadBugReportLogs", target: "client", args: [7, "up-7", bytes("00")] },
];

const loop = (n: number) => Array.from({ length: n }, () => redirect(302, "/again"));

/** Requests that get no answer, or are sent somewhere else. */
const failures: Case[] = [
  { name: "a port nothing listens on", method: "me", args: [UID], baseUrl: "http://127.0.0.1:<closed>" },
  {
    name: "a port nothing listens on, without a session",
    method: "requestPasswordReset",
    args: ["a@b.c"],
    baseUrl: "http://127.0.0.1:<closed>",
  },
  {
    name: "a port nothing listens on, logging out",
    method: "logout",
    args: [UID],
    baseUrl: "http://127.0.0.1:<closed>",
  },
  {
    name: "a port nothing listens on, a bug report",
    method: "sendBugReport",
    args: [UID, { description: "d" }, { $logs: "00" }],
    baseUrl: "http://127.0.0.1:<closed>",
  },
  { name: "the connection closed without an answer", method: "me", args: [UID], answers: [{ raw: "", then: "end" }] },
  {
    name: "the connection closed in the headers",
    method: "me",
    args: [UID],
    answers: [{ raw: "HTTP/1.1 200 OK\r\ncontent-type: appl", then: "end" }],
  },
  { name: "not HTTP", method: "me", args: [UID], answers: [{ raw: "hello there\r\n\r\n", then: "end" }] },
  {
    name: "the body cut short",
    method: "me",
    args: [UID],
    answers: [{ raw: 'HTTP/1.1 200 OK\r\ncontent-length: 50\r\n\r\n{"uid":', then: "end" }],
  },
  {
    name: "the body cut short, bytes asked for",
    method: "sdListing",
    args: [UID, "root"],
    answers: [{ raw: "HTTP/1.1 200 OK\r\ncontent-length: 50\r\n\r\nabc", then: "end" }],
  },
  {
    name: "an error's body cut short",
    method: "me",
    args: [UID],
    answers: [{ raw: 'HTTP/1.1 401 Unauthorized\r\ncontent-length: 50\r\n\r\n{"error":', then: "end" }],
  },
  {
    name: "pieces cut short",
    method: "me",
    args: [UID],
    answers: [{ raw: 'HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n5\r\n{"uid', then: "end" }],
  },
  {
    name: "a body until the connection closes",
    method: "me",
    args: [UID],
    answers: [{ raw: 'HTTP/1.1 200 OK\r\n\r\n{"uid":"u"}', then: "end" }],
  },
  {
    name: "the bug report's zip gets no answer",
    method: "sendBugReport",
    args: [null, { description: "d" }, { $logs: "00" }],
    answers: [json(201, { id: 3, uploadToken: "u" }), { raw: "", then: "end" }],
  },
  { name: "no base URL", method: "launcherSettings", args: [], baseUrl: "" },
  { name: "a base URL that is none", method: "launcherSettings", args: [], baseUrl: "not a url" },
  { name: "a base URL of another scheme", method: "launcherSettings", args: [], baseUrl: "ftp://127.0.0.1" },
  {
    name: "a base URL with a name and password",
    method: "launcherSettings",
    args: [],
    baseUrl: "http://user:pass@127.0.0.1:<port>",
    answers: [json(200, {})],
  },
  {
    name: "a token with a line break inside",
    target: "client",
    method: "me",
    args: ["tok\nen"],
    answers: [json(200, me)],
  },
  {
    name: "a token with a line break at its end",
    target: "client",
    method: "me",
    args: ["token \r\n"],
    answers: [json(200, me)],
  },
  { name: "a token with a zero byte", target: "client", method: "me", args: ["tok\u0000en"], answers: [json(200, me)] },
  {
    name: "a token with a tab and a control character",
    target: "client",
    method: "me",
    args: ["tok\ten\u0001"],
    answers: [json(200, me)],
  },
  {
    name: "a token with a letter of one byte",
    target: "client",
    method: "me",
    args: ["tokén"],
    answers: [json(200, me)],
  },
  {
    name: "a token with a letter of more",
    target: "client",
    method: "me",
    args: ["tokネコ"],
    answers: [json(200, me)],
  },
  {
    name: "an empty token",
    target: "client",
    method: "me",
    args: [""],
    answers: [error(401, "unauthorized", "Not logged in")],
  },
  {
    name: "an upload token with a line break inside",
    target: "client",
    method: "uploadBugReportLogs",
    args: [7, "up\r\nx: y", bytes("00")],
    answers: [noBody(204)],
  },
  { name: "302 on a GET", method: "me", args: [UID], answers: [redirect(302, "/elsewhere?x=1"), json(200, me)] },
  {
    name: "301 on a POST",
    method: "login",
    args: ["e", "p"],
    answers: [redirect(301, "/v2/login"), json(200, { sessionToken: "t", user: me })],
  },
  {
    name: "302 on a POST",
    method: "login",
    args: ["e", "p"],
    answers: [redirect(302, "http://127.0.0.1:<port>/v2/login"), json(200, { sessionToken: "t", user: me })],
  },
  {
    name: "303 on a PUT",
    method: "updateProfile",
    args: [UID, { mains: [] }],
    answers: [redirect(303, "/v2/profile"), json(200, profile)],
  },
  {
    name: "302 on a PUT",
    method: "updateProfile",
    args: [UID, { mains: [] }],
    answers: [redirect(302, "/v2/profile"), json(200, profile)],
  },
  {
    name: "301 on a DELETE",
    method: "twitchDisconnect",
    args: [UID],
    answers: [redirect(301, "/v2/twitch"), noBody(204)],
  },
  {
    name: "307 on a PUT",
    method: "updateProfile",
    args: [UID, { mains: ["fox"] }],
    answers: [redirect(307, "/v2/profile"), json(200, profile)],
  },
  {
    name: "308 on a POST without a body",
    method: "resendVerification",
    args: [UID],
    answers: [redirect(308, "/v2/resend"), noBody(204)],
  },
  {
    name: "307 on an upload",
    method: "uploadRoomSave",
    args: [UID, "key", bytes("00ff10")],
    answers: [redirect(307, "/v2/save"), noBody(204)],
  },
  {
    name: "302 on an upload",
    method: "uploadRoomSave",
    args: [UID, "key", bytes("00ff10")],
    answers: [redirect(302, "/v2/save"), noBody(204)],
  },
  {
    name: "303 on an upload",
    method: "uploadRoomSave",
    args: [UID, "key", bytes("00ff10")],
    answers: [redirect(303, "/v2/save"), noBody(204)],
  },
  {
    name: "308 on an upload of nothing",
    method: "uploadRoomSave",
    args: [UID, "key", bytes("")],
    answers: [redirect(308, "/v2/save"), noBody(204)],
  },
  {
    name: "307 on a bug report's zip",
    method: "sendBugReport",
    args: [null, { description: "d" }, { $logs: "00" }],
    answers: [json(201, { id: 3, uploadToken: "u" }), redirect(307, "/v2/logs"), noBody(204)],
  },
  {
    name: "302 on a GET for bytes",
    method: "roomSave",
    args: [UID, "key"],
    answers: [redirect(302, "/v2/save"), answer(200, Buffer.from("00ff10", "hex"))],
  },
  {
    name: "307 to another server",
    method: "updateProfile",
    args: [UID, { mains: ["fox"] }],
    answers: [redirect(307, "http://127.0.0.1:<portB>/v2/profile")],
    answersB: [json(200, profile)],
  },
  {
    name: "302 to another server",
    method: "me",
    args: [UID],
    answers: [redirect(302, "http://127.0.0.1:<portB>/v2/me")],
    answersB: [json(200, me)],
  },
  {
    name: "302 to the same server with a name and password",
    method: "me",
    args: [UID],
    answers: [redirect(302, "http://user:pass@127.0.0.1:<port>/v2/me"), json(200, me)],
  },
  {
    name: "302 to a port nothing listens on",
    method: "me",
    args: [UID],
    answers: [redirect(302, "http://127.0.0.1:<closed>/v2/me")],
  },
  { name: "302 to another scheme", method: "me", args: [UID], answers: [redirect(302, "ftp://127.0.0.1/v2/me")] },
  { name: "302 to nowhere", method: "me", args: [UID], answers: [redirect(302, "http://")] },
  { name: "302 without a place", method: "me", args: [UID], answers: [answer(302, "")] },
  { name: "302 with a body and no place", method: "me", args: [UID], answers: [error(302, "moved", "Moved")] },
  { name: "20 redirects", method: "me", args: [UID], answers: [...loop(20), json(200, me)] },
  { name: "21 redirects", method: "me", args: [UID], answers: [...loop(21), json(200, me)] },
  { name: "no answer in 15 s", method: "me", args: [UID], answers: [{ raw: "", then: "stall" }], slow: true },
  {
    name: "headers and no body in 15 s",
    method: "me",
    args: [UID],
    answers: [{ raw: 'HTTP/1.1 200 OK\r\ncontent-length: 50\r\n\r\n{"uid":', then: "stall" }],
    slow: true,
  },
  {
    name: "an error's headers and no body in 15 s",
    method: "me",
    args: [UID],
    answers: [{ raw: "HTTP/1.1 401 Unauthorized\r\ncontent-length: 50\r\n\r\n", then: "stall" }],
    slow: true,
  },
  {
    name: "no answer to a logout in 15 s",
    method: "logout",
    args: [UID],
    answers: [{ raw: "", then: "stall" }],
    slow: true,
  },
];

type Recorded = { to?: "b"; line: string; headers: string[]; body?: string; bodyHex?: string };

class RawServer {
  readonly requests: Recorded[] = [];
  private readonly sockets = new Set<net.Socket>();
  private readonly server: net.Server;
  port = 0;

  constructor(
    private readonly answers: Answer[],
    private readonly fill: (s: string) => string,
    private readonly to?: "b",
    private readonly log?: Recorded[],
  ) {
    this.server = net.createServer((socket) => {
      this.sockets.add(socket);
      let buf = Buffer.alloc(0);
      socket.on("error", () => undefined);
      socket.on("data", (data: Buffer) => {
        buf = Buffer.concat([buf, data]);
        for (;;) {
          const end = buf.indexOf("\r\n\r\n");
          if (end < 0) {
            return;
          }
          const [line, ...headers] = buf.subarray(0, end).toString("latin1").split("\r\n");
          const length = Number(headers.find((h) => /^content-length:/i.test(h))?.split(":")[1] ?? 0);
          if (buf.length < end + 4 + length) {
            return;
          }
          const body = buf.subarray(end + 4, end + 4 + length);
          buf = buf.subarray(end + 4 + length);
          const isJson = headers.some((h) => /^content-type: application\/json$/i.test(h));
          const rec: Recorded = { ...(this.to ? { to: this.to } : {}), line, headers };
          if (body.length > 0 && isJson) {
            rec.body = body.toString("utf8");
          } else if (body.length > 0) {
            rec.bodyHex = body.toString("hex");
          }
          (this.log ?? this.requests).push(rec);
          const next = this.answers.shift() ?? error(404, "not_found", "Not found");
          const bytes = Buffer.from(this.fill(next.raw), "latin1");
          if (next.then === "end") {
            socket.end(bytes);
            return;
          }
          if (bytes.length > 0) {
            socket.write(bytes);
          }
          if (next.then === "stall") {
            return;
          }
        }
      });
    });
  }

  listen(): Promise<void> {
    return new Promise((resolve) =>
      this.server.listen(0, "127.0.0.1", () => {
        this.port = (this.server.address() as net.AddressInfo).port;
        resolve();
      }),
    );
  }

  close(): void {
    for (const socket of this.sockets) {
      socket.destroy();
    }
    this.server.close();
  }
}

async function closedPort(): Promise<number> {
  const server = net.createServer();
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as net.AddressInfo).port;
  await new Promise((resolve) => server.close(resolve));
  return port;
}

function realArg(arg: any): unknown {
  if (arg && typeof arg === "object" && !Array.isArray(arg)) {
    if (arg.$undefined) {
      return undefined;
    }
    if (typeof arg.$bytes === "string") {
      return new Uint8Array(Buffer.from(arg.$bytes, "hex"));
    }
    if (typeof arg.$logs === "string") {
      return async () => new Uint8Array(Buffer.from(arg.$logs, "hex"));
    }
    if (typeof arg.$logsError === "string") {
      return async () => {
        throw new Error(arg.$logsError);
      };
    }
    return Object.fromEntries(Object.entries(arg).map(([k, v]) => [k, realArg(v)]));
  }
  return arg;
}

// On this PC a connection to 127.0.0.1 is at times not made within the 250 ms Node gives it (`connect ETIMEDOUT`,
// many in a row while the computer is busy), which no case is about: such a case is run again.
let gaveUp = false;
const realFetch = globalThis.fetch;
(globalThis as any).fetch = async (...a: any[]) => {
  try {
    return await (realFetch as any)(...a);
  } catch (e: any) {
    if (e?.cause?.code === "ETIMEDOUT") {
      gaveUp = true;
    }
    throw e;
  }
};
const dir = mkdtempSync(path.join(os.tmpdir(), "golden-accounts-"));
let files = 0;

async function runOnce(c: Case, closed: number) {
  const requests: Recorded[] = [];
  const ports = { a: 0, b: 0 };
  const fill = (s: string) =>
    s
      .replace(/<port>/g, String(ports.a))
      .replace(/<portB>/g, String(ports.b))
      .replace(/<closed>/g, String(closed));
  const mark = (s: string) =>
    s
      .replace(new RegExp(`:${ports.a}\\b`, "g"), ":<port>")
      .replace(new RegExp(`:${ports.b || "<portB>"}\\b`, "g"), ":<portB>")
      .replace(new RegExp(`:${closed}\\b`, "g"), ":<closed>");
  const a = new RawServer([...(c.answers ?? [])], fill, undefined, requests);
  const b = c.answersB ? new RawServer([...c.answersB], fill, "b", requests) : null;
  await a.listen();
  await b?.listen();
  ports.a = a.port;
  ports.b = b?.port ?? 0;
  const began = Date.now();
  gaveUp = false;
  const file = path.join(dir, `${files++}.json`);
  const seed = JSON.stringify({ version: 1, sessions: SEED }, null, 2);
  writeFileSync(file, seed);
  const client = new AccountsHttpClient(fill(c.baseUrl ?? "http://127.0.0.1:<port>"), USER_AGENT);
  const store = new SessionStore(file, null);
  const manager = new AccountsManager(client, store);
  const target: any = c.target === "client" ? client : manager;
  const out: Record<string, unknown> = {};
  try {
    out.result = encode(await target[c.method](...c.args.map(realArg)));
  } catch (e: any) {
    out.threw = {
      name: e?.name,
      message: typeof e?.message === "string" ? mark(e.message) : String(e),
      ...(e?.code !== undefined ? { code: e.code } : {}),
      ...(e?.status !== undefined ? { status: e.status } : {}),
      ...(e?.retryAfter !== undefined ? { retryAfter: e.retryAfter } : {}),
    };
  }
  a.close();
  b?.close();
  if (Date.now() - began > 2000 && !c.slow) {
    // (a connection that was never made and that the call does not tell of: a logout)
    gaveUp = true;
  }
  const after = readFileSync(file, "utf8");
  rmSync(file);
  return {
    requests: requests.map((r) => ({ ...r, line: mark(r.line), headers: r.headers.map(mark) })),
    ...JSON.parse(mark(JSON.stringify(out))),
    ...(after !== seed ? { sessionsAfter: after } : {}),
  };
}

async function run(c: Case, closed: number) {
  for (let tries = 1; ; tries++) {
    const out = await runOnce(c, closed);
    if (!gaveUp || c.slow) {
      return out;
    }
    if (tries === 60) {
      throw new Error(`${c.name} (${c.method}): no connection to 127.0.0.1 in ${tries} tries`);
    }
    process.stderr.write(`${c.name} (${c.method}): again\n`);
    await new Promise((resolve) => setTimeout(resolve, 3000));
  }
}

async function main() {
  const closed = await closedPort();
  const outCalls = [];
  for (const c of calls) {
    outCalls.push({ ...c, ...(await run(c, closed)) });
  }
  const outResponses = [];
  for (const r of responses) {
    const read = [];
    for (const reader of READERS) {
      const got = await run({ name: r.name, ...reader, answers: [r.answer, r.answer] }, closed);
      // (the requests are the calls' above)
      const { requests, ...rest } = got;
      read.push({
        method: reader.method,
        ...(reader.target ? { target: reader.target } : {}),
        asked: requests.length,
        ...rest,
      });
    }
    outResponses.push({ name: r.name, answer: r.answer, read });
  }
  const outFailures = [];
  for (const c of failures.filter((f) => !f.slow)) {
    outFailures.push({ ...c, ...(await run(c, closed)) });
  }
  const slow = failures.filter((f) => f.slow);
  const started = Date.now();
  const slowOut = await Promise.all(slow.map((c) => run(c, closed)));
  const waited = Math.round((Date.now() - started) / 1000);
  slow.forEach((c, i) => outFailures.push({ ...c, ...slowOut[i], waited }));
  rmSync(dir, { recursive: true, force: true });
  process.stdout.write(
    `${JSON.stringify(
      {
        uid: UID,
        other: OTHER,
        userAgent: USER_AGENT,
        seed: SEED,
        calls: outCalls,
        readers: READERS,
        responses: outResponses,
        failures: outFailures,
      },
      null,
      1,
    )}\n`,
  );
  process.exit(0);
}

void main();
