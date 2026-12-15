/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires, no-await-in-loop */
/**
 * The accounts endpoints given whole payloads of every odd shape (golden/payload_cases.ts: none, null, a number,
 * NaN, a text, a list, a boolean, a BigInt, a Date, a Map, {}, the channel's own payload with an extra field and with
 * an extra BigInt): setup.ts itself (`setupAccountsIpc`) with Electron and electron-log stood in for (Windows, not
 * packaged, no test mode, no sessions file, so no player is signed in), against a TCP server on this computer that
 * answers every request "503" with no body. Written out per step: the answer as the page's bridge writes it or the
 * rejection's text, the request lines the server read, and the log's lines.
 *
 * After those 700 steps: each endpoint's whole payload as each of ODD_KINDS (a RegExp, wrapper objects, a cycle), then
 * each field its handler destructures given each of KINDS and ODD_KINDS, the other fields as the channel's own
 * payload has them (`baseOf`).
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/accounts/tests/golden/payload.golden.ts > src-tauri/crates/accounts/tests/golden/payload.json
 *
 * In the file: `<port>` is the server's port, `<userData>` the profile folder.
 */
import fs from "fs";
import Module from "module";
import net from "net";
import path from "path";

// On this PC Node gives a connection to 127.0.0.1 up after 250 ms unless this is off.
net.setDefaultAutoSelectFamily(false);
// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });
Object.defineProperty(process, "platform", { value: "win32", configurable: true });

const SCRATCH = process.env.PPO_ACCOUNTS_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\sweep\\accounts-payload";
fs.rmSync(SCRATCH, { recursive: true, force: true });
const userData = path.join(SCRATCH, "userData");
fs.mkdirSync(userData, { recursive: true });

const logged: string[] = [];
const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) => logged.push(`${level} (${scope}): ${args.join(" ")}`);
  }
  return log;
};

