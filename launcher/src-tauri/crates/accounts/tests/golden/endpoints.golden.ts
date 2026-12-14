/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires */
/**
 * The accounts endpoints as the page calls them: setup.ts itself (`setupAccountsIpc`) with Electron
 * and electron-log stood in for, against a plain TCP server on this computer that answers each
 * request with the step's next answer. Each group sets the accounts up once (its environment, its
 * platform, its sessions.json) and calls the channels in turn with the payloads the page sends (a
 * field that is undefined is absent, as the bridge sends it). Written out per step: the requests
 * (request line, authorization, content type, body), the answer as the page's bridge writes it
 * (src/tauri/codec.ts), the log's lines, and sessions.json when the step changed it.
 *
 * For crates/accounts (tests/endpoints.rs), which makes the same calls on `ppo_accounts::setup`.
 * The groups that store a session are macOS in test mode (Chromium's mock keychain), where the
 * tokens are kept as they are: there the stored bytes do not depend on a system's key.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/accounts/tests/golden/endpoints.golden.ts > src-tauri/crates/accounts/tests/golden/endpoints.json
 *
 * In the file: `<port>` is the server's port, `<userData>` the profile folder, `<version>` the
 * launcher's version.
 */
import fs from "fs";
import Module from "module";
import net from "net";
import path from "path";

import { encode } from "../../../../../src/tauri/codec";

// On this PC Node gives a connection to 127.0.0.1 up after 250 ms unless this is off.
net.setDefaultAutoSelectFamily(false);
// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });

const SCRATCH = process.env.PPO_ACCOUNTS_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\accounts";
fs.mkdirSync(SCRATCH, { recursive: true });

const logged: string[] = [];
const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) => logged.push(`${level} (${scope}): ${args.join(" ")}`);
  }
  return log;
};
const fakeLog = { ...logOf(""), scope: (name: string) => logOf(name) };

type Handler = (event: unknown, payload: unknown) => Promise<{ result: unknown }>;
const handlers = new Map<string, Handler>();
let userData = "";
let isPackaged = false;

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron-log") {
    return { __esModule: true, default: fakeLog };
  }
  if (request === "electron") {
    return {
      app: {
        get isPackaged() {
          return isPackaged;
        },
        getPath: (name: string) => {
          if (name !== "userData") {
            throw new Error(`no path ${name}`);
          }
          return userData;
        },
      },
      // (Used only by the groups that store nothing: a token it would encrypt is a failure of the golden.)
      safeStorage: {
        isEncryptionAvailable: () => true,
        encryptString: () => {
          throw new Error("the golden's safeStorage encrypts nothing");
        },
        decryptString: () => {
          throw new Error("the golden's safeStorage decrypts nothing");
        },
      },
      ipcMain: {
        handle: (name: string, handler: Handler) => handlers.set(name, handler),
        removeHandler: (name: string) => handlers.delete(name),
      },
      ipcRenderer: {},
    };
  }
  return originalLoad.call(this, request, ...rest);
};

const { readTestMode } = require("../../../../../src/common/test_mode");
const { appVersion } = require("../../../../../src/common/constants");
const { defaultRuleset } = require("../../../../../src/common/rulesets");
const setupAccountsIpc = require("../../../../../src/accounts/setup").default;

const UID = "0b6f2a5e-0000-4000-8000-000000000001";
const OTHER = "0b6f2a5e-0000-4000-8000-000000000002";
const ODD = "a b/c?d#e&f=g%h+i'j(k)*l!m~n.o_p-q\"r<s>t\\u|v^w`x{y}z@:;,$[]ñねこ😀";

type Answer = { status: number; body?: string; headers?: string[] };
type Step = { name: string; channel: string; payload: unknown; answers?: Answer[] };
type Group = {
  name: string;
  env: Record<string, string>;
  platform: "darwin" | "win32" | "linux";
  isPackaged: boolean;
  /** sessions.json's text at start (none: no file). */
  sessions?: string;
  steps: Step[];
};

const json = (status: number, body: unknown, headers: string[] = []): Answer => ({
  status,
  body: JSON.stringify(body),
  headers,
});
const noBody = (status = 204): Answer => ({ status });
const error = (status: number, code: string, message: string, headers: string[] = []) =>
  json(status, { error: { code, message } }, headers);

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
const page = { rows: [{ uid: UID, displayName: "alice", rating: 1500 }], next: "n1" };

