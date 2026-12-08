import { createHash } from "crypto";
import { describe, expect, it } from "vitest";

import type { MatchFound } from "./protocol";
import {
  BRAWLBACK_PPLUS_CARD,
  codesHashing,
  discInGameHash,
  gameHashes,
  launchTicket,
  parseDolphinStatus,
  parseGameConfig,
  parsePPlusGameConfig,
  parseServerEvent,
  queueJoinRequest,
  sessionFingerprint,
} from "./protocol";

// A ticket Brawlback's own client v1.0.0 wrote for this match (its headless
// `--build-brawlback-ticket-from-launch-request`), with the project-plus codes.ini its Windows zip ships:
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
    const ticket = launchTicket({
      match,
      paths,
      video,
      geckoCodes: Buffer.from(CODES),
      codesHashing: "windows-1.0.0",
      saveReplays: true,
    });
    expect(ticket.session_fingerprint).toBe(CLIENT_FINGERPRINT);
  });

  it("turns their Dolphin's music off for this player only when the launcher's Music is off", () => {
    const on = launchTicket({
      match,
      paths,
      video,
      geckoCodes: Buffer.from(CODES),
      codesHashing: "windows-1.0.0",
      saveReplays: true,
    });
    const off = launchTicket({
      match,
      paths,
      video,
      geckoCodes: Buffer.from(CODES),
      codesHashing: "windows-1.0.0",
      saveReplays: true,
      music: false,
    });
    expect(on.disable_project_plus_music).toBe(false);
    expect(off.disable_project_plus_music).toBe(true);
    // A player's own: a peer with the other Music setting still plays with them.
    expect(off.session_fingerprint).toBe(CLIENT_FINGERPRINT);
  });

  it("carries the player's own Delay outside the fingerprint, and none while their Dolphin picks it", () => {
    const of = (delay?: number | null) =>
      launchTicket({
        match,
        paths,
        video,
        geckoCodes: Buffer.from(CODES),
        codesHashing: "windows-1.0.0",
        saveReplays: true,
        delay,
      });
    expect(of(4).input_delay_override).toBe(4);
    expect(of(0).input_delay_override).toBe(0);
    expect("input_delay_override" in of(null)).toBe(false);
    expect("input_delay_override" in of()).toBe(false);
    // A player's own (lib.rs session_fingerprint_excludes_local_settings): a peer with another delay still plays.
    expect(of(4).session_fingerprint).toBe(CLIENT_FINGERPRINT);
  });

  it("carries the match, the files and no fields of its own", () => {
    const ticket = launchTicket({
      match,
      paths,
      video,
      geckoCodes: Buffer.from(CODES),
      codesHashing: "windows-1.0.0",
      saveReplays: true,
    });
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
          codesHashing: "windows-1.0.0",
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
      codesHashing: "windows-1.0.0" as const,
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
      codesHashing: "windows-1.0.0",
      saveReplays: false,
    });
    expect(second.session_fingerprint).toBe(CLIENT_FINGERPRINT);
  });
});