type Handler = (event: unknown, payload: unknown) => Promise<{ result: unknown }>;
const handlers = new Map<string, Handler>();

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron-log") {
    return { __esModule: true, default: { ...logOf(""), scope: (name: string) => logOf(name) } };
  }
  if (request === "electron") {
    return {
      app: {
        isPackaged: false,
        getPath: (name: string) => {
          if (name !== "userData") {
            throw new Error(`no path ${name}`);
          }
          return userData;
        },
      },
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

const { encode } = require("../../../../../src/tauri/codec");
const { callHandler, payloadMatrix, KINDS, ODD_KINDS, withField } = require("../../../../tools/golden/payload_cases");
const setupAccountsIpc = require("../../../../../src/accounts/setup").default;

/** Each endpoint and the fields its handler destructures (setup.ts), in its order. */
const FIELDS: [string, string[]][] = [
  ["accounts_signUp", ["req"]],
  ["accounts_login", ["email", "password"]],
  ["accounts_logout", ["uid"]],
  ["accounts_hasSession", ["uid"]],
  ["accounts_me", ["uid"]],
  ["accounts_resendVerification", ["uid"]],
  ["accounts_changeEmail", ["uid", "email"]],
  ["accounts_requestPasswordReset", ["email"]],
  ["accounts_initNetplay", ["uid", "codeStart"]],
  ["accounts_rename", ["uid", "displayName"]],
  ["accounts_publicUser", ["uid", "game"]],
  ["accounts_profile", ["id", "game"]],
  ["accounts_updateProfile", ["uid", "update"]],
  ["accounts_launcherSettings", []],
  ["accounts_cooldownNotice", ["uid"]],
  ["accounts_dismissCooldownNotice", ["uid"]],
  ["accounts_twitchLink", ["uid"]],
  ["accounts_twitchConnect", ["uid"]],
  ["accounts_twitchDisconnect", ["uid"]],
  ["accounts_twitchStreams", ["uid"]],
  ["accounts_leaderboard", ["limit", "after", "q", "game"]],
  ["accounts_matchHistory", ["uid", "mode", "limit", "before", "opponent"]],
  ["accounts_friendsLeaderboard", ["uid", "game"]],
  ["accounts_opponents", ["uid", "q"]],
  ["accounts_rooms", ["uid"]],
  ["accounts_setRoomName", ["uid", "kind", "name"]],
  ["accounts_startSearch", ["uid", "mode", "games"]],
  ["accounts_cancelSearch", ["uid"]],
  ["accounts_searchStatus", ["uid"]],
  ["accounts_adminPlayers", ["uid", "q"]],
  ["accounts_adminUser", ["uid", "target"]],
  ["accounts_adminSetMuted", ["uid", "target", "muted"]],
  ["accounts_adminSetBanned", ["uid", "target", "banned"]],
  ["accounts_adminUpdateUser", ["uid", "target", "update"]],
  ["accounts_adminCodeOwner", ["uid", "code"]],
  ["accounts_adminRenameRoom", ["uid", "code", "name"]],
  ["accounts_ruleset", ["code"]],
  ["accounts_latestChangelog", []],
  ["accounts_changelogs", ["limit", "before", "after", "emissary"]],
  ["accounts_browseRulesets", ["q", "game", "limit", "after"]],
  ["accounts_myRulesets", ["uid"]],
  ["accounts_recentRulesets", ["uid"]],
  ["accounts_publishRuleset", ["uid", "req"]],
  ["accounts_setRulesetHidden", ["uid", "code", "hidden"]],
  ["accounts_createRulesetDraft", ["uid", "req"]],
  ["accounts_updateRulesetDraft", ["uid", "id", "req"]],
  ["accounts_deleteRulesetDraft", ["uid", "id"]],
  ["accounts_rememberedRuleset", ["uid"]],
  ["accounts_setRememberedRuleset", ["uid", "code"]],
  ["accounts_serviceUrls", []],
];

/** A field's value in the channel's own payload: texts, but a whole object for `req` and `update`. */
const baseOf = (fields: string[]) => () =>
  Object.fromEntries(fields.map((f) => [f, f === "req" || f === "update" ? { a: "x" } : `${f}-x`]));

async function main() {
  const requests: string[] = [];
  const server = net.createServer((socket) => {
    let head = "";
    socket.on("data", (chunk) => {
      if (head.includes("\r\n")) {
        return;
      }
      head += chunk.toString("latin1");
      if (head.includes("\r\n")) {
        requests.push(head.slice(0, head.indexOf("\r\n")));
        socket.end("HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
      }
    });
    socket.on("error", () => {});
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as net.AddressInfo;
  for (const name of ["PPO_ACCOUNTS_URL", "PPO_WEBSITE_URL", "PPO_MM_HOST", "PPO_UPDATES_URL", "PPO_TEST_MODE"]) {
    delete process.env[name];
  }
  process.env.PPO_ACCOUNTS_URL = `http://127.0.0.1:${port}`;
  const mask = (text: string) =>
    text
      .split(`127.0.0.1:${port}`)
      .join("127.0.0.1:<port>")
      .split(JSON.stringify(userData).slice(1, -1))
      .join("<userData>")
      .split(userData)
      .join("<userData>");

  setupAccountsIpc();
  logged.length = 0;
  const out: unknown[] = [];
  const odd = FIELDS.flatMap(([channel, fields]) => [
    ...ODD_KINDS.map(([name, make]: [string, () => unknown]) => ({ channel, name: `payload ${name}`, payload: make })),
    ...fields.flatMap((key) =>
      [...KINDS, ...ODD_KINDS].map(([name, make]: [string, () => unknown]) => ({
        channel,
        name: `${key} ${name}`,
        payload: withField(baseOf(fields), key, make),
      })),
    ),
  ]);
  const plan: [string, any][] = [
    ...FIELDS.flatMap(([channel, fields]) =>
      payloadMatrix(channel, baseOf(fields), []).map((step: any) => [channel, step] as [string, any]),
    ),
    ...odd.map((step) => [step.channel, step] as [string, any]),
  ];
  for (const [channel, step] of plan) {
    {
      requests.length = 0;
      const answer = await callHandler(handlers as any, step, encode);
      out.push(
        JSON.parse(
          mask(
            JSON.stringify({
              channel,
              name: step.name,
              payload: encode(step.payload()),
              ...answer,
              requests: requests.splice(0),
              log: logged.splice(0).filter((line) => !line.startsWith("error (ipc)")),
            }),
          ),
        ),
      );
    }
  }
  server.close();
  fs.rmSync(SCRATCH, { recursive: true, force: true });
  process.stdout.write(
    `${JSON.stringify({ zone: new Intl.DateTimeFormat().resolvedOptions().timeZone, steps: out }, null, 1)}\n`,
  );
  process.exit(0);
}

main().catch((err) => {
  process.stderr.write(`${(err as Error).stack}\n`);
  process.exit(1);
});
