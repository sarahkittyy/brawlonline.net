/**
 * common/online_games.ts, game_stages.ts, game_special.ts, items.ts, profile.ts, rulesets.ts and brawl_link.ts, for the
 * Rust files of the same names. One script, six files:
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/games.golden.ts online_games > src-tauri/crates/common/tests/golden/online_games.json
 *   (the same with game_stages, which has game_special's cases too, items, profile, rulesets and brawl_link)
 *
 * A game that is `undefined` is written "(undefined)" (JSON has no such value); null is a game the launcher doesn't know.
 */
import { findBrawlLink, isBrawlLink, parseBrawlLink } from "@common/brawl_link";
import {
  gameSpecialHelp,
  gameSpecialRow,
  gameSpecialValue,
  lCancelRules,
  mkStageClause,
  pplusSpecial,
} from "@common/game_special";
import type { GameRef } from "@common/game_stages";
import {
  gameAutoLCancel,
  gameCasualStages,
  gameCompetitiveLists,
  gameFilterOf,
  gameHazards,
  gameHiddenStages,
  gameKnownStages,
  gameOfBuild,
  gameOfRecording,
  gameStageInfo,
  gameStagePages,
  gameStages,
  HAZARDS_NONE,
  HAZARDS_PER_STAGE,
  isPPlus,
  knowsGameStages,
} from "@common/game_stages";
import {
  ITEM_FREQUENCIES,
  ITEM_SWITCH,
  ITEM_SWITCH_ITEMS,
  ITEM_SWITCH_SETTINGS,
  itemOn,
  itemsOn,
  itemsSummary,
  withAllItems,
  withItem,
} from "@common/items";
import {
  buildCatalogRelease,
  buildName,
  ONLINE_GAMES,
  onlineGame,
  rankedGameParam,
  sameGameIds,
} from "@common/online_games";
import { characterName, CHARACTERS, COUNTRIES, countryName, MAX_MAINS, SOCIAL_PLATFORMS } from "@common/profile";
import type { Ruleset } from "@common/rulesets";
import {
  BEST_OF_CHOICES,
  DEFAULT_ITEM_SWITCH,
  defaultMatchRules,
  defaultRuleset,
  MAX_BANS,
  MAX_HAZARD_STAGES,
  MAX_ITEM_FREQUENCY,
  MAX_RULESET_NAME_LEN,
  NEW_RULESET_HAZARD_STAGES,
  parseRulesetCode,
  PPLUS_COUNTERPICKS,
  PPLUS_ITEM_SWITCH,
  PPLUS_LEGAL_STAGES,
  PPLUS_STARTERS,
  RULESET_FORMAT,
  rulesetForServer,
  SPECIAL_ROWS,
  specialOn,
  stageName,
  STAMINA_TYPES,
} from "@common/rulesets";

import catalog from "../../../../../../server/config/games.json";
import { outcome, printGolden, seededRandom } from "./_lines";

const random = seededRandom(0x6a3e5);
const pick = <T>(items: readonly T[]): T => items[Math.floor(random() * items.length)];
const cp = (...codePoints: number[]): string => String.fromCodePoint(...codePoints);

type CatalogGame = { id: string; folder: string; codes?: string[] };
const CATALOG = catalog.games as CatalogGame[];
const IDS = CATALOG.map((g) => g.id);
const OTHER_IDS = ["", "gone-9.9", "some-new-mod", "PPLUS", "pplus ", "cobalt", "cobalt-1.36", "Cobalt 1.35"];

function onlineGames(): void {
  const ids: Array<string | null> = [null, ...IDS, ...OTHER_IDS];
  printGolden({
    ONLINE_GAMES: [ONLINE_GAMES],
    onlineGames: ids.map((id) => ({
      id,
      onlineGame: onlineGame(id),
      rankedGameParam: rankedGameParam(id) ?? null,
      ...(id === null
        ? {}
        : { buildCatalogRelease: buildCatalogRelease(id), buildName: buildName(id), sameGameIds: sameGameIds(id) }),
    })),
  });
}