const STORED = JSON.stringify(
  {
    version: 1,
    sessions: {
      [UID]: "plain:tok-1",
      [OTHER]: "enc:dGhlIGtleSBpcyBub3QgaGVyZQ==",
      weird: "secret",
      number: 5,
      empty: "plain:",
    },
  },
  null,
  2,
);

/** The channels with what the page sends, on an account that has a session. */
const everyChannel: Step[] = [
  { name: "serviceUrls", channel: "accounts_serviceUrls", payload: {} },
  { name: "hasSession", channel: "accounts_hasSession", payload: { uid: UID } },
  { name: "hasSession, a key it cannot decrypt", channel: "accounts_hasSession", payload: { uid: OTHER } },
  { name: "hasSession, an encoding it does not know", channel: "accounts_hasSession", payload: { uid: "weird" } },
  { name: "hasSession, a number", channel: "accounts_hasSession", payload: { uid: "number" } },
  { name: "hasSession, an empty token", channel: "accounts_hasSession", payload: { uid: "empty" } },
  { name: "hasSession, nobody", channel: "accounts_hasSession", payload: { uid: "nobody" } },
  { name: "hasSession without a uid", channel: "accounts_hasSession", payload: {} },
  { name: "me", channel: "accounts_me", payload: { uid: UID }, answers: [json(200, me)] },
  { name: "me, an empty token", channel: "accounts_me", payload: { uid: "empty" } },
  { name: "me, a number for the uid", channel: "accounts_me", payload: { uid: 5 } },
  { name: "me, null for the uid", channel: "accounts_me", payload: { uid: null } },
  { name: "resendVerification", channel: "accounts_resendVerification", payload: { uid: UID }, answers: [noBody()] },
  {
    name: "changeEmail",
    channel: "accounts_changeEmail",
    payload: { uid: UID, email: "new@example.test" },
    answers: [json(200, { ...me, email: "new@example.test", emailVerified: false })],
  },
  {
    name: "requestPasswordReset",
    channel: "accounts_requestPasswordReset",
    payload: { email: "a@b.c" },
    answers: [noBody(200)],
  },
  {
    name: "requestPasswordReset without an email",
    channel: "accounts_requestPasswordReset",
    payload: {},
    answers: [error(400, "bad_request", "An email is needed")],
  },
  {
    name: "initNetplay",
    channel: "accounts_initNetplay",
    payload: { uid: UID, codeStart: "ALIC" },
    answers: [json(200, me)],
  },
  { name: "rename", channel: "accounts_rename", payload: { uid: UID, displayName: "ねこ" }, answers: [json(200, me)] },
  {
    name: "publicUser",
    channel: "accounts_publicUser",
    payload: { uid: ODD },
    answers: [json(200, { uid: ODD, displayName: "x", rank: null })],
  },
  {
    name: "publicUser of a game",
    channel: "accounts_publicUser",
    payload: { game: "rex-0.5", uid: OTHER },
    answers: [json(200, { uid: OTHER })],
  },
  { name: "profile", channel: "accounts_profile", payload: { id: "ALIC#1" }, answers: [json(200, profile)] },
  {
    name: "profile of a game",
    channel: "accounts_profile",
    payload: { game: "", id: UID },
    answers: [json(200, profile)],
  },
  {
    name: "updateProfile",
    channel: "accounts_updateProfile",
    payload: { uid: UID, update: { showMain: true, mains: ["mario", "luigi"], country: null, more: { a: 1 } } },
    answers: [json(200, profile)],
  },
  {
    name: "cooldownNotice, none",
    channel: "accounts_cooldownNotice",
    payload: { uid: UID },
    answers: [json(200, { notice: null })],
  },
  {
    name: "cooldownNotice, no field",
    channel: "accounts_cooldownNotice",
    payload: { uid: UID },
    answers: [json(200, {})],
  },
  {
    name: "cooldownNotice",
    channel: "accounts_cooldownNotice",
    payload: { uid: UID },
    answers: [json(200, { notice: { until: "2026-12-14T10:00:00Z", reason: "quit" } })],
  },
  {
    name: "dismissCooldownNotice",
    channel: "accounts_dismissCooldownNotice",
    payload: { uid: UID },
    answers: [noBody()],
  },
  {
    name: "dismissCooldownNotice, a body",
    channel: "accounts_dismissCooldownNotice",
    payload: { uid: UID },
    answers: [json(200, { ok: true })],
  },
  {
    name: "twitchLink",
    channel: "accounts_twitchLink",
    payload: { uid: UID },
    answers: [json(200, { linked: true, login: "alice" })],
  },
  {
    name: "twitchConnect",
    channel: "accounts_twitchConnect",
    payload: { uid: UID },
    answers: [json(200, { url: "https://id.twitch.tv/x" })],
  },
  { name: "twitchDisconnect", channel: "accounts_twitchDisconnect", payload: { uid: UID }, answers: [noBody()] },
  {
    name: "twitchStreams",
    channel: "accounts_twitchStreams",
    payload: { uid: UID },
    answers: [json(200, { streams: [{ uid: OTHER, login: "bob", title: "t" }] })],
  },
  {
    name: "twitchStreams, no list",
    channel: "accounts_twitchStreams",
    payload: { uid: UID },
    answers: [json(200, {})],
  },
  {
    name: "launcherSettings",
    channel: "accounts_launcherSettings",
    payload: {},
    answers: [json(200, { tournamentsUrl: null, minVersion: "0.2.0" })],
  },
  {
    name: "leaderboard",
    channel: "accounts_leaderboard",
    payload: { game: "rex-0.5", q: ODD, after: "c 1", limit: 50 },
    answers: [json(200, page)],
  },
  { name: "leaderboard, nothing", channel: "accounts_leaderboard", payload: {}, answers: [json(200, page)] },
  {
    name: "leaderboard, other fields",
    channel: "accounts_leaderboard",
    payload: { limit: 0, q: "", extra: "x" },
    answers: [json(200, page)],
  },
  {
    name: "opponents",
    channel: "accounts_opponents",
    payload: { q: "bo b", uid: UID },
    answers: [json(200, { players: [{ uid: OTHER, displayName: "bob" }] })],
  },
  {
    name: "friendsLeaderboard",
    channel: "accounts_friendsLeaderboard",
    payload: { uid: UID },
    answers: [json(200, page)],
  },
  {
    name: "friendsLeaderboard of a game",
    channel: "accounts_friendsLeaderboard",
    payload: { uid: UID, game: "pplus" },
    answers: [json(200, page)],
  },
  {
    name: "matchHistory",
    channel: "accounts_matchHistory",
    payload: { opponent: OTHER, before: "2026-12-01", limit: 20, mode: "ranked", uid: UID },
    answers: [json(200, { matches: [], next: null })],
  },
  {
    name: "matchHistory, a mode only",
    channel: "accounts_matchHistory",
    payload: { uid: UID, mode: "all" },
    answers: [json(200, { matches: [], next: null })],
  },
  {
    name: "rooms",
    channel: "accounts_rooms",
    payload: { uid: UID },
    answers: [json(200, { rooms: [], yourRoom: null })],
  },
  {
    name: "rooms, 503",
    channel: "accounts_rooms",
    payload: { uid: UID },
    answers: [error(503, "mm_unavailable", "The matchmaking server is not answering. Try again later.")],
  },
  {
    name: "startSearch",
    channel: "accounts_startSearch",
    payload: { games: ["pplus", "rex-0.5"], mode: "ranked", uid: UID },
    answers: [noBody()],
  },
  {
    name: "startSearch, 429",
    channel: "accounts_startSearch",
    payload: { uid: UID, mode: "unranked", games: [] },
    answers: [error(429, "rate_limited", "Slow down", ["retry-after: 17"])],
  },
  { name: "cancelSearch", channel: "accounts_cancelSearch", payload: { uid: UID }, answers: [noBody()] },
  {
    name: "searchStatus, searching",
    channel: "accounts_searchStatus",
    payload: { uid: UID },
    answers: [json(200, { state: "searching" })],
  },
  {
    name: "searchStatus, found",
    channel: "accounts_searchStatus",
    payload: { uid: UID },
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
    name: "searchStatus, none",
    channel: "accounts_searchStatus",
    payload: { uid: UID },
    answers: [json(200, { state: "none" })],
  },
  {
    name: "setRoomName",
    channel: "accounts_setRoomName",
    payload: { name: "friendlies", kind: "pplus", uid: UID },
    answers: [json(200, { kind: "pplus", name: "friendlies" })],
  },
  {
    name: "setRoomName, none",
    channel: "accounts_setRoomName",
    payload: { uid: UID, kind: "mods", name: null },
    answers: [json(200, { kind: "mods", name: null })],
  },
  {
    name: "setRoomName, no name in the payload",
    channel: "accounts_setRoomName",
    payload: { uid: UID, kind: "mods" },
    answers: [json(200, { kind: "mods" })],
  },
  {
    name: "adminPlayers",
    channel: "accounts_adminPlayers",
    payload: { uid: UID },
    answers: [json(200, { players: [] })],
  },
  {
    name: "adminPlayers, a search",
    channel: "accounts_adminPlayers",
    payload: { q: "b", uid: UID },
    answers: [json(200, { players: [adminUser] })],
  },
  {
    name: "adminUser",
    channel: "accounts_adminUser",
    payload: { uid: UID, target: OTHER },
    answers: [json(200, adminUser)],
  },
  {
    name: "adminSetMuted",
    channel: "accounts_adminSetMuted",
    payload: { muted: true, target: OTHER, uid: UID },
    answers: [json(200, { ...adminUser, muted: true })],
  },
  {
    name: "adminSetBanned",
    channel: "accounts_adminSetBanned",
    payload: { uid: UID, target: ODD, banned: false },
    answers: [json(200, adminUser)],
  },
  {
    name: "adminUpdateUser",
    channel: "accounts_adminUpdateUser",
    payload: { uid: UID, target: OTHER, update: { socialsLocked: true, displayName: "bobby" } },
    answers: [json(200, adminUser)],
  },
  {
    name: "adminCodeOwner",
    channel: "accounts_adminCodeOwner",
    payload: { uid: UID, code: "BOB#2" },
    answers: [json(200, { uid: OTHER, displayName: "bob" })],
  },
  {
    name: "adminRenameRoom",
    channel: "accounts_adminRenameRoom",
    payload: { uid: UID, code: "ABCD", name: "a room" },
    answers: [json(200, { kind: "pplus", name: "a room" })],
  },
  {
    name: "adminRenameRoom, not an admin",
    channel: "accounts_adminRenameRoom",
    payload: { uid: UID, code: "ABCD", name: null },
    answers: [error(403, "forbidden", "Admins only")],
  },
  { name: "ruleset", channel: "accounts_ruleset", payload: { code: "BCDFGH" }, answers: [json(200, view)] },
  {
    name: "ruleset, none",
    channel: "accounts_ruleset",
    payload: { code: ODD },
    answers: [error(404, "not_found", "Not found")],
  },
  {
    name: "latestChangelog",
    channel: "accounts_latestChangelog",
    payload: {},
    answers: [json(200, { changelog: { id: 3, version: "0.2.44", title: "t" } })],
  },
  {
    name: "latestChangelog, none",
    channel: "accounts_latestChangelog",
    payload: {},
    answers: [json(200, {})],
  },
  {
    name: "changelogs",
    channel: "accounts_changelogs",
    payload: { emissary: 1, after: "a", before: "b", limit: 5 },
    answers: [json(200, { changelogs: [], next: null })],
  },
  { name: "changelogs, nothing", channel: "accounts_changelogs", payload: {}, answers: [json(200, {})] },
  {
    name: "browseRulesets",
    channel: "accounts_browseRulesets",
    payload: { after: "x", limit: 10, game: "pplus", q: "stamina ねこ" },
    answers: [json(200, { rulesets: [view], next: null })],
  },
  {
    name: "myRulesets",
    channel: "accounts_myRulesets",
    payload: { uid: UID },
    answers: [json(200, { published: [view], drafts: [draft] })],
  },
  {
    name: "recentRulesets",
    channel: "accounts_recentRulesets",
    payload: { uid: UID },
    answers: [json(200, { rulesets: [{ ...view, usedAt: "u" }] })],
  },
  {
    name: "publishRuleset, a ruleset",
    channel: "accounts_publishRuleset",
    payload: { uid: UID, req: { ruleset: stamina, basedOn: null } },
    answers: [json(200, view)],
  },
  {
    name: "publishRuleset, a draft",
    channel: "accounts_publishRuleset",
    payload: { req: { draftId: "d1" }, uid: UID },
    answers: [json(200, view)],
  },
  {
    name: "setRulesetHidden",
    channel: "accounts_setRulesetHidden",
    payload: { uid: UID, code: "BCDFGH", hidden: true },
    answers: [noBody()],
  },
  {
    name: "createRulesetDraft",
    channel: "accounts_createRulesetDraft",
    payload: { uid: UID, req: { basedOn: "BCDFGH", ruleset } },
    answers: [json(200, draft)],
  },
  {
    name: "updateRulesetDraft",
    channel: "accounts_updateRulesetDraft",
    payload: { uid: UID, id: "d 1", req: { ruleset: stamina } },
    answers: [json(200, draft)],
  },
  {
    name: "deleteRulesetDraft",
    channel: "accounts_deleteRulesetDraft",
    payload: { uid: UID, id: "d1" },
    answers: [noBody()],
  },
  {
    name: "rememberedRuleset",
    channel: "accounts_rememberedRuleset",
    payload: { uid: UID },
    answers: [json(200, { ruleset: view })],
  },
  {
    name: "rememberedRuleset, none",
    channel: "accounts_rememberedRuleset",
    payload: { uid: UID },
    answers: [json(200, { ruleset: null })],
  },
  {
    name: "setRememberedRuleset",
    channel: "accounts_setRememberedRuleset",
    payload: { uid: UID, code: "BCDFGH" },
    answers: [json(200, { ruleset: view })],
  },
  {
    name: "setRememberedRuleset, none",
    channel: "accounts_setRememberedRuleset",
    payload: { uid: UID, code: null },
    answers: [json(200, { ruleset: null })],
  },
  {
    name: "an unreadable answer",
    channel: "accounts_me",
    payload: { uid: UID },
    answers: [{ status: 200, body: "<html>" }],
  },
  {
    name: "a session the server refuses is forgotten",
    channel: "accounts_twitchLink",
    payload: { uid: UID },
    answers: [error(401, "unauthorized", "Not logged in")],
  },
  { name: "then it has none", channel: "accounts_hasSession", payload: { uid: UID } },
  { name: "nor a call with it", channel: "accounts_rooms", payload: { uid: UID } },
  {
    name: "signUp",
    channel: "accounts_signUp",
    payload: { req: { password: "pass ねこ", email: "new@example.test", displayName: "new", extra: 1 } },
    answers: [json(201, { sessionToken: "tok-new", user: { ...me, uid: "uid-new" } })],
  },
  {
    name: "signUp refused",
    channel: "accounts_signUp",
    payload: { req: { email: "e" } },
    answers: [error(400, "bad_request", "A display name is needed")],
  },
  {
    name: "login",
    channel: "accounts_login",
    payload: { password: "päss", email: "alice@example.test" },
    answers: [json(200, { sessionToken: "tok-9", user: me })],
  },
  {
    name: "login refused",
    channel: "accounts_login",
    payload: { email: "a@b.c", password: "nope" },
    answers: [error(401, "bad_credentials", "Wrong email or password")],
  },
  { name: "the login's session is used", channel: "accounts_me", payload: { uid: UID }, answers: [json(200, me)] },
  { name: "logout", channel: "accounts_logout", payload: { uid: UID }, answers: [noBody()] },
  { name: "logout again", channel: "accounts_logout", payload: { uid: UID } },
  {
    name: "logout, the server refusing",
    channel: "accounts_logout",
    payload: { uid: "uid-new" },
    answers: [error(500, "internal", "Oops")],
  },
  { name: "logout without a uid", channel: "accounts_logout", payload: {} },
];

