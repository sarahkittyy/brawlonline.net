import { createHash } from "crypto";
import { describe, expect, it } from "vitest";

import type { MatchFound } from "./protocol";
import {
  BRAWLBACK_PPLUS_CARD,
  gameHashes,
  launchTicket,
  parseDolphinStatus,
  parsePPlusGameConfig,
  parseServerEvent,
  queueJoinRequest,
  sessionFingerprint,
} from "./protocol";

// A ticket Brawlback's own client v1.0.0 wrote for this match (its headless
// `--build-brawlback-ticket-from-launch-request`), with the project-plus codes.ini it ships:
// its session_fingerprint is what ours must be, or its Dolphin refuses ours as a peer.
const CODES = "[Gecko]\r\n$[Brawlback] Preserve Tags In Replays\r\n0404B140 38A00000\r\n";
const CLIENT_FINGERPRINT = "65ff80861f37a1dde01784d57db9e2e7fecc252713a2f79676febe009a707da2";
const match: MatchFound = {
  type: "match_found",
  contract_version: 1,
  match_id: "match-local-1",
  player_id: "player-one",
  seat: 1,
  players: [
    {
      player_id: "player-one",
      display_name: "Player One",
      seat: 1,
      controller_type: "gamecube",
      controller_tag: "",
      controller_profile: "",
    },
    {
      player_id: "player-two",
      display_name: "Player Two",
      seat: 2,
      controller_type: "gamecube",
      controller_tag: "",
      controller_profile: "",
    },
  ],
  rendezvous_addr: "127.0.0.1:47800",
  rendezvous_token: "tok-one",
  expires_at: "2026-12-03T00:00:00Z",
  test_solo: false,
  game: "project-plus",
  input_delay_mode: "safe",
  frame_boundary: 1,
};

const paths = {
  geckoCodes: "C:\\bb\\client\\GameConfigs\\project-plus\\codes.ini",
  card: "C:\\bb\\sd.raw",
  launcher: "C:\\bb\\client\\Dolphin\\User\\Launcher\\Project+ Netplay Launcher.dol",
  disc: "D:\\brawl.iso",
  nand: "C:\\bb\\nand",
  status: "C:\\bb\\tickets\\m.status.json",
  replays: "C:\\bb\\replays",
};
const video = { backend: "D3D" as const, internalResolution: 1, aspectRatio: 5, fullscreen: false };

describe("the launch ticket", () => {
  it("has the session fingerprint Brawlback's own client computes", () => {
    const ticket = launchTicket({ match, paths, video, geckoCodes: Buffer.from(CODES), saveReplays: true });
    expect(ticket.session_fingerprint).toBe(CLIENT_FINGERPRINT);
  });

  it("carries the match, the files and no fields of its own", () => {
    const ticket = launchTicket({ match, paths, video, geckoCodes: Buffer.from(CODES), saveReplays: true });
    expect(ticket).toMatchObject({
      schema_version: 1,
      mode: "netplay",
      match_id: "match-local-1",
      player_id: "player-one",
      seat: 1,
      rendezvous_addr: "127.0.0.1:47800",
      rendezvous_token: "tok-one",
      game: "project-plus",
      game_id: "ID-Project+ Netplay Launcher",
      game_revision: 0,
      game_platform: 2,
      frame_boundary: 1,
      sd_card_path: paths.card,
      game_path: paths.launcher,
      base_disc_path: paths.disc,
      wii_nand_path: paths.nand,
      gamecube_memory_card_path: "",
      status_path: paths.status,
      replay_game_name: "Project+",
    });
    // Brawlback's Dolphin refuses a ticket with a field it does not know.
    expect(Object.keys(ticket)).not.toContain("rollback_window_override");
    expect(
      Object.keys(
        launchTicket({
          match: { ...match, rollback_window_override: 5 },
          paths,
          video,
          geckoCodes: Buffer.from(CODES),
          saveReplays: true,
        }),
      ),
    ).toContain("rollback_window_override");
  });

  it("changes its fingerprint with anything the players must share, and with nothing else", () => {
    const base = {
      game: "project-plus",
      gameId: "ID-Project+ Netplay Launcher",
      gameRevision: 0,
      gamePlatform: 2,
      players: match.players,
      inputDelayMode: "safe" as const,
      rollbackWindowOverride: undefined,
      frameBoundary: 1,
      geckoCodes: Buffer.from(CODES),
      cardBytes: BRAWLBACK_PPLUS_CARD.bytes,
      cardSha256: BRAWLBACK_PPLUS_CARD.sha256,
    };
    expect(sessionFingerprint(base)).toBe(CLIENT_FINGERPRINT);
    for (const other of [
      { frameBoundary: 5 },
      { inputDelayMode: "normal" as const },
      { rollbackWindowOverride: 5 },
      { geckoCodes: Buffer.from("[Gecko]\r\n") },
      { players: [match.players[1], match.players[0]] },
    ]) {
      expect(sessionFingerprint({ ...base, ...other })).not.toBe(CLIENT_FINGERPRINT);
    }
    // Both players' tickets differ in seat, token and paths, and still agree.
    const second = launchTicket({
      match: { ...match, player_id: "player-two", seat: 2, rendezvous_token: "tok-two" },
      paths: { ...paths, card: "E:\\other\\sd.raw", nand: "E:\\other\\nand" },
      video: { ...video, backend: "Vulkan", fullscreen: true },
      geckoCodes: Buffer.from(CODES),
      saveReplays: false,
    });
    expect(second.session_fingerprint).toBe(CLIENT_FINGERPRINT);
  });
});

