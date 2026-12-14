/* eslint-disable no-console */
/**
 * own_replay_folder.ts for folders made here (a replay in the folder, one and two levels down,
 * names in other cases, a folder named as a replay, nothing) with the replay folders listed in
 * many ways, and replay_marks.ts for seeded highlights, clips and manual clips.
 *
 * The folder the trees are made in is written "<tmp>": each side makes the trees in its own. The
 * folders' answers are Windows' (made there, where a path's case does not matter): the Rust test of
 * them runs on Windows only.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/folders.golden.ts > src-tauri/crates/replays/tests/golden/folders.json
 */
import { replayMarks, requestMarks } from "@replays/highlights/replay_marks";
import type { ManualClip, ReplayHighlights } from "@replays/highlights/types";
import { ownReplayFolder, withOwnReplayFolder } from "@replays/own_replay_folder";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "fs";
import os from "os";
import path from "path";

import { encode, rng, write } from "./_lib";

/** A tree: the files of a netplay User folder ("/" between the parts; one ending in "/" is a folder). */
const TREES: Record<string, string[]> = {
  none: [],
  "no folder": ["Config/Dolphin.ini"],
  empty: ["Replays/"],
  straight: ["Replays/game.brep"],
  "upper case": ["Replays/GAME.BREP"],
  "mixed case": ["Replays/2026-10/Game.BrEp"],
  monthly: ["Replays/2026-10/2026-10-21 2102 Ranked G1 - a (Mario) vs b (Marth).brep"],
  "second month": ["Replays/2026-10/notes.txt", "Replays/2026-11/", "Replays/2026-12/a.brep"],
  "two levels down": ["Replays/2026/10/a.brep"],
  "other files": ["Replays/a.brep.txt", "Replays/brep", "Replays/2026-10/a.slp", "Replays/2026-10/a.bre"],
  "a folder named as a replay": ["Replays/a.brep/", "Replays/2026-10/b.brep/"],
  "a folder named as a replay with one": ["Replays/a.brep/b.brep"],
  "only the name": ["Replays/.brep"],
  "a file named Replays": ["Replays"],
  "another case": ["replays/a.brep"],
};

/** The replay folders listed: "<tmp>" is the tree's folder, "<user>" its User folder, "<root>" its drive. */
const LISTED: [string, string[]][] = [
  ["<tmp>/Documents/Brawl Online", []],
  ["<tmp>/Documents/Brawl Online", ["D:\\more", "<tmp>/other"]],
  ["<user>/Replays", []],
  ["<user>/Replays/", []],
  ["<user>/REPLAYS", []],
  ["<user>/Replays/2026-10", []],
  ["<user>/Replays (2)", []],
  ["<user>/Replay", []],
  ["<user>", []],
  ["<user>/", []],
  ["<user>/x/..", []],
  ["<tmp>", []],
  ["<tmp>/user", []],
  ["<tmp>/Use", []],
  ["<tmp>/Documents", ["<user>/Replays"]],
  ["<tmp>/Documents", ["<tmp>/a", "<USER>/replays/"]],
  ["<tmp>/Documents", ["<tmp>/a", "<user>/Replays/2026-10"]],
  ["", []],
  ["relative", ["."]],
  ["<root>", ["E:\\", "D:\\more"]],
  ["<tmp>/..", []],
];

function make(root: string, files: string[]) {
  for (const file of files) {
    const full = path.join(root, ...file.split("/"));
    if (file.endsWith("/")) {
      mkdirSync(full, { recursive: true });
    } else {
      mkdirSync(path.dirname(full), { recursive: true });
      writeFileSync(full, "");
    }
  }
}

async function folders() {
  const out: unknown[] = [];
  const dir = mkdtempSync(path.join(os.tmpdir(), "ppo-own-golden-"));
  try {
    let n = 0;
    for (const [tree, files] of Object.entries(TREES)) {
      const tmp = path.join(dir, `t${n++}`);
      const user = path.join(tmp, "User");
      make(user, files);
      const real = (p: string) =>
        p
          .replace("<user>", user)
          .replace("<USER>", user.toUpperCase())
          .replace("<tmp>", tmp)
          .replace("<root>", path.parse(tmp).root)
          .split("/")
          .join(p.startsWith("<") ? path.sep : "/");
      const shown = (p: string) => (p.startsWith(tmp) ? `<tmp>${p.slice(tmp.length)}`.split(path.sep).join("/") : p);
      const answers: unknown[] = [];
      for (const [root, extra] of LISTED) {
        const result = await withOwnReplayFolder(user, real(root), extra.map(real));
        answers.push(result === null ? null : result.map(shown));
      }
      out.push({ tree, files, own: shown(ownReplayFolder(user)), answers });
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  return out;
}

const NUMBERS = [
  "0",
  "-0",
  "1",
  "10",
  "10.5",
  "70",
  "600",
  "1200",
  "-1",
  "-5",
  "NaN",
  "Infinity",
  "-Infinity",
  "1e21",
  "0.1",
];
const PATHS = ["C:/r/a.brep", "C:/r/b.brep", "C:/r/A.brep", ""];

async function marks() {
  const out: unknown[] = [];
  for (let seed = 1; seed <= 120; seed++) {
    const r = rng(seed);
    const whole = () => r.int(40) * 30 - 60;
    const pairs = (n: number) =>
      Array.from({ length: n }, (): [number, number] => {
        const start = whole();
        return [start, r.chance(0.2) ? start - r.int(50) : start + r.int(600)];
      });
    // Sometimes more than Dolphin takes.
    const highlights = pairs(seed % 40 === 0 ? 420 + r.int(200) : r.int(12));
    const clips = pairs(r.int(8));
    const manual = Array.from({ length: r.int(12) }, () => {
      const start = r.chance(0.5) ? String(whole()) : r.pick(NUMBERS);
      const end = r.chance(0.5) ? String(Number(start) + r.int(900)) : r.pick(NUMBERS);
      return { path: r.pick(PATHS), startFrame: start, endFrame: end };
    });
    const found = (list: [number, number][], listClips: [number, number][]) =>
      ({
        highlights: list.map(([startFrame, endFrame]) => ({ startFrame, endFrame })),
        clips: listClips.map(([startFrame, endFrame]) => ({ startFrame, endFrame })),
      } as unknown as ReplayHighlights);
    const manualClips = manual.map(
      (m) => ({ path: m.path, startFrame: Number(m.startFrame), endFrame: Number(m.endFrame) } as ManualClip),
    );
    // Which of the paths asked for can't be read.
    const asked = Array.from({ length: 1 + r.int(5) }, () => r.pick(PATHS));
    const damaged = PATHS.filter(() => r.chance(0.25));
    out.push({
      name: `seed ${seed}`,
      highlights,
      clips,
      manual,
      asked,
      damaged,
      one: encode(replayMarks(PATHS[0], found(highlights, clips), manualClips)),
      none: encode(replayMarks(PATHS[1], null, manualClips)),
      request: encode(
        await requestMarks(
          asked,
          async (p) => {
            if (damaged.includes(p)) {
              throw new Error("damaged");
            }
            // Each replay's own: the same lists a little later.
            const shift = PATHS.indexOf(p) * 7;
            return found(
              highlights.map(([a, b]) => [a + shift, b + shift]),
              clips.map(([a, b]) => [a + shift, b + shift]),
            );
          },
          manualClips,
        ),
      ),
    });
  }
  return out;
}

async function main() {
  write({ folders: await folders(), listed: LISTED, marks: await marks() });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
