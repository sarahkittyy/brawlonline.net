/* eslint-disable no-irregular-whitespace */
/**
 * The files src/social writes (chat history, player.json, the ignore lists, the identity key) and what it reads back
 * from them, for crates/social (tests/golden.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/social/tests/golden/files.golden.ts > src-tauri/crates/social/tests/golden/files.json
 */
import { mkdtemp, readdir, readFile, rm, stat, writeFile } from "fs/promises";
import os from "os";
import path from "path";

import { ChatHistory, parseProof, parseStoredLine } from "../../../../../src/social/chat_history";
import {
  HIDDEN_FILE,
  IDENTITY_FILE,
  loadIdentitySeed,
  readHiddenFile,
  writeHidden,
} from "../../../../../src/social/shared_files";
import type { ChatLine } from "../../../../../src/social/types";

let seed = 77;
const rand = (n: number) => {
  seed = (seed * 1103515245 + 12345) % 2 ** 31;
  return Math.floor(seed / 65536) % n;
};
const hex = (n: number) => Array.from({ length: n }, () => "0123456789abcdef"[rand(16)]).join("");
const uid = (c: string) => `${c.repeat(8)}-${c.repeat(4)}-4${c.repeat(3)}-8${c.repeat(3)}-${c.repeat(12)}`;
const [ME, OTHER, BOB, CAROL, DAVE] = ["a", "f", "b", "c", "d"].map(uid);
const WORDS = ["hello", "ねこ", "\u{1f600}", "é", 'q"uote', "back\\slash", "tab", "<b>", "{}", "ok"];
const text = () =>
  Array.from({ length: 1 + rand(6) }, () => WORDS[rand(WORDS.length)])
    .join(" ")
    .trim();

async function tree(dir: string, rel = ""): Promise<Record<string, string>> {
  const out: Record<string, string> = {};
  for (const name of (await readdir(path.join(dir, rel))).sort()) {
    const p = rel ? `${rel}/${name}` : name;
    if ((await stat(path.join(dir, p))).isDirectory()) {
      Object.assign(out, await tree(dir, p));
    } else {
      out[p] = await readFile(path.join(dir, p), "utf8");
    }
  }
  return out;
}

async function history() {
  const dir = await mkdtemp(path.join(os.tmpdir(), "golden-history-"));
  let clock = 1_800_000_000_000;
  const opts = { chunkBytes: 600, maxBytes: 4500, maxChunks: 9 };
  const h = new ChatHistory(dir, { ...opts, now: () => clock++ });
  // What is done, in order: the Rust test does the same and must have the same files.
  const steps: unknown[] = [];
  let n = 0;
  const line = (own: boolean): ChatLine => {
    n++;
    const at = n === 3 ? 1.5 : n === 4 ? 1e21 : n === 5 ? 1e-7 : n === 6 ? -0 : 1_700_000_000_000 + n * 1000;
    const base = { id: n % 7 === 0 ? `id "${n}"` : `id-${n}`, own, text: text(), at };
    if (own || n % 3 === 0) {
      return base;
    }
    return {
      ...base,
      proof: { seq: String(1 + rand(1e6)), sig: hex(128), ...(n % 4 === 0 && { raw: `${base.text}‮ ` }) },
    };
  };
  const append = (me: string, them: string, l: ChatLine) => {
    steps.push({ append: [me, them], line: l });
    h.append(me, them, l);
  };
  const setPlayer = (me: string, them: string, player: object) => {
    steps.push({ setPlayer: [me, them], player });
    h.setPlayer(me, them, player);
  };
  for (let i = 0; i < 40; i++) {
    append(ME, [BOB, BOB, CAROL][rand(3)], line(rand(2) === 0));
  }
  setPlayer(ME, BOB, { uid: BOB, displayName: "bób", connectCode: "BO#7", main: "fox", badges: [{ icon: hex(20) }] });
  setPlayer(ME, BOB, { uid: BOB, displayName: "bob", connectCode: "BO#7", n: 1.0, f: 0.25 });
  setPlayer(ME, DAVE, { uid: DAVE, displayName: "no history" });
  for (let i = 0; i < 8; i++) {
    append(OTHER, BOB, line(false));
  }
  append(ME, "nope", line(false));
  append(ME, ME, line(false));
  setPlayer(OTHER, BOB, { uid: BOB, displayName: "x".repeat(9000) });
  await h.flush();
  const files = await tree(dir);

  // What a new launch reads from those files.
  const next = new ChatHistory(dir, { ...opts, now: () => clock++ });
  const pages: unknown[] = [];
  for (const [me, them] of [
    [ME, BOB],
    [ME, CAROL],
    [OTHER, BOB],
    [ME, DAVE],
  ]) {
    for (const limit of [1, 4, 50]) {
      const ids = (await next.page(me, them, null, () => new Set<string>(), 50)).lines.map((l) => l.id);
      const exclude = limit === 4 ? ids.filter((_, i) => i % 3 === 0) : [];
      let before: string | null = null;
      let turns = 0;
      do {
        const page = await next.page(me, them, before, () => new Set(exclude), limit);
        pages.push({ me, them, before, limit, exclude, page });
        before = page.before;
      } while (before !== null && ++turns < 12);
    }
  }
  for (const before of [
    "0:0",
    "0:1",
    "1:2",
    "00000001:000002",
    "5:0",
    "99999999:999999",
    "1:",
    ":1",
    "1:1:1",
    "-1:1",
    "1.0:1",
    "",
    " 1:1",
    "123456789:1",
    "1:1234567",
  ]) {
    pages.push({
      me: ME,
      them: BOB,
      before,
      limit: 3,
      exclude: [],
      page: await next.page(ME, BOB, before, () => new Set<string>(), 3),
    });
  }
  const conversations = [];
  for (const [me, limit] of [
    [ME, 200],
    [ME, 1],
    [OTHER, 200],
    [BOB, 200],
    ["nope", 200],
  ] as const) {
    const list = await next.conversations(me, limit);
    conversations.push({ me, limit, list: list.map((c) => ({ uid: c.uid, player: c.player ?? null, last: c.last })) });
  }
  await rm(dir, { recursive: true, force: true });
  return { opts, clock: 1_800_000_000_000, steps, files, pages, conversations };
}

