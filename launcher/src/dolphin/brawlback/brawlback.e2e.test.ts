// The real thing, on this computer: Brawlback's actual release zip, its actual Dolphin, Project+'s
// actual card and a Brawl disc image, against the stand-in server. Our side is the launcher's own
// code (the set-up, the queue, the ticket); the other player is driven by Brawlback's own client
// program, which writes that player's ticket. Both Dolphins must reach "started": Brawlback's
// Dolphin then took our ticket's session fingerprint as its own client's.
//
// Not part of the normal test run (it needs ~5 GB of files and opens two Dolphins). To run it:
//   BRAWLBACK_E2E=1
//   BRAWLBACK_E2E_ZIP=<Brawlback-Windows.zip>          the release download
//   BRAWLBACK_E2E_CLIENT=<folder "Brawlback Client">   the same release, unpacked
//   BRAWLBACK_E2E_CARD=<Project+ v3.2.1 sd.raw>        unchanged; two more copies are made
//   BRAWLBACK_E2E_ISO=<Brawl disc image>
//   BRAWLBACK_E2E_DIR=<scratch folder>

import type { ChildProcess } from "child_process";
import { execFileSync, spawn } from "child_process";
import fs from "fs";
import path from "path";
import { pathToFileURL } from "url";
import { describe, expect, it } from "vitest";

import { Brawlback } from "./brawlback";
import { withLocalFiles } from "./local_fetch";
import { runPeerPing } from "./peer_ping";
import type { MatchFound, MatchProbe } from "./protocol";
import { BRAWLBACK_PPLUS_CARD, gameHashes, parseDolphinStatus, parseServerEvent, queueJoinRequest } from "./protocol";
import { BrawlbackServerApi } from "./server_api";
import { startFakeBrawlback, until } from "./testing";
import type { BrawlbackState } from "./types";
import { openWebSocket } from "./ws_client";

const env = (name: string) => process.env[name]?.trim() ?? "";
const enabled = env("BRAWLBACK_E2E") === "1";

/** Dolphin settings for a test window: placed on the main screen, silent, no controller adapter. */
const testIni = (x: number) =>
  [
    "[Display]",
    `RenderWindowXPos = ${x}`,
    "RenderWindowYPos = 60",
    "RenderWindowWidth = 660",
    "RenderWindowHeight = 560",
    "RenderWindowAutoSize = False",
    "Fullscreen = False",
    "[DSP]",
    "Volume = 0",
    "Backend = No Audio Output",
    "[Core]",
    "SIDevice0 = 6",
    "SIDevice1 = 0",
    "SIDevice2 = 0",
    "SIDevice3 = 0",
    "[Interface]",
    "ConfirmStop = False",
    "[Analytics]",
    "PermissionAsked = True",
    "",
  ].join("\r\n");