describe("the game hash", () => {
  const sha256 = (...parts: Buffer[]) => {
    const hash = createHash("sha256");
    parts.forEach((part) => hash.update(part));
    return hash.digest();
  };

  it("is the launcher salted with its SD card, then the disc (Brawlback's lib.rs game_hash_tests)", () => {
    const launcher = Buffer.from("launcher code");
    const cardSha256 = sha256(Buffer.from("first sd")).toString("hex");
    const disc = "00112233445566778899aabbccddeeff";
    const other = "ffeeddccbbaa99887766554433221100";
    const launcherOnly = sha256(sha256(Buffer.from("first sd")), launcher);
    const hashes = gameHashes({ launcher, cardSha256, discMd5: disc, knownGoodDiscs: [other, disc] });
    expect(hashes.gameHash).toBe(sha256(launcherOnly, Buffer.from(disc, "hex")).toString("hex"));
    expect(hashes.acceptedGameHashes).toEqual([
      sha256(launcherOnly, Buffer.from(other, "hex")).toString("hex"),
      hashes.gameHash,
    ]);
  });

  it("goes into queue_join as Brawlback's client sends it", () => {
    const hashes = { gameHash: "ab".repeat(32), acceptedGameHashes: ["cd".repeat(32)] };
    expect(
      queueJoinRequest("project-plus", hashes, 2, {
        input_delay_mode: "safe",
        frame_boundary: 1,
        controller_type: "gamecube",
      }),
    ).toEqual({
      action: "queue_join",
      game: "project-plus",
      game_hash: "ab".repeat(32),
      accepted_game_hashes: ["cd".repeat(32)],
      mode: "unranked",
      players: 2,
      input_delay_mode: "safe",
      frame_boundary: 1,
      controller_type: "gamecube",
    });
  });
});

describe("the server's messages", () => {
  it("takes a valid match_found", () => {
    expect(parseServerEvent({ ...match })).toEqual(match);
  });

  it("refuses a match_found that Brawlback's client would refuse", () => {
    const broken: Record<string, unknown>[] = [
      { ...match, contract_version: 2 },
      { ...match, seat: 3 },
      { ...match, rendezvous_token: "" },
      { ...match, frame_boundary: 9 },
      { ...match, players: [match.players[0]] },
      { ...match, players: [match.players[0], { ...match.players[1], seat: 1 }] },
      { ...match, players: [match.players[0], { ...match.players[1], controller_type: "keyboard" }] },
      { ...match, player_id: "someone-else" },
      { ...match, test_solo: true },
    ];
    for (const value of broken) {
      expect(() => parseServerEvent(value)).toThrow(/invalid match_found/);
    }
  });

  it("reads the events the launcher acts on and names the rest", () => {
    expect(
      parseServerEvent({
        type: "hello",
        user: { id: "u1", username: "sara", display_name: "Sara" },
        online_count: 12,
        users: [],
        history: [],
      }),
    ).toEqual({ type: "hello", user: { id: "u1", username: "sara", display_name: "Sara" }, online_count: 12 });
    expect(parseServerEvent({ type: "queue", state: "checking" })).toEqual({ type: "queue", state: "checking" });
    expect(parseServerEvent({ type: "chat", body: "hi" })).toEqual({ type: "other", name: "chat" });
    expect(() => parseServerEvent({ type: "queue", state: "matched" })).toThrow();
    expect(() => parseServerEvent({ type: "match_probe", candidate_id: "c" })).toThrow(/invalid match_probe/);
    expect(() => parseServerEvent("hello")).toThrow();
  });
});

describe("Dolphin's status file", () => {
  it("is read only when it is this match's and well formed", () => {
    const status = { schemaVersion: 1, matchId: "m1", sequence: 3, state: "started", reason: "", processId: 4242 };
    expect(parseDolphinStatus(JSON.stringify(status), "m1")).toEqual(status);
    expect(parseDolphinStatus(JSON.stringify(status), "m2")).toBeNull();
    expect(parseDolphinStatus(JSON.stringify({ ...status, state: "dancing" }), "m1")).toBeNull();
    expect(parseDolphinStatus('{"schemaVersion":1,"matchId":"m1","seq', "m1")).toBeNull();
    expect(
      parseDolphinStatus(
        JSON.stringify({ ...status, state: "failed", reason: "Timed out", errorCode: "managed_session_failed" }),
        "m1",
      ),
    ).toMatchObject({ state: "failed", reason: "Timed out", errorCode: "managed_session_failed" });
  });
});

describe("Brawlback's Project+ game config", () => {
  const config = {
    schema_version: 2,
    type: "brawl_mod",
    name: "Project+",
    key: "project-plus",
    game_id: "ID-Project+ Netplay Launcher",
    revision: 0,
    frame_boundary: "vi_begin_field",
    gecko_codes: "codes.ini",
    known_good_hashes: ["d18726e6dfdc8bdbdad540b561051087", "52ce7160ced2505ad5e397477d0ea4fe", "not a hash"],
  };

  it("gives the frame boundary's number, the discs and the codes file", () => {
    expect(parsePPlusGameConfig(JSON.stringify(config))).toEqual({
      frameBoundary: 1,
      knownGoodDiscs: ["d18726e6dfdc8bdbdad540b561051087", "52ce7160ced2505ad5e397477d0ea4fe"],
      geckoCodes: "codes.ini",
    });
    const { frame_boundary: _dropped, ...withoutBoundary } = config;
    expect(parsePPlusGameConfig(JSON.stringify(withoutBoundary)).frameBoundary).toBe(5);
  });

  it("is refused when it is another game's, or names a boundary this launcher does not know", () => {
    expect(() => parsePPlusGameConfig(JSON.stringify({ ...config, key: "brawl" }))).toThrow();
    expect(() => parsePPlusGameConfig(JSON.stringify({ ...config, frame_boundary: "vi_mid_field" }))).toThrow(
      /frame boundary/,
    );
  });
});