const groups: Group[] = [
  {
    name: "macOS in test mode: the tokens as they are",
    env: { PPO_ACCOUNTS_URL: "http://127.0.0.1:<port>" },
    platform: "darwin",
    isPackaged: false,
    sessions: STORED,
    steps: everyChannel,
  },
  {
    name: "no sessions file",
    env: { PPO_ACCOUNTS_URL: "http://127.0.0.1:<port>/" },
    platform: "darwin",
    isPackaged: true,
    sessions: undefined,
    steps: [
      { name: "serviceUrls", channel: "accounts_serviceUrls", payload: {} },
      { name: "hasSession", channel: "accounts_hasSession", payload: { uid: UID } },
      { name: "me", channel: "accounts_me", payload: { uid: UID } },
    ],
  },
  {
    name: "a sessions file that is no JSON",
    env: { PPO_ACCOUNTS_URL: "  http://127.0.0.1:<port>//  ", PPO_TEST_MODE: "1" },
    platform: "darwin",
    isPackaged: true,
    sessions: "{ not json",
    steps: [
      { name: "hasSession", channel: "accounts_hasSession", payload: { uid: UID } },
      {
        name: "login writes a new file",
        channel: "accounts_login",
        payload: { email: "a@b.c", password: "p" },
        answers: [json(200, { sessionToken: "tok-2", user: me })],
      },
    ],
  },
  {
    name: "a sessions file of another version",
    env: { PPO_ACCOUNTS_URL: "http://127.0.0.1:<port>" },
    platform: "darwin",
    isPackaged: false,
    sessions: JSON.stringify({ version: 2, sessions: { [UID]: "plain:tok-1" } }),
    steps: [{ name: "hasSession", channel: "accounts_hasSession", payload: { uid: UID } }],
  },
  {
    name: "Windows: plain tokens are read",
    env: { PPO_ACCOUNTS_URL: "http://127.0.0.1:<port>", PPO_WEBSITE_URL: " https://site.test/x/ " },
    platform: "win32",
    isPackaged: true,
    sessions: JSON.stringify({ version: 1, sessions: { [UID]: "plain:tok-1" } }, null, 2),
    steps: [
      { name: "serviceUrls", channel: "accounts_serviceUrls", payload: {} },
      { name: "hasSession", channel: "accounts_hasSession", payload: { uid: UID } },
      { name: "me", channel: "accounts_me", payload: { uid: UID }, answers: [json(200, me)] },
    ],
  },
  {
    name: "the default hosts",
    env: {},
    platform: "linux",
    isPackaged: true,
    steps: [{ name: "serviceUrls", channel: "accounts_serviceUrls", payload: {} }],
  },
  {
    name: "every host overridden",
    env: {
      PPO_ACCOUNTS_URL: "http://127.0.0.1:<port>",
      PPO_WEBSITE_URL: "https://w.test///",
      PPO_MM_HOST: " mm.test ",
      PPO_UPDATES_URL: "https://u.test/feed/",
    },
    platform: "linux",
    isPackaged: true,
    steps: [{ name: "serviceUrls", channel: "accounts_serviceUrls", payload: {} }],
  },
  {
    name: "empty and blank overrides",
    env: { PPO_ACCOUNTS_URL: "   ", PPO_WEBSITE_URL: "", PPO_MM_HOST: "\t", PPO_UPDATES_URL: "/" },
    platform: "win32",
    isPackaged: true,
    steps: [{ name: "serviceUrls", channel: "accounts_serviceUrls", payload: {} }],
  },
  {
    name: "a website without an accounts URL",
    env: { PPO_WEBSITE_URL: "http://site.test" },
    platform: "win32",
    isPackaged: true,
    steps: [{ name: "serviceUrls", channel: "accounts_serviceUrls", payload: {} }],
  },
];

