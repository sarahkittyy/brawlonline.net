/* eslint-disable */
// sd_listing.ts: DolphinTool sdcompare's answers read, checkRoomCard's question, and readSdListing /
// compareSdListing running a stand-in DolphinTool (fake_dolphin_tool.js through `node` and NODE_OPTIONS).
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { checkRoomCard, compareSdListing, parseSdCompare, readSdListing } from "../../../../../src/dolphin/mods/sd_listing";

const random = rng(53);
const message = (err: unknown) => (err instanceof Error ? err.message : String(err));

// Answers read.
const TEXTS = [
  "",
  " ",
  "null",
  "[]",
  "{}",
  "1",
  '"x"',
  "Error: the listing is of another card",
  '{"bytes":1966080,"files":31,"filesKnown":true,"names":["REX_\\/PF\\/MOVIE\\/OPMovie.thp"]}\n',
  '{"bytes":10,"files":0,"filesKnown":false,"names":[]}',
  '{"bytes":"1","files":2,"names":[]}',
  '{"bytes":1,"files":"2","names":[]}',
  '{"bytes":1,"files":2,"names":{}}',
  '{"bytes":1,"files":2}',
  '{"bytes":1,"files":2,"names":[1,null,"a",{"x":1},["b"],"c",true]}',
  '{"bytes":1.5,"files":-0,"names":[],"filesKnown":0}',
  '{"bytes":1,"files":2,"names":[],"filesKnown":null}',
  '{"bytes":1,"files":2,"names":[],"filesKnown":"false"}',
  '{"bytes":1,"files":2,"names":[],"filesKnown":false,"filesKnown":true}',
  '{"bytes":1,"bytes":2,"files":3,"names":["\\u00e9","\\ud83d\\ude00"]}',
  '\ufeff{"bytes":1,"files":2,"names":[]}',
  '\u00a0{"bytes":1,"files":2,"names":[]}\u2028',
  '{"bytes":1e400,"files":2,"names":[]}',
  '{"bytes":1,"files":2,"names":[]} x',
  '{"bytes":1,"files":2,"names":[],}',
  '{"__proto__":1,"bytes":1,"files":2,"names":[]}',
  JSON.stringify({ bytes: 3, files: 4, names: Array.from({ length: 60 }, (_, i) => `n${i}`) }),
  JSON.stringify({ bytes: 3, files: 4, names: Array.from({ length: 60 }, (_, i) => (i % 3 ? `n${i}` : i)) }),
];
for (let i = 0; i < 80; i++) {
  const v: Record<string, unknown> = {};
  for (const k of ["bytes", "files", "names", "filesKnown", "other"]) {
    if (random() < 0.85) {
      v[k] = pick(random, [0, 1, 123456789, -5, 0.25, "7", null, true, false, [], ["a"], ["a", 2, "b"], {}]);
    }
  }
  TEXTS.push(JSON.stringify(v));
}
const answers = TEXTS.map((t) => ({ text: t, out: parseSdCompare(t) }));

// The question.
const A = "a".repeat(64);
const B = "b".repeat(64);
type F = "null" | "listing" | "throws" | "empty-throw";
type C = "differs" | "zero" | "throws" | "unknown-kind";
const differs = { kind: "differs" as const, bytes: 2097152, files: 31, names: ["rex_/a.pac"], filesKnown: true };

async function main() {
  const checks: unknown[] = [];
  for (const own of [A, null, "", B]) {
    for (const room of [A, "", B]) {
      for (const f of ["null", "listing", "throws", "empty-throw"] as F[]) {
        for (const c of ["differs", "zero", "throws"] as C[]) {
          const logs: string[] = [];
          const calls: string[] = [];
          const result = await checkRoomCard({
            ownRoot: own,
            roomRoot: room,
            fetchListing: async () => {
              calls.push("fetch");
              if (f === "throws") throw new Error("network");
              if (f === "empty-throw") throw new Error("");
              return f === "null" ? null : new Uint8Array([9, 9]);
            },
            compare: async (listing) => {
              calls.push(`compare ${[...listing].join(",")}`);
              if (c === "throws") throw new Error("Error: the listing is of another card");
              return c === "zero" ? { ...differs, bytes: 0, files: 0, names: [] } : differs;
            },
            log: (m) => logs.push(m),
          });
          checks.push({ own, room, fetch: f, compare: c, result, calls, logs });
        }
      }
    }
  }

  // The tool.
  const fake = path.resolve(__dirname, "fake_dolphin_tool.js");
  process.env.NODE_OPTIONS = `--require "${fake.replace(/\\/g, "/")}"`;
  const tmp = os.tmpdir();
  const mask = (t: string) => t.replace(/brawl-online-sd-(room-)?listing-[0-9a-f-]{36}\.bin/g, "brawl-online-sd-$1listing-<uuid>.bin").split(tmp).join("<tmp>");
  const scratch = () => fs.readdirSync(tmp).filter((n) => n.startsWith("brawl-online-sd-")).length;
  const before = scratch();
  const tools: unknown[] = [];
  for (const mode of ["root", "nolisting", "badroot", "shortroot", "fail-err", "fail-out", "fail-none"]) {
    try {
      const r = await readSdListing("node", mode, "C:\\User Folder\\é");
      tools.push({ call: "read", mode, root: r.root, listing: mask(Buffer.from(r.listing).toString("latin1")) });
    } catch (err) {
      tools.push({ call: "read", mode, error: mask(message(err)), code: (err as any)?.code ?? null });
    }
  }
  for (const mode of ["answer", "many", "zero", "junk", "refuse"]) {
    for (const listing of [new Uint8Array([1, 2, 3]), new Uint8Array([0]), new Uint8Array(0)]) {
      try {
        const r = await compareSdListing("node", mode, "C:\\User Folder\\é", listing, B);
        tools.push({ call: "compare", mode, listing: [...listing], result: r });
      } catch (err) {
        tools.push({ call: "compare", mode, listing: [...listing], error: mask(message(err)) });
      }
    }
  }
  const missing = path.join(tmp, "no-such-tool", "DolphinTool.exe");
  for (const call of ["read", "compare"]) {
    try {
      if (call === "read") await readSdListing(missing, "root", "u");
      else await compareSdListing(missing, "answer", "u", new Uint8Array([1]), A);
    } catch (err) {
      tools.push({ call, mode: "missing", error: mask(message(err)), code: (err as any)?.code ?? null });
    }
  }
  delete process.env.NODE_OPTIONS;
  emit({ answers, checks, tools, scratchLeft: scratch() - before });
}

main();