describe("the Gecko codes in the fingerprint (bug #435)", () => {
  // Brawlback v1.0.0's Linux zip has the same codes.ini with LF line ends.
  const LINUX_CODES = CODES.replace(/\r\n/g, "\n");
  const OTHER_CODES = "[Gecko]\n$Other\n04000000 60000000\n";
  const ticket = (codes: string, hashing: "windows-1.0.0" | "lf") =>
    launchTicket({ match, paths, video, geckoCodes: Buffer.from(codes), codesHashing: hashing, saveReplays: true });

  it("are hashed as v1.0.0's Windows zip has them on every system, with that release", () => {
    expect(codesHashing("v1.0.0")).toBe("windows-1.0.0");
    expect(ticket(LINUX_CODES, "windows-1.0.0").session_fingerprint).toBe(CLIENT_FINGERPRINT);
    // A file v1.0.0 ships with the same line ends everywhere (vBrawl's) is hashed as it lies.
    expect(ticket(OTHER_CODES, "windows-1.0.0").session_fingerprint).toBe(
      ticket(OTHER_CODES, "lf").session_fingerprint,
    );
  });

  it("are hashed with every CRLF as LF by later releases, as their client does", () => {
    expect(codesHashing("v1.0.1")).toBe("lf");
    expect(codesHashing("v1.1.0")).toBe("lf");
    expect(codesHashing(undefined)).toBe("lf");
    const lf = ticket(LINUX_CODES, "lf").session_fingerprint;
    expect(ticket(CODES, "lf").session_fingerprint).toBe(lf);
    expect(lf).not.toBe(CLIENT_FINGERPRINT);
    expect(ticket(LINUX_CODES.replace("38A00000", "38A00001"), "lf").session_fingerprint).not.toBe(lf);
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

  it("is the launcher and its SD card alone since v1.0.1, any disc (lib.rs any_validated_brawl_iso_matches...)", () => {
    const launcher = Buffer.from("launcher code");
    const cardSha256 = sha256(Buffer.from("first sd")).toString("hex");
    const launcherOnly = sha256(sha256(Buffer.from("first sd")), launcher);
    expect(gameHashes({ launcher, cardSha256, discMd5: null, knownGoodDiscs: ["00".repeat(16)] })).toEqual({
      gameHash: sha256(launcherOnly).toString("hex"),
      acceptedGameHashes: [],
    });
    expect(discInGameHash("v1.0.0")).toBe(true);
    expect(discInGameHash("v1.0.1")).toBe(false);
    expect(discInGameHash("v1.1.0")).toBe(false);
    expect(discInGameHash(undefined)).toBe(false);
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

describe("vanilla Brawl, Brawlback's other bundled game", () => {
  // GameConfigs/vbrawl of Brawlback's release v1.0.0, and the fingerprint its own client put in a
  // ticket for the match at the top of this file with `game: "brawl"`.
  const VBRAWL_CODES =
    "[Gecko]\n$[vBrawl] Disable Challenger Approaches [ds22]\n046F5D58 930F0008\n\n$[Brawlback] Preserve Tags In Replays\n0404B140 38A00000\n";
  const VBRAWL_CLIENT_FINGERPRINT = "a7321aec6f8581878ecb0dde3223cb8efe58997b995c2369d7075a8d2de7a857";
  const VBRAWL_CONFIG = {
    schema_version: 2,
    type: "brawl_mod",
    name: "Super Smash Bros. Brawl",
    key: "brawl",
    game_id: "ID-vBrawl Netplay Launcher",
    revision: 0,
    launcher: { bundled: "vBrawl Netplay Launcher.dol" },
    offline_launcher: { bundled: "vBrawl Offline Launcher.dol" },
    base_disc: ["RSBE01", "RSBP01", "RSBJ01", "RSBK01"],
    frame_boundary: "vi_begin_field",
    sd_card: "vBrawl_V4.raw",
    gecko_codes: "codes.ini",
    save: { type: "wii_nand", path: "nand" },
    controller_tags: true,
    known_good_hashes: ["d18726e6dfdc8bdbdad540b561051087"],
    replay_folder: "Brawl",
  };

  it("is read from its game config: a launcher, an SD card and a NAND folder of its own", () => {
    expect(parseGameConfig(JSON.stringify(VBRAWL_CONFIG))).toEqual({
      key: "brawl",
      name: "Super Smash Bros. Brawl",
      gameId: "ID-vBrawl Netplay Launcher",
      frameBoundary: 1,
      launcher: "vBrawl Netplay Launcher.dol",
      baseDiscs: ["RSBE01", "RSBP01", "RSBJ01", "RSBK01"],
      card: { kind: "file", file: "vBrawl_V4.raw" },
      geckoCodes: "codes.ini",
      nand: "nand",
      knownGoodDiscs: ["d18726e6dfdc8bdbdad540b561051087"],
      replayFolder: "Brawl",
      controllerTags: true,
    });
  });

  it("gets the session fingerprint Brawlback's own client computes: the card's size, not an exact image", () => {
    const ticket = launchTicket({
      match: { ...match, game: "brawl" },
      paths,
      video,
      geckoCodes: Buffer.from(VBRAWL_CODES),
      codesHashing: "windows-1.0.0",
      saveReplays: true,
      game: { gameId: "ID-vBrawl Netplay Launcher", replayName: "Brawl", cardBytes: 702545920, cardSha256: null },
    });
    expect(ticket.session_fingerprint).toBe(VBRAWL_CLIENT_FINGERPRINT);
    expect(ticket).toMatchObject({ game: "brawl", game_id: "ID-vBrawl Netplay Launcher", replay_game_name: "Brawl" });
  });

  it("reads Project+'s config the same way, and refuses what the launcher can't start", () => {
    expect(
      parseGameConfig(
        JSON.stringify({
          type: "brawl_mod",
          name: "Project+",
          key: "project-plus",
          game_id: "ID-Project+ Netplay Launcher",
          launcher: { bundled: "Project+ Netplay Launcher.dol" },
          base_disc: ["RSBE01"],
          frame_boundary: "vi_begin_field",
          sd_card: { user_file: "project_plus_sd" },
          gecko_codes: "codes.ini",
          replay_folder: "Project+",
        }),
      ),
    ).toMatchObject({ key: "project-plus", card: { kind: "pplus" }, nand: null, replayFolder: "Project+" });
    const refused: Record<string, unknown>[] = [
      // A plain disc's config.
      { type: "game", name: "Naruto", game_id: "RNEPDA", revision: 0, frame_boundary: "vi_end_field" },
      // A launcher of the player's own, files outside the config's folder, another kind of save.
      { ...VBRAWL_CONFIG, launcher: { path: "C:\\mods\\launcher.dol" } },
      { ...VBRAWL_CONFIG, launcher: { bundled: "..\\..\\evil.dol" } },
      { ...VBRAWL_CONFIG, sd_card: "../../other.raw" },
      { ...VBRAWL_CONFIG, sd_card: "C:\\other.raw" },
      { ...VBRAWL_CONFIG, gecko_codes: "/etc/passwd" },
      { ...VBRAWL_CONFIG, save: { type: "wii_data_bin", path: "save.bin" } },
      { ...VBRAWL_CONFIG, game_id: "ID-Something Else" },
      { ...VBRAWL_CONFIG, frame_boundary: "vi_mid_field" },
    ];
    for (const config of refused) {
      expect(() => parseGameConfig(JSON.stringify(config))).toThrow();
    }
  });
});

describe("Brawlback's rooms, as its server lists them", () => {
  it("are read with their game, their size and whether they ask for a password", () => {
    const lobby = {
      id: "l1",
      name: "friendlies",
      game: "project-plus",
      game_name: "Project+",
      players: 1,
      max_players: 4,
      password_protected: true,
      members: [{ id: "u1", username: "host", display_name: "Host" }],
    };
    expect(parseServerEvent({ type: "game_lobby_list", query: "", lobbies: [lobby, { name: "no id" }, null] })).toEqual(
      {
        type: "game_lobby_list",
        lobbies: [
          {
            id: "l1",
            name: "friendlies",
            game: "project-plus",
            gameName: "Project+",
            players: 1,
            maxPlayers: 4,
            locked: true,
          },
        ],
      },
    );
    expect(parseServerEvent({ type: "game_lobby_list", lobbies: null })).toEqual({
      type: "game_lobby_list",
      lobbies: [],
    });
    expect(
      parseServerEvent({
        type: "game_lobby_snapshot",
        lobby,
        host_id: "u1",
        members: [
          { id: "u1", username: "host", display_name: "Host" },
          { id: "u2", username: "me" },
        ],
      }),
    ).toMatchObject({
      type: "game_lobby_snapshot",
      hostId: "u1",
      members: [
        { id: "u1", display_name: "Host" },
        { id: "u2", display_name: "me" },
      ],
    });
    expect(() => parseServerEvent({ type: "game_lobby_snapshot", lobby, members: [] })).toThrow();
    expect(
      parseServerEvent({ type: "game_lobby_closed", lobby_id: "l1", reason: "The host closed the lobby" }),
    ).toEqual({
      type: "game_lobby_closed",
      lobbyId: "l1",
      reason: "The host closed the lobby",
    });
  });
});