/** The server: each request gets the step's next answer, a 404 when there is none. */
let queue: Answer[] = [];
let requests: Record<string, unknown>[] = [];

const REASONS: Record<number, string> = { 200: "OK", 201: "Created", 204: "No Content" };

/** An answer's bytes (the Rust test writes the same). */
function bytesOf(a: Answer): Buffer {
  const lines = [`HTTP/1.1 ${a.status} ${REASONS[a.status] ?? "Status"}`];
  if (a.body !== undefined) {
    lines.push("content-type: application/json");
  }
  lines.push(...(a.headers ?? []));
  if (a.status !== 204) {
    lines.push(`content-length: ${Buffer.byteLength(a.body ?? "", "utf8")}`);
  }
  return Buffer.concat([Buffer.from(`${lines.join("\r\n")}\r\n\r\n`, "latin1"), Buffer.from(a.body ?? "", "utf8")]);
}

const server = net.createServer((socket) => {
  let buf = Buffer.alloc(0);
  socket.on("error", () => {});
  socket.on("data", (chunk) => {
    buf = Buffer.concat([buf, chunk]);
    for (;;) {
      const end = buf.indexOf("\r\n\r\n");
      if (end < 0) {
        return;
      }
      const head = buf.subarray(0, end).toString("latin1").split("\r\n");
      const header = (name: string) =>
        head
          .slice(1)
          .find((h) => h.toLowerCase().startsWith(`${name}:`))
          ?.slice(name.length + 1)
          .trim();
      const length = Number(header("content-length") ?? 0);
      if (buf.length < end + 4 + length) {
        return;
      }
      const body = buf.subarray(end + 4, end + 4 + length).toString("utf8");
      buf = buf.subarray(end + 4 + length);
      const request: Record<string, unknown> = { line: head[0] };
      const authorization = header("authorization");
      if (authorization !== undefined) {
        request.authorization = authorization;
      }
      const contentType = header("content-type");
      if (contentType !== undefined) {
        request.contentType = contentType;
      }
      if (length > 0) {
        request.body = body;
      }
      request.userAgent = header("user-agent")?.replace(appVersion, "<version>");
      requests.push(request);
      socket.write(bytesOf(queue.shift() ?? error(404, "not_found", "Not found")));
    }
  });
});