function gameStagesFile(): void {
  const games: GameRef[] = [undefined, null, ...IDS, ...OTHER_IDS];
  const written = (game: GameRef) => (game === undefined ? "(undefined)" : game);
  const builds: Array<string | null> = [
    null,
    "",
    ":",
    ":abc",
    "Project+",
    "Project+:",
    "Project+:0123",
    "project+:0123",
    "P+Ex:00000000000000000000000000000000",
    "Cobalt:00000000000000000000000000000000",
    "rex_:00000000000000000000000000000000",
    "SomeMod:00000000000000000000000000000000",
    "SomeMod:",
    "Some:Mod:0123",
    "Jeux é:0123",
    "ComboMode+/rsbe:0123",
    "ComboMode+:0123",
    "vBrawl:0123",
    "vbrawl:0123",
    "Cobalt",
  ];
  for (const g of CATALOG) {
    for (const code of g.codes ?? []) {
      builds.push(`${g.folder}:${code}`, `${g.folder}:${code.toUpperCase()}`, `${g.folder}:${code} `);
    }
  }
  const filters: string[][] = [[], ["pplus"], [...IDS], ["gone-9.9"], ["pplus", "pplus"], ...IDS.map((id) => [id])];
  while (filters.length < 40) {
    filters.push(Array.from({ length: Math.floor(random() * 5) }, () => pick([...IDS, "gone-9.9", ""])));
  }
  const words = [
    ...SPECIAL_ROWS.flatMap((row) => [row.key, ...row.values]),
    "off",
    "",
    "Meter",
    "head",
    "camera",
    "unknown",
  ];
  printGolden({
    constants: [{ hazards: [HAZARDS_PER_STAGE, HAZARDS_NONE] }],
    games: games.map((game) => ({
      game: written(game),
      gameStages: gameStages(game),
      gameKnownStages: gameKnownStages(game),
      gameStagePages: gameStagePages(game),
      gameHiddenStages: gameHiddenStages(game),
      knowsGameStages: knowsGameStages(game),
      isPPlus: isPPlus(game),
      gameHazards: gameHazards(game),
      gameAutoLCancel: gameAutoLCancel(game),
      gameCasualStages: gameCasualStages(game),
      gameCompetitiveLists: gameCompetitiveLists(game),
      gameStageInfo: Array.from({ length: 256 }, (_, id) => gameStageInfo(game, id)).filter((s) => s !== undefined),
    })),
    builds: builds.map((gameBuild) => ({
      gameBuild,
      gameOfBuild: gameOfBuild(gameBuild),
      gameOfRecording: gameOfRecording(gameBuild),
    })),
    filters: filters.map((list) => ({ games: list, gameFilterOf: gameFilterOf(list) })),
    special: games.map((game) => ({
      game: written(game),
      pplusSpecial: pplusSpecial(game),
      lCancelRules: lCancelRules(game),
      mkStageClause: mkStageClause(game),
      words: Object.fromEntries(
        words.map((word) => [
          word,
          [
            gameSpecialValue(game, word) ?? null,
            gameSpecialHelp(game, word) ?? null,
            gameSpecialRow(game, word) ?? null,
          ],
        ]),
      ),
    })),
  });
}

function items(): void {
  const switches: number[][] = [
    [],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [...PPLUS_ITEM_SWITCH],
    [...DEFAULT_ITEM_SWITCH],
    [255, 255, 255, 255, 255, 255, 255, 255],
    [0, 1, 255, 255, 255, 255, 255, 255],
    [0, 7, 255, 255, 255, 255, 255, 255],
    [0, 30, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 1],
    [0, 0, 0, 0, 0, 0, 0, 128],
    [1],
    [0, 6],
    [0, 6, 0, 0, 0, 0, 0],
    [0, 6, 0, 0, 0, 0, 0, 0, 255, 255],
    [256, 511, 1024, 0, 0, 0, 0, 65535],
  ];
  while (switches.length < 140) {
    const length = random() < 0.85 ? 8 : Math.floor(random() * 11);
    const dense = random();
    switches.push(
      Array.from({ length }, () => {
        const roll = random();
        return roll < dense ? Math.floor(random() * 256) : roll < 0.5 ? 255 : 0;
      }),
    );
  }
  const bits = Array.from({ length: 64 }, (_, bit) => bit);
  printGolden({
    constants: [{ ITEM_SWITCH, ITEM_SWITCH_ITEMS, ITEM_SWITCH_SETTINGS, ITEM_FREQUENCIES }],
    switches: switches.map((itemSwitch) => ({
      itemSwitch,
      on: bits.filter((bit) => itemOn(itemSwitch, bit)),
      itemsOn: itemsOn(itemSwitch),
      allOn: withAllItems(itemSwitch, true),
      allOff: withAllItems(itemSwitch, false),
      withItem: [0, 7, 8, 36, 48, 49, 52, 53, 63, pick(bits), pick(bits)].map((bit) => ({
        bit,
        on: withItem(itemSwitch, bit, true),
        off: withItem(itemSwitch, bit, false),
      })),
      itemsSummary: [0, 1, 2, 6, 0.5].map((frequency) => ({ frequency, out: itemsSummary(frequency, itemSwitch) })),
    })),
  });
}

