// The real thing, on this computer: Brawlback's actual release zip, its actual Dolphin, Project+'s
// actual card and a Brawl disc image, against the stand-in server. Our side is the launcher's own
// code (the set-up, the queue, the rooms, the ticket); the other player is driven by Brawlback's
// own client program, which writes that player's ticket. Both Dolphins must reach "started":
// Brawlback's Dolphin then took our ticket's session fingerprint as its own client's.
//
// Not part of the normal test run (it needs ~6 GB of files and opens two Dolphins, without sound).
// To run it:
//   BRAWLBACK_E2E=1
//   BRAWLBACK_E2E_ZIP=<Brawlback-Windows.zip>          the release download
//   BRAWLBACK_E2E_VERSION=<its tag>                    optional (v1.0.0)
//   BRAWLBACK_E2E_CLIENT=<folder "Brawlback Client">   the same release, unpacked whole
//   BRAWLBACK_E2E_CARD=<Project+ v3.2.1 sd.raw>        unchanged; two more copies are made
//   BRAWLBACK_E2E_ISO=<Brawl disc image>
//   BRAWLBACK_E2E_DIR=<scratch folder>
//   BRAWLBACK_E2E_HOLD=<seconds>                       optional: how long each game is left running (15)
//
// Our player is set up as one who plays ours on GameCube port 2 (a keyboard mapping: F13 stick up,
// F14 stick down, F15 A; keys nothing else listens to) with a name tag of their own, so a look at the
// running game can tell that the controller and the tag arrived: Brawlback's Dolphin reads port 1 only.

import type { ChildProcess } from "child_process";
import { execFileSync, spawn } from "child_process";
import fs from "fs";
import path from "path";
import { pathToFileURL } from "url";
import { describe, expect, it } from "vitest";

import { Brawlback } from "./brawlback";
import { readIniSection, readIniValue } from "./ini_text";
import { withLocalFiles } from "./local_fetch";
import { runPeerPing } from "./peer_ping";
import type { MatchFound, MatchProbe } from "./protocol";
import {
  BRAWLBACK_PPLUS_CARD,
  discInGameHash,
  gameHashes,
  parseDolphinStatus,
  parseServerEvent,
  queueJoinRequest,
} from "./protocol";
import { BrawlbackServerApi } from "./server_api";
import type { FakeBrawlback } from "./testing";
import { saveWithTags, startFakeBrawlback, until } from "./testing";
import type { WsConnection } from "./ws_client";
import { openWebSocket } from "./ws_client";

const env = (name: string) => process.env[name]?.trim() ?? "";
const enabled = env("BRAWLBACK_E2E") === "1";

/** No sound from either Dolphin: Brawlback's takes this from its Dolphin.ini. */
const SILENT = { DSP: { Volume: "0", Backend: "No Audio Output" } };

/** Our player's name tag (no tag of Project+'s own save has this name), and the keyboard mapping of their port 2. */
const TAG = "ＢＯｔａｇ";
const PORT_2_MAPPING = [
  "[GCPad2]",
  "Device = DInput/0/Keyboard Mouse",
  "Main Stick/Up = `F13`",
  "Main Stick/Down = `F14`",
  "Buttons/A = `F15`",
  "",
].join("\r\n");

/** Dolphin settings for a test window: silent, no controller adapter; the controller is on port 2. */
const testIni = () =>
  [
    "[DSP]",
    "Volume = 0",
    "Backend = No Audio Output",
    "[Core]",
    "SIDevice0 = 0",
    "SIDevice1 = 6",
    "SIDevice2 = 0",
    "SIDevice3 = 0",
    "[Input]",
    "BackgroundInput = True",
    "[Interface]",
    "ConfirmStop = False",
    "[Analytics]",
    "PermissionAsked = True",
    "",
  ].join("\r\n");