function stored() {
  const sig = hex(128);
  const raws = [
    '{"i":"a","o":0,"t":"  hi   there ","a":5}',
    '{"i":"","t":"x","a":5}',
    '{"i":"a","t":"x","a":"5"}',
    '{"i":"a","t":"x","a":5.5}',
    '{"i":"a","t":"x","a":1e21}',
    '{"i":"a","t":"x","a":-0}',
    '{"i":"a","t":"x","a":null}',
    '{"i":"a","t":"x"}',
    '{"i":"a","t":"\\u202e","a":1}',
    '{"i":5,"t":"x","a":1}',
    '{"i":"a","o":1,"t":"x","a":1}',
    '{"i":"a","o":1.0,"t":"x","a":1}',
    '{"i":"a","o":"1","t":"x","a":1}',
    '{"i":"a","o":true,"t":"x","a":1}',
    '{"i":"a","o":2,"t":"x","a":1}',
    `{"i":"a","o":1,"t":"x","a":1,"q":"5","s":"${sig}"}`,
    `{"i":"a","o":0,"t":"x","a":1,"q":"5","s":"${sig}"}`,
    `{"i":"a","t":"x","a":1,"q":"5","s":"${sig}","r":"x\\u202e"}`,
    `{"i":"a","t":"x","a":1,"q":"5","s":"${sig}","r":""}`,
    `{"i":"a","t":"x","a":1,"q":"5","s":"${sig}","r":null}`,
    `{"i":"a","t":"x","a":1,"q":"5","s":"${sig}","r":5}`,
    `{"i":"a","t":"x","a":1,"q":"5","s":"${sig}","r":"${"é".repeat(150)}"}`,
    `{"i":"a","t":"x","a":1,"q":"5","s":"${sig}","r":"${"é".repeat(151)}"}`,
    `{"i":"a","t":"x","a":1,"q":5,"s":"${sig}"}`,
    `{"i":"a","t":"x","a":1,"q":"05","s":"${sig}"}`,
    `{"i":"a","t":"x","a":1,"q":"0","s":"${sig}"}`,
    `{"i":"a","t":"x","a":1,"q":"9007199254740991","s":"${sig}"}`,
    `{"i":"a","t":"x","a":1,"q":"9007199254740992","s":"${sig}"}`,
    `{"i":"a","t":"x","a":1,"q":"9007199254740993","s":"${sig}"}`,
    `{"i":"a","t":"x","a":1,"q":"12345678901234567","s":"${sig}"}`,
    `{"i":"a","t":"x","a":1,"q":"5","s":"${sig.toUpperCase()}"}`,
    `{"i":"a","t":"x","a":1,"q":"5","s":"${sig.slice(2)}"}`,
    `{"i":"a","t":"x","a":1,"q":"5"}`,
    `{"i":"a","t":"x","a":1,"s":"${sig}"}`,
    `{"i":"${"i".repeat(64)}","t":"x","a":1}`,
    `{"i":"${"i".repeat(65)}","t":"x","a":1}`,
    `{"i":"${"\u{1f600}".repeat(32)}","t":"x","a":1}`,
    `{"i":"${"\u{1f600}".repeat(33)}","t":"x","a":1}`,
    `{"i":"a","t":"${"a ".repeat(600)}","a":1}`,
    `{"i":"a","t":"${" ".repeat(1023)}ab","a":1}`,
    `{"i":"a","t":"${" ".repeat(1024)}ab","a":1}`,
    // The cut at 1024 falls inside a character.
    `{"i":"a","t":"${" ".repeat(1023)}\u{1f600}","a":1}`,
    `{"i":"a","t":"${" ".repeat(1022)}\u{1f600}","a":1}`,
    ' {"i":"a","t":"x","a":1} \r',
    '﻿{"i":"a","t":"x","a":1}',
    '[{"i":"a","t":"x","a":1}]',
    '["a"]',
    "null",
    "5",
    '"x"',
    "not json",
    '{"i":"tr',
    '{"i":"a","t":"x","a":1,"i":"b"}',
    '{"i":"a","t":"x","a":1}{"i":"b","t":"y","a":2}',
  ];
  return raws.map((raw) => ({ raw, line: parseStoredLine(raw) ?? null }));
}