async function main() {
  await new Promise<void>((resolve) => {
    server.listen(0, "127.0.0.1", () => resolve());
  });
  const { port } = server.address() as net.AddressInfo;
  const fill = (text: string) => text.split("<port>").join(String(port));
  const out: unknown[] = [];
  for (const [i, group] of groups.entries()) {
    userData = path.join(fs.mkdtempSync(path.join(SCRATCH, "endpoints-")), "userData");
    fs.mkdirSync(userData, { recursive: true });
    const sessionsPath = path.join(userData, "sessions.json");
    if (group.sessions !== undefined) {
      fs.writeFileSync(sessionsPath, group.sessions);
    }
    const mask = (text: string) =>
      text
        .split(`127.0.0.1:${port}`)
        .join("127.0.0.1:<port>")
        .split(userData)
        .join("<userData>")
        .split(JSON.stringify(userData).slice(1, -1))
        .join("<userData>");
    const savedEnv = { ...process.env };
    for (const name of ["PPO_ACCOUNTS_URL", "PPO_WEBSITE_URL", "PPO_MM_HOST", "PPO_UPDATES_URL", "PPO_TEST_MODE"]) {
      delete process.env[name];
    }
    for (const [name, value] of Object.entries(group.env)) {
      process.env[name] = fill(value);
    }
    Object.defineProperty(process, "platform", { value: group.platform, configurable: true });
    isPackaged = group.isPackaged;
    const testModeActive = readTestMode(process.env, isPackaged).active;
    handlers.clear();
    logged.length = 0;
    const returned = setupAccountsIpc();
    const setupLog = logged.splice(0).map(mask);
    const steps: unknown[] = [];
    for (const step of group.steps) {
      queue = (step.answers ?? []).slice();
      requests = [];
      const before = fs.existsSync(sessionsPath) ? fs.readFileSync(sessionsPath, "utf8") : null;
      const handler = handlers.get(step.channel);
      if (!handler) {
        throw new Error(`no handler for ${step.channel}`);
      }
      let answer: unknown;
      try {
        answer = { result: JSON.parse(mask(JSON.stringify(encode((await handler({}, step.payload)).result)))) };
      } catch (err: any) {
        answer = { threw: String(err?.message ?? err) };
      }
      const after = fs.existsSync(sessionsPath) ? fs.readFileSync(sessionsPath, "utf8") : null;
      steps.push({
        name: step.name,
        channel: step.channel,
        payload: step.payload,
        ...(step.answers ? { answers: step.answers } : {}),
        requests: requests.map((r) => JSON.parse(mask(JSON.stringify(r)))),
        ...(answer as object),
        log: logged.splice(0).map(mask),
        ...(after !== before ? { sessionsAfter: after } : {}),
      });
    }
    out.push({
      name: group.name,
      env: group.env,
      platform: group.platform,
      isPackaged: group.isPackaged,
      testModeActive,
      ...(group.sessions !== undefined ? { sessions: group.sessions } : {}),
      setupLog,
      returned: { serviceUrls: mask(JSON.stringify(returned.serviceUrls)) },
      steps,
    });
    process.env = savedEnv;
    fs.rmSync(path.dirname(userData), { recursive: true, force: true });
    if (queue.length > 0) {
      throw new Error(`group ${i}: answers left`);
    }
  }
  server.close();
  process.stdout.write(`${JSON.stringify({ groups: out }, null, 1)}\n`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