describe.skipIf(!enabled)("a real Brawlback match on this computer", () => {
  it("installs, searches, and plays against a player on Brawlback's own client", { timeout: 15 * 60_000 }, async () => {
    const zip = env("BRAWLBACK_E2E_ZIP");
    const theirClient = env("BRAWLBACK_E2E_CLIENT");
    const card = env("BRAWLBACK_E2E_CARD");
    const iso = env("BRAWLBACK_E2E_ISO");
    const dir = env("BRAWLBACK_E2E_DIR");
    const logFile = path.join(dir, "e2e.log");
    await fs.promises.mkdir(dir, { recursive: true });
    await fs.promises.writeFile(logFile, "");
    const log = (who: string, message: string) =>
      fs.appendFileSync(logFile, `${new Date().toISOString().slice(11, 23)} ${who}: ${message}\n`);

    const fake = await startFakeBrawlback();
    const children: ChildProcess[] = [];
    let ours: Brawlback | null = null;
    try {
      // ---- our side: the launcher's own code, from nothing ----
      const netplayUser = path.join(dir, "our-netplay-user");
      await fs.promises.mkdir(path.join(netplayUser, "Config"), { recursive: true });
      await fs.promises.writeFile(path.join(netplayUser, "Config", "Dolphin.ini"), testIni(60));
      const states: BrawlbackState[] = [];
      ours = new Brawlback({
        root: path.join(dir, "ours", "brawlback"),
        serverUrl: fake.serverUrl,
        fetch: withLocalFiles(fetch),
        openUrl: () => undefined,
        loadSession: async () => null,
        saveSession: async () => undefined,
        testPlayer: 1,
        release: { version: "v1.0.0", url: pathToFileURL(zip).toString(), size: 0 },
        isoPath: () => iso,
        netplayUserFolder: () => netplayUser,
        localCard: () => card,
        enabled: () => true,
        saveReplays: () => false,
        closeOurGame: async () => log("ours", "(our game would close here)"),
        dolphinArgs: [
          "-C",
          "Dolphin.Display.RenderWindowXPos=60",
          "-C",
          "Dolphin.Display.RenderWindowYPos=60",
          "-C",
          "Dolphin.DSP.Volume=0",
        ],
        log: (message) => log("ours", message),
        onChange: (state) => states.push(state),
      });
      await ours.connect();
      await until(
        () => ours!.state().job === null && ours!.state().status !== "needsDolphin",
        "the set-up",
        10 * 60_000,
      );
      await ours.setUp();
      log("ours", `set-up done: ${JSON.stringify(ours.state())}`);
      expect(ours.state()).toMatchObject({
        status: "ready",
        dolphin: { installed: { version: "v1.0.0" } },
        cardReady: true,
        disc: { status: "listed" },
        error: null,
      });
      // The download left out what the launcher has no use for.
      const dolphinFolder = path.join(ours.files.client, "Dolphin");
      expect(fs.existsSync(path.join(dolphinFolder, "Dolphin.exe"))).toBe(true);
      expect(fs.existsSync(path.join(dolphinFolder, "Dolphin.pdb"))).toBe(false);
      expect(fs.existsSync(path.join(ours.files.client, "GameConfigs", "vbrawl"))).toBe(false);

      // ---- the other player: Brawlback's own client writes the ticket ----
      const theirDolphin = path.join(theirClient, "Dolphin", "Dolphin.exe");
      const theirUser = path.join(dir, "their-user");
      await fs.promises.mkdir(path.join(theirUser, "Config"), { recursive: true });
      await fs.promises.writeFile(path.join(theirUser, "Config", "Dolphin.ini"), testIni(760));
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
        discMd5: ours.state().disc.md5!,
        knownGoodDiscs: config.config.knownGoodDiscs,
      });
      let theirStatusFile = "";
      let theirMatch: MatchFound | null = null;
      const socket = await openWebSocket(await api.socketUrl(session.token), {
        onClose: (reason) => log("theirs", `link closed: ${reason}`),
        onMessage: (text) => {
          const event = parseServerEvent(JSON.parse(text));
          if (event.type === "hello") {
            socket.send(
              JSON.stringify(
                queueJoinRequest("project-plus", hashes, 2, {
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
            theirMatch = event;
            const request = path.join(dir, "their-request.json");
            const ticket = path.join(dir, "their-ticket.json");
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
                projectPlusSdPath: theirCard,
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
            // Two players on one PC: this one gets a NAND folder of its own.
            written.wii_nand_path = theirNand;
            fs.writeFileSync(ticket, JSON.stringify(written));
            theirStatusFile = String(written.status_path);
            log("theirs", `Brawlback's client wrote the ticket, fingerprint ${String(written.session_fingerprint)}`);
            children.push(
              spawn(theirDolphin, ["--user", theirUser, "--batch", "--brawlback-ticket", ticket], { stdio: "ignore" }),
            );
          }
        },
      });

      // ---- our game starts searching Unranked ----
      ours.setOurSearch("searching");
      const theirState = () =>
        theirMatch && theirStatusFile && fs.existsSync(theirStatusFile)
          ? parseDolphinStatus(fs.readFileSync(theirStatusFile, "utf8"), theirMatch.match_id)
          : null;
      await until(
        () => {
          const state = ours!.state();
          if (state.error) {
            throw new Error(`our side: ${state.error}`);
          }
          const theirs = theirState();
          if (theirs?.state === "failed") {
            throw new Error(`their side: ${theirs.reason}`);
          }
          return state.match?.phase === "playing" && theirs?.state === "started";
        },
        "both Dolphins to start the game",
        3 * 60_000,
      );
      log("ours", `playing: ${JSON.stringify(ours.state().match)}`);
      expect(ours.state().match).toMatchObject({ opponents: ["Player 2"], phase: "playing" });
      // Let the game run a little, then end it from our side as the launcher's quit does.
      await new Promise((resolve) => setTimeout(resolve, 20_000));
      expect(ours.state().match?.phase).toBe("playing");
      expect(theirState()?.state).toBe("started");
      socket.close();
    } finally {
      ours?.dispose();
      children.forEach((child) => child.kill());
      await fake.close();
      log("server", JSON.stringify(fake.events));
    }
  });
});