function profile(): void {
  const keys = [
    ...CHARACTERS.map((c) => c.key),
    "",
    "Mario",
    "mario ",
    "giga_bowser",
    "wario_man",
    "pokemon_trainer",
    "random",
    "é",
  ];
  const codes = [...COUNTRIES.map((c) => c.code), "", "US", "us ", "xx", "uk", "eng", "é"];
  printGolden({
    constants: [{ CHARACTERS, SOCIAL_PLATFORMS, COUNTRIES, MAX_MAINS }],
    characterName: keys.map((key) => ({ key, out: characterName(key) ?? null })),
    countryName: codes.map((code) => ({ code, out: countryName(code) ?? null })),
  });
}

function rulesets(): void {
  const CODE_PIECES = [
    "K",
    "F",
    "Q",
    "B",
    "T",
    "R",
    "k",
    "f",
    "z",
    "A",
    "y",
    "1",
    " ",
    "-",
    cp(0xff2b),
    cp(0xff46),
    cp(0xff31),
    cp(0x24c0),
    cp(0x24da),
    cp(0x1d40a),
    cp(0x1d5c4),
    cp(0x212a),
    cp(0x17f),
    cp(0xfb05),
    cp(0xfb00),
    cp(0x2113),
    cp(0x3000),
    cp(0xa0),
    cp(0x200b),
    cp(0xfeff),
    "\t",
    "\n",
    cp(0xdf),
    cp(0x43a),
    cp(0x1c4),
  ];
  const codes: string[] = [
    " kfqbtr ",
    cp(0xff2b, 0xff26, 0xff31, 0xff22, 0xff34, 0xff32),
    "",
    "KFQB",
    "KFQBTRX",
    "AFQBTR",
    "KFQ BT",
    "KFQBTR",
    "kfqbtr\n",
    `${cp(0x3000)}kfqbtr${cp(0xfeff)}`,
    `kfq${cp(0x200b)}btr`,
    `${cp(0x24c0)}FQBTR`,
    `${cp(0x212a)}FQBTR`,
    `${cp(0x17f)}FQBTR`,
    `${cp(0xfb05)}QBTR`,
    `${cp(0xfb00)}QBTR`,
    `${cp(0x1c4)}QBTR`,
    `${cp(0xdf)}QBTR`,
    "BCDFGH",
    "JKLMNP",
    "QRSTVW",
    "XZBCDF",
    "YBCDFG",
  ];
  while (codes.length < 260) {
    const length = random() < 0.7 ? 6 : Math.floor(random() * 9);
    let code = random() < 0.2 ? " " : "";
    for (let i = 0; i < length; i++) {
      code += random() < 0.65 ? pick(CODE_PIECES.slice(0, 9)) : pick(CODE_PIECES);
    }
    codes.push(code);
  }
  // Unicode 16's outlined Latin capitals (U+1CCD6..), whose NFKC form is the letter: Node 20's ICU (Unicode 15.1)
  // leaves them as they are.
  codes.push(cp(0x1cce0, 0x1ccdb, 0x1cce6, 0x1ccd7, 0x1cce9, 0x1cce7), `${cp(0x1cce0)}FQBTR`, `kfqbt${cp(0x1cce7)}`);

  const SPECIALS: unknown[] = [
    {},
    { stamina: "stamina", status: "turbo", other: "all-star" },
    { other: "meter", stamina: "300" },
    { size: "off", body: "metal", stamina: "300" },
    { size: "huge" },
    { colour: "red" },
    { size: "mini", colour: "red", speed: "fast" },
    { size: "Mini" },
    { size: "" },
    { size: null },
    { size: 1 },
    { size: true },
    { size: ["mini"] },
    {
      size: "mega",
      gravity: "heavy",
      attack: "regen",
      body: "clear",
      status: "bunny",
      speed: "wild",
      stamina: "stamina",
      other: "meter",
    },
    { stamina: "mega" },
    { speed: "turbo" },
    null,
    0,
    1,
    "stamina",
    true,
    [],
    ["stamina"],
    [{ stamina: "stamina" }],
  ];
  while (SPECIALS.length < 60) {
    const special: Record<string, unknown> = {};
    const rows = Math.floor(random() * 6);
    for (let i = 0; i < rows; i++) {
      const row = pick(SPECIAL_ROWS);
      special[random() < 0.9 ? row.key : "extra"] =
        random() < 0.7 ? pick(row.values) : pick<unknown>(["off", "", pick(pick(SPECIAL_ROWS).values), 3, null]);
    }
    SPECIALS.push(special);
  }

  // Rulesets as the page could send them: every optional key there, missing or with each kind of value, in any order.
  const OPTIONAL: Record<string, unknown[]> = {
    special: SPECIALS,
    staminaType: [1, 2, 3, 5, 0, 1.5, "1", "3", null, true, false],
    scoreDisplay: [true, false, null, 0, 1, "", "yes"],
    damageGauge: [true, false, null, 0, 1, "", "no"],
    mkStageClause: [true, false, null, 0, 1, "", "yes"],
    stockControl: [true, false],
    hazardStages: [[], [0x1f], [1, 2, 3]],
  };
  const GAMES: unknown[] = ["", "cobalt-1.35", "pplus", "vbrawl-v4", null, 0, 1, false, true, [], {}];
  const shuffled = <T>(list: T[]): T[] => {
    const out = [...list];
    for (let i = out.length - 1; i > 0; i--) {
      const j = Math.floor(random() * (i + 1));
      [out[i], out[j]] = [out[j], out[i]];
    }
    return out;
  };
  const sent: unknown[] = [
    defaultRuleset(),
    { ...defaultRuleset(), game: "" },
    { ...defaultRuleset(), game: "cobalt-1.35" },
    { game: "cobalt-1.35", ...defaultRuleset() },
    { ...defaultRuleset(), rules: {} },
    { rules: {} },
    { rules: { special: { stamina: "stamina" }, staminaType: 3 } },
    { rules: { staminaType: 3, special: { stamina: "stamina" }, style: "stock" }, name: "x" },
    { ...defaultRuleset(), unknown: { kept: true }, rules: { ...defaultMatchRules(), alsoUnknown: [1, 2] } },
    { ...defaultRuleset(), rules: null },
    { ...defaultRuleset(), rules: 0 },
    { ...defaultRuleset(), rules: 5 },
    { ...defaultRuleset(), rules: true },
    { ...defaultRuleset(), rules: false },
    { ...defaultRuleset(), rules: "" },
    { ...defaultRuleset(), rules: "stock" },
    { ...defaultRuleset(), rules: [] },
    { ...defaultRuleset(), rules: ["a", { special: 1 }] },
    {},
    { name: "no rules" },
    null,
    0,
    "ruleset",
    true,
    [],
    [{ rules: {} }],
  ];
  while (sent.length < 360) {
    const base = defaultRuleset() as unknown as Record<string, unknown>;
    const baseRules = defaultMatchRules() as unknown as Record<string, unknown>;
    const rules: Record<string, unknown> = {};
    const ruleKeys = random() < 0.5 ? Object.keys(baseRules) : shuffled(Object.keys(baseRules));
    for (const key of ruleKeys) {
      if (key in OPTIONAL) {
        if (random() < 0.75) {
          rules[key] = pick(OPTIONAL[key]);
        }
      } else if (random() < 0.95) {
        rules[key] = baseRules[key];
      }
    }
    if (random() < 0.1) {
      rules.extra = "kept";
    }
    const r: Record<string, unknown> = {};
    const keys = random() < 0.5 ? [...Object.keys(base), "game"] : shuffled([...Object.keys(base), "game"]);
    for (const key of keys) {
      if (key === "game") {
        if (random() < 0.7) {
          r.game = pick(GAMES);
        }
      } else if (key === "rules") {
        r.rules = rules;
      } else if (key === "alternateStages") {
        if (random() < 0.5) {
          r.alternateStages = random() < 0.5;
        }
      } else if (random() < 0.97) {
        r[key] = base[key];
      }
    }
    if (random() < 0.1) {
      r.players = 2;
    }
    sent.push(r);
  }

  const games: Array<string | undefined> = [undefined, "", ...IDS, "some-new-mod"];
  printGolden({
    constants: [
      {
        defaultRuleset: defaultRuleset(),
        defaultMatchRules: defaultMatchRules(),
        SPECIAL_ROWS,
        PPLUS_LEGAL_STAGES,
        numbers: [RULESET_FORMAT, MAX_RULESET_NAME_LEN, MAX_BANS, MAX_ITEM_FREQUENCY, STAMINA_TYPES, MAX_HAZARD_STAGES],
        lists: [
          BEST_OF_CHOICES,
          PPLUS_ITEM_SWITCH,
          DEFAULT_ITEM_SWITCH,
          PPLUS_STARTERS,
          PPLUS_COUNTERPICKS,
          NEW_RULESET_HAZARD_STAGES,
        ],
      },
    ],
    stageName: games.map((game) => ({ game, names: Array.from({ length: 256 }, (_, id) => stageName(id, game)) })),
    parseRulesetCode: codes.map((input) => ({ input, out: parseRulesetCode(input) })),
    specialOn: SPECIALS.map((special) => ({ special, out: specialOn(special as never) })),
    rulesetForServer: sent.map((r) => ({ r, out: outcome(() => rulesetForServer(r as Ruleset)) })),
  });
}