describe.skipIf(!enabled)("real Brawlback matches on this computer", () => {
  const zip = env("BRAWLBACK_E2E_ZIP");
  const theirClient = env("BRAWLBACK_E2E_CLIENT");
  const card = env("BRAWLBACK_E2E_CARD");
  const iso = env("BRAWLBACK_E2E_ISO");
  const dir = env("BRAWLBACK_E2E_DIR");
  const version = env("BRAWLBACK_E2E_VERSION") || "v1.0.0";
  const logFile = path.join(dir, "e2e.log");
  const log = (who: string, message: string) =>
    fs.appendFileSync(logFile, `${new Date().toISOString().slice(11, 23)} ${who}: ${message}\n`);

  /** Our side: the launcher's own code on a folder that keeps what it installed between tests. */
  async function ourSide(fake: FakeBrawlback): Promise<Brawlback> {
    const netplayUser = path.join(dir, "our-netplay-user");
    await fs.promises.mkdir(path.join(netplayUser, "Config"), { recursive: true });
    await fs.promises.writeFile(path.join(netplayUser, "Config", "Dolphin.ini"), testIni());
    await fs.promises.writeFile(path.join(netplayUser, "Config", "GCPadNew.ini"), PORT_2_MAPPING);
    // As our game leaves them: the last pick was made with port 2, the last lock-in with the tag.
    await fs.promises.mkdir(path.join(netplayUser, "Online", "css-picks"), { recursive: true });
    await fs.promises.writeFile(path.join(netplayUser, "Online", "css-picks", "2.ini"), "[Pick]\r\n");
    await fs.promises.writeFile(path.join(netplayUser, "Online", "last-tag.json"), JSON.stringify({ tag: TAG }));
    const save = path.join(netplayUser, "Wii", "title", "00010000", "52534245", "data");
    await fs.promises.mkdir(save, { recursive: true });
    await fs.promises.writeFile(path.join(save, "autosv0.bin"), saveWithTags([{ name: TAG }]));
    const ours = new Brawlback({
      root: path.join(dir, "ours", "brawlback"),
      serverUrl: fake.serverUrl,
      launcherVersion: "e2e",
      fetch: withLocalFiles(fetch),
      openUrl: () => undefined,
      loadSession: async () => null,
      saveSession: async () => undefined,
      testPlayer: 1,
      release: { version, url: pathToFileURL(zip).toString(), size: 0 },
      isoPath: () => iso,
      netplayUserFolder: () => netplayUser,
      localCard: () => card,
      enabled: () => true,
      saveReplays: () => false,
      closeOurGame: async () => log("ours", "(our game would close here)"),
      dolphinIni: SILENT,
      log: (message) => log("ours", message),
      onChange: () => undefined,
    });
    await ours.connect();
    await until(() => ours.state().job === null && ours.state().status !== "needsDolphin", "the set-up", 10 * 60_000);
    await ours.setUp();
    log("ours", `set-up done: ${JSON.stringify(ours.state())}`);
    // Its real Dolphin was asked whether it takes our tickets, and it does.
    expect(ours.state()).toMatchObject({
      status: "ready",
      dolphin: { installed: { version } },
      cardReady: true,
      ...(discInGameHash(version) ? { disc: { status: "listed" } } : {}),
      error: null,
    });
    // What Dolphin plays with, as the launcher wrote it.
    return ours;
  }

  /**
   * The other player: Brawlback's own client writes the ticket, its own Dolphin plays it.
   * `hostRoom`: opens a room for that game and starts it when someone joins; else searches the queue.
   */
  async function theirSide(fake: FakeBrawlback, ours: Brawlback, hostRoom: string | null) {
    const theirDolphin = path.join(theirClient, "Dolphin", "Dolphin.exe");
    const theirUser = path.join(dir, "their-user");
    await fs.promises.mkdir(path.join(theirUser, "Config"), { recursive: true });
    await fs.promises.writeFile(path.join(theirUser, "Config", "Dolphin.ini"), testIni());
    // Brawlback keeps game settings (determinism) in its User folder: the same ones for this player.
    await fs.promises.cp(
      path.join(theirClient, "Dolphin", "User", "GameSettings"),
      path.join(theirUser, "GameSettings"),
      {
        recursive: true,
      },
    );
    const theirCard = path.join(dir, "their-sd.raw");
    if (!fs.existsSync(theirCard)) {
      await fs.promises.copyFile(card, theirCard);
    }
    const theirNand = path.join(dir, "their-nand");
    await fs.promises.mkdir(theirNand, { recursive: true });
    const api = new BrawlbackServerApi(fake.serverUrl);
    const session = await api.createTestSession(2);
    const config = await ours.files.readGameConfig();
    const hashes = gameHashes({
      launcher: await fs.promises.readFile(
        path.join(theirClient, "Dolphin", "User", "Launcher", "Project+ Netplay Launcher.dol"),
      ),
      cardSha256: BRAWLBACK_PPLUS_CARD.sha256,
      discMd5: discInGameHash(version) ? ours.state().disc.md5! : null,
      knownGoodDiscs: config.config.knownGoodDiscs,
    });
    const side = {
      child: null as ChildProcess | null,
      match: null as MatchFound | null,
      statusFile: "",
      socket: null as WsConnection | null,
      state: () =>
        side.match && side.statusFile && fs.existsSync(side.statusFile)
          ? parseDolphinStatus(fs.readFileSync(side.statusFile, "utf8"), side.match.match_id)
          : null,
    };
    const proposal = {
      input_delay_mode: "safe",
      frame_boundary: config.config.frameBoundary,
      controller_type: "gamecube",
    };
    const socket = await openWebSocket(await api.socketUrl(session.token), {
      onClose: (reason) => log("theirs", `link closed: ${reason}`),
      onMessage: (text) => {
        const raw = JSON.parse(text) as Record<string, unknown>;
        if (raw.type === "game_lobby_snapshot" && Array.isArray(raw.members) && raw.members.length >= 2) {
          log("theirs", "someone joined the room: starting it");
          setTimeout(() => socket.send(JSON.stringify({ action: "game_lobby_start" })), 500);
          return;
        }
        const event = parseServerEvent(raw);
        if (event.type === "hello") {
          socket.send(
            JSON.stringify(
              hostRoom
                ? {
                    action: "game_lobby_create",
                    name: "e2e room",
                    game: hostRoom,
                    game_name: hostRoom,
                    max_players: 2,
                    password: "",
                    ...proposal,
                  }
                : queueJoinRequest("project-plus", hashes, 2, {
                    input_delay_mode: "safe",
                    frame_boundary: config.config.frameBoundary,
                    controller_type: "gamecube",
                  }),
            ),
          );
        } else if (event.type === "match_probe") {
          const probe: MatchProbe = event;
          void runPeerPing({
            probeId: probe.ping_probe_id,
            playerId: probe.ping_player_id,
            token: probe.ping_probe_token,
            secret: probe.ping_probe_secret,
            rendezvousAddr: probe.ping_rendezvous_addr,
          }).then((result) => {
            log("theirs", `connection check: ${JSON.stringify(result)}`);
            socket.send(
              JSON.stringify({
                action: "match_probe_result",
                candidate_id: probe.candidate_id,
                accepted: result.state === "complete",
              }),
            );
          });
        } else if (event.type === "match_found") {
          side.match = event;
          const request = path.join(dir, "their-request.json");
          const ticket = path.join(dir, `their-ticket-${Date.now()}.json`);
          fs.writeFileSync(
            request,
            JSON.stringify({
              assignment: event,
              saveReplays: false,
              enableDeepLogging: false,
              enableNetplayReplays: false,
              enableRandomInputs: false,
              remoteRamMatch: false,
              disableProjectPlusMusic: false,
              startFullscreen: false,
              aspectRatio: 5,
              videoBackend: "D3D",
              internalResolution: 1,
              latencyOverrideEnabled: false,
              latencyOverrideDelay: 1,
              baseDiscPath: iso,
              projectPlusSdPath: event.game === "project-plus" ? theirCard : "",
              gamecubeMemoryCardPath: "",
              wiiNandPath: "",
              customGamePath: "",
              customGameId: "",
              customGameRevision: 0,
              customGamePlatform: 2,
            }),
          );
          execFileSync(path.join(theirClient, "Brawlback Client.exe"), [
            "--build-brawlback-ticket-from-launch-request",
            request,
            ticket,
          ]);
          const written = JSON.parse(fs.readFileSync(ticket, "utf8")) as Record<string, unknown>;
          if (event.game === "project-plus") {
            // Two players on one PC: this one gets an empty NAND folder of its own.
            written.wii_nand_path = theirNand;
          }
          fs.writeFileSync(ticket, JSON.stringify(written));
          side.statusFile = String(written.status_path);
          log(
            "theirs",
            `Brawlback's client wrote the ${event.game} ticket, fingerprint ${String(written.session_fingerprint)}`,
          );
          side.child = spawn(theirDolphin, ["--user", theirUser, "--batch", "--brawlback-ticket", ticket], {
            stdio: "ignore",
          });
        }
      },
    });
    side.socket = socket;
    return side;
  }

  /** Waits until both Dolphins run the game, lets it run, and checks nothing fell over. */
  async function bothPlay(ours: Brawlback, theirs: Awaited<ReturnType<typeof theirSide>>) {
    await until(
      () => {
        const state = ours.state();
        if (state.error) {
          throw new Error(`our side: ${state.error}`);
        }
        const their = theirs.state();
        if (their?.state === "failed") {
          throw new Error(`their side: ${their.reason}`);
        }
        return state.match?.phase === "playing" && their?.state === "started";
      },
      "both Dolphins to start the game",
      3 * 60_000,
    );
    log("ours", `playing: ${JSON.stringify(ours.state().match)}`);
    expect(ours.state().match).toMatchObject({ opponents: ["Player 2"], phase: "playing" });
    await new Promise((resolve) => setTimeout(resolve, (Number(env("BRAWLBACK_E2E_HOLD")) || 15) * 1000));
    expect(ours.state().match?.phase).toBe("playing");
    expect(theirs.state()?.state).toBe("started");
    // Both Dolphins were told to make no sound.
    const ini = fs.readFileSync(path.join(ours.files.user, "Config", "Dolphin.ini"), "utf8");
    expect(ini).toMatch(/Backend = No Audio Output/);
    expect(ini).toMatch(/Volume = 0/);
    // Our player's port 2 is Brawlback's port 1, with its mapping; and the tag went with the search or the join.
    expect(readIniValue(ini, "Core", "SIDevice0")).toBe("6");
    expect(readIniValue(ini, "Core", "SIDevice1")).toBe("0");
    const pads = fs.readFileSync(path.join(ours.files.user, "Config", "GCPadNew.ini"), "utf8");
    expect(readIniSection(pads, "GCPad1")).toContain("Main Stick/Up = `F13`");
    const said = fs.readFileSync(logFile, "utf8");
    expect(said).toContain("Controls: GameCube port 2 (DInput/0/Keyboard Mouse) as Brawlback's port 1");
  }

  it(
    "installs, searches Unranked, and plays against a player on Brawlback's own client",
    { timeout: 15 * 60_000 },
    async () => {
      await fs.promises.mkdir(dir, { recursive: true });
      await fs.promises.writeFile(logFile, "");
      const fake = await startFakeBrawlback();
      let ours: Brawlback | null = null;
      let theirs: Awaited<ReturnType<typeof theirSide>> | null = null;
      try {
        ours = await ourSide(fake);
        // The download left out what the launcher has no use for.
        const dolphinFolder = path.join(ours.files.client, "Dolphin");
        expect(fs.existsSync(path.join(dolphinFolder, "Dolphin.exe"))).toBe(true);
        expect(fs.existsSync(path.join(dolphinFolder, "Dolphin.pdb"))).toBe(false);
        expect(fs.existsSync(path.join(ours.files.client, "GameConfigs", "vbrawl", "game.json"))).toBe(true);
        expect(fs.existsSync(path.join(ours.files.client, "GameConfigs", "vbrawl", "vBrawl_V4.raw"))).toBe(false);
        theirs = await theirSide(fake, ours, null);
        ours.setOurSearch("searching");
        await bothPlay(ours, theirs);
      } finally {
        ours?.dispose();
        theirs?.child?.kill();
        theirs?.socket?.close();
        await ours?.settled();
        await fake.close();
        log("server", JSON.stringify(fake.events));
      }
    },
  );

  it(
    "joins a vanilla Brawl room, gets its SD card, and plays when the host starts",
    { timeout: 20 * 60_000 },
    async () => {
      const fake = await startFakeBrawlback();
      let ours: Brawlback | null = null;
      let theirs: Awaited<ReturnType<typeof theirSide>> | null = null;
      try {
        ours = await ourSide(fake);
        theirs = await theirSide(fake, ours, "brawl");
        ours.watchRooms(true);
        await until(() => ours!.state().rooms?.length === 1, "the room to be listed", 15_000);
        const room = ours.state().rooms![0];
        log("ours", `listed: ${JSON.stringify(room)}`);
        expect(room).toMatchObject({ game: "brawl", gameName: "Super Smash Bros. Brawl" });
        await ours.joinRoom(room.id);
        // Vanilla Brawl's own card came out of Brawlback's release, whole.
        const vbrawlCard = path.join(ours.files.client, "GameConfigs", "vbrawl", "vBrawl_V4.raw");
        expect(fs.statSync(vbrawlCard).size).toBe(702545920);
        await bothPlay(ours, theirs);
      } finally {
        ours?.dispose();
        theirs?.child?.kill();
        theirs?.socket?.close();
        await ours?.settled();
        await fake.close();
        log("server", JSON.stringify(fake.events));
      }
    },
  );
});