function proofs() {
  const sig = hex(128);
  const cases: unknown[][] = [
    ["1", sig],
    ["1", sig, "raw"],
    ["1", sig, null],
    ["1", sig, 5],
    ["1", sig, ""],
    ["1", sig, "x".repeat(300)],
    ["1", sig, "x".repeat(301)],
    ["1", sig, "ね".repeat(100)],
    ["1", sig, "ね".repeat(101)],
    [1, sig],
    ["", sig],
    ["1e3", sig],
    [" 1", sig],
    ["1", `${sig}00`],
    ["1", null],
    [null, sig],
    ["1"],
    [],
    ["1234567890123456", sig],
    ["9999999999999999", sig],
  ];
  return cases.map((args) => ({ args, proof: parseProof(args[0], args[1], args[2]) ?? null }));
}

async function hidden() {
  const dir = await mkdtemp(path.join(os.tmpdir(), "golden-hidden-"));
  const many = Array.from({ length: 520 }, () => `${hex(8)}-${hex(4)}-${hex(4)}-${hex(4)}-${hex(12)}`);
  const writes = [];
  for (const uids of [[], [CAROL, BOB, "junk", BOB], [DAVE], many, [BOB.toUpperCase(), ` ${BOB}`, BOB]]) {
    await writeHidden(dir, uids);
    writes.push({
      uids,
      file: await readFile(path.join(dir, HIDDEN_FILE), "utf8"),
      read: await readHiddenFile(dir, HIDDEN_FILE),
    });
  }
  const reads = [];
  const contents = [
    JSON.stringify({ hidden: [BOB, 5, "x", CAROL, BOB, null] }),
    JSON.stringify({ hidden: many }),
    JSON.stringify({ hidden: { 0: BOB } }),
    JSON.stringify({ hidden: BOB }),
    JSON.stringify([BOB]),
    JSON.stringify({ Hidden: [BOB] }),
    `{"hidden":["${BOB}"],"hidden":["${CAROL}"]}`,
    `﻿{"hidden":["${BOB}"]}`,
    ` {"hidden" : ["${BOB}"]}\r\n`,
    "{",
    "",
    "null",
    "5",
    '"hidden"',
    `{"hidden":["${BOB}"]}${" ".repeat(64 * 1024)}`,
  ];
  for (const content of contents) {
    await writeFile(path.join(dir, "list.json"), content);
    reads.push({ content, read: await readHiddenFile(dir, "list.json") });
  }
  reads.push({ content: null, read: await readHiddenFile(dir, "none.json") });
  await rm(dir, { recursive: true, force: true });
  return { writes, reads };
}

async function identity() {
  const good = hex(64);
  const contents = [
    `${good}\n`,
    good,
    `${good.toUpperCase()}\r\n`,
    `${good} \n \r\n`,
    ` ${good}\n`,
    `${good}\n${good}\n`,
    `${good.slice(1)}\n`,
    `${good}0\n`,
    `${good.slice(0, 62)}zz\n`,
    `﻿${good}\n`,
    `${good}${"\n".repeat(192)}`,
    `${good}${"\n".repeat(193)}`,
    `${good}\t\n`,
    "",
    "garbage",
  ];
  const out = [];
  for (const content of contents) {
    const dir = await mkdtemp(path.join(os.tmpdir(), "golden-identity-"));
    await writeFile(path.join(dir, IDENTITY_FILE), content);
    const seedHex = Buffer.from(await loadIdentitySeed(dir)).toString("hex");
    const bad = await readFile(path.join(dir, `${IDENTITY_FILE}.bad`), "utf8").catch(() => null);
    const now = await readFile(path.join(dir, IDENTITY_FILE), "utf8");
    // Kept: the seed is the file's. Else a new one was made and written as 64 hex digits and a newline.
    out.push({
      content,
      kept: bad === null,
      seed: bad === null ? seedHex : null,
      bad,
      written: now === `${seedHex}\n`,
    });
    await rm(dir, { recursive: true, force: true });
  }
  return out;
}

void (async () => {
  // eslint-disable-next-line no-console
  console.log(
    JSON.stringify(
      {
        history: await history(),
        stored: stored(),
        proofs: proofs(),
        hidden: await hidden(),
        identity: await identity(),
      },
      null,
      1,
    ),
  );
})();