function brawlLink(): void {
  const SCHEMES = [
    "brawlonline",
    "brawlonline",
    "brawlonline",
    "BRAWLONLINE",
    "BrawlOnline",
    "brawlonlines",
    "slippi",
    "https",
    "",
  ];
  const AFTER = ["://", "://", "://", ":", ":/", ":///", "//", ":\\\\"];
  const TARGETS = [
    "room/create",
    "room/create",
    "room/join",
    "room/join",
    "watch",
    "watch",
    "play",
    "Room/Create",
    "ROOM/JOIN",
    "Watch",
    "PLAY",
    "room/create/",
    "room/join//",
    "play///",
    "room//create",
    "room/./create",
    "room/x/../create",
    "room:80/create",
    "user@room/create",
    "room/create/now",
    "play/now",
    "room",
    "ruleset/KFQBTR",
    "room%2Fcreate",
    "room/cr%65ate",
    "pl%61y",
    "room\\create",
    " play",
    "play ",
    "",
    "é/create",
    "watch#stream=0123456789ab",
  ];
  const PARAMS = [
    "",
    "",
    "ruleset=KFQBTR",
    "ruleset=kfqbtr",
    "ruleset=KFQBTR&private=1",
    "private=1&ruleset=KFQBTR",
    "ruleset=KFQBTR&private=true",
    "ruleset=KFQBTR&private=TRUE",
    "ruleset=KFQBTR&private=0",
    "ruleset=KFQBTR&private=",
    "ruleset=KFQBTR&private=yes",
    "private=1",
    "private=true",
    "ruleset=",
    "ruleset",
    "ruleset=KFQB",
    "ruleset=AEIOUY",
    "ruleset=%20kfqbtr%20",
    "ruleset=+kfqbtr+",
    "ruleset=%EF%BC%AB%EF%BC%A6%EF%BC%B1%EF%BC%A2%EF%BC%B4%EF%BC%B2",
    `ruleset=${cp(0xff2b, 0xff26, 0xff31, 0xff22, 0xff34, 0xff32)}`,
    "ruleset=KFQ%42TR",
    "ruleset=KFQBTR&ruleset=AAAAAA",
    "ruleset=AAAAAA&ruleset=KFQBTR",
    "ruleset=&ruleset=KFQBTR",
    "Ruleset=KFQBTR",
    "x=1&ruleset=KFQBTR&y=2",
    "ruleset=KFQBTR#private=1",
    "ruleset=KFQBTR;private=1",
    "ruleset=KFQ=BTR",
    "ruleset=%ZZKFQBTR",
    "ruleset=KFQBTR%",
    "code=KFQB",
    "code=kfqb",
    "code=KFQA",
    "code=KFQBT",
    "code=KFQ",
    "code=",
    "code=%4BFQB",
    "code=K+QB",
    `code=${cp(0x17f)}fqb`,
    `code=${cp(0xdf)}qb`,
    `code=${cp(0xfb05)}qb`,
    "code=KFQB&code=AAAA",
    "code=KFQB\n",
    "stream=0123456789ab",
    "stream=0123456789AB",
    "stream=0123456789",
    "stream=0123456789abc",
    "stream=0123456789xy",
    "stream=",
    "stream=01234567%389ab",
    "stream=0123456789ab&stream=x",
    `stream=0123456789a${cp(0x212a)}`,
    "private=1&code=KFQB&stream=0123456789ab&ruleset=KFQBTR",
  ];
  const links: string[] = [
    "brawlonline://room/create?ruleset=KFQBTR",
    "brawlonline://room/create/?ruleset=kfqbtr",
    "BRAWLONLINE://Room/Create?ruleset=KFQBTR&x=1",
    "brawlonline://room/create",
    "brawlonline://room/create?ruleset=KFQBTR&private=1",
    "brawlonline://room/create?private=true",
    "brawlonline://room/create?ruleset=KFQBTR&private=0",
    "brawlonline://room/create?ruleset=KFQBTR&private=",
    "brawlonline://room/create?ruleset=KFQB",
    "brawlonline://room/create?ruleset=AEIOUY",
    "brawlonline://room/join?code=KFQA",
    "brawlonline://room/join",
    "brawlonline://watch?stream=0123456789",
    "brawlonline://watch?stream=0123456789xy",
    "brawlonline://ruleset/KFQBTR",
    "brawlonline:",
    "https://brawlonline.net/r/KFQBTR",
    "slippi://room/create?ruleset=KFQBTR",
    "not a url",
    "brawlonline://room/join?code=KFQB",
    "brawlonline://room/join/?code=kfqb",
    "brawlonline://watch?stream=0123456789AB",
    "brawlonline://play",
    "brawlonline://play/",
    "brawlonline://play/now",
    "",
    " brawlonline://play",
    "brawlonline://play ",
    "\tbrawlonline://play\n",
    "brawl\nonline://play",
    "brawlonline:play",
    "brawlonline:/play",
    "brawlonline:///play",
    "brawlonline://play?",
    "brawlonline://play#",
    "brawlonline://play?x#y",
    "brawlonline://PLAY",
    "brawlonline://play:8080",
    "brawlonline://play:x",
    "brawlonline://[::1]/create",
    "brawlonline://room create",
    "brawlonline://ro om/create",
    "brawlonline://room/create?ruleset=KFQBTR&private=1&private=0",
    "brawlonline://room/create?private=0&private=1",
    `${cp(0x212a)}rawlonline://play`,
    `brawlonl${cp(0x130)}ne://play`,
    `brawlonl${cp(0x131)}ne://play`,
    "--brawlonline://play",
    "C:\\Program Files\\Brawl Online\\Brawl Online.exe",
    "--flag",
  ];
  while (links.length < 700) {
    const target = pick(TARGETS);
    const params = pick(PARAMS);
    links.push(`${pick(SCHEMES)}${pick(AFTER)}${target}${params || random() < 0.1 ? "?" : ""}${params}`);
  }
  // Links to the four things the launcher acts on, each with its own parameters, written every way.
  const OWN: Array<[string[], string[]]> = [
    [TARGETS.filter((t) => /^room\/+create\/*$/i.test(t)), PARAMS.filter((q) => /^(ruleset|private|x=|$)/.test(q))],
    [TARGETS.filter((t) => /^room\/+join\/*$/i.test(t)), PARAMS.filter((q) => q.startsWith("code"))],
    [TARGETS.filter((t) => /^watch\/*$/i.test(t)), PARAMS.filter((q) => q.startsWith("stream"))],
    [TARGETS.filter((t) => /^play\/*$/i.test(t)), ["", "x=1", "code=KFQB"]],
  ];
  while (links.length < 1100) {
    const [targets, params] = pick(OWN);
    const query = pick(params);
    links.push(`${pick(SCHEMES.slice(0, 5))}${pick(AFTER.slice(0, 5))}${pick(targets)}${query ? "?" : ""}${query}`);
  }
  const lines: string[][] = [
    ["Brawl Online.exe", "--flag", "brawlonline://room/create?ruleset=KFQBTR"],
    ["Brawl Online.exe", "C:\replaysa.rep"],
    [],
    ["brawlonline://play", "brawlonline://watch?stream=0123456789ab"],
    ["BRAWLONLINE://play"],
    ["--url=brawlonline://play"],
  ];
  while (lines.length < 30) {
    lines.push(
      Array.from({ length: Math.floor(random() * 5) }, () =>
        random() < 0.4 ? pick(links) : pick(["--flag", "x.brep", ""]),
      ),
    );
  }
  printGolden({
    links: links.map((link) => ({ link, isBrawlLink: isBrawlLink(link), parseBrawlLink: parseBrawlLink(link) })),
    findBrawlLink: lines.map((argv) => ({ argv, out: findBrawlLink(argv) ?? null })),
  });
}

const files: Record<string, () => void> = {
  online_games: onlineGames,
  game_stages: gameStagesFile,
  items,
  profile,
  rulesets,
  brawl_link: brawlLink,
};
files[process.argv[2]]();
