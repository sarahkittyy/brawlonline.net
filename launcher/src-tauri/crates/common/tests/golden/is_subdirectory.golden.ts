/**
 * utils/is_subdirectory.ts on Node's path.win32 and path.posix, for src/is_subdirectory.rs and
 * src/node_path.rs:
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/is_subdirectory.golden.ts > src-tauri/crates/common/tests/golden/is_subdirectory.json
 *
 * Made on Windows (the current folder is set to the system's own, so relative paths resolve the
 * same on every PC). Drive-relative paths use only C: and drives without a folder of their own.
 */
import path from "path";

import { isSubdirectory } from "../../../../../src/utils/is_subdirectory";
import { printGolden, seededRandom } from "./_lines";

if (process.platform !== "win32") {
  throw new Error("Make this file on Windows");
}
process.chdir("C:\\Windows");

const random = seededRandom(0x51ab);
const pick = <T>(items: readonly T[]): T => items[Math.floor(random() * items.length)];

// U+0130 (capital I with a dot) is two UTF-16 units in lower case: Node then compares folder by folder.
const DOTTED_I = String.fromCharCode(0x130);
const DOTTED_I_LOWER = `i${String.fromCharCode(0x307)}`;

const fixed: [string, string][] = [
  ["C:\\Games\\Brawl Online", "C:\\Games\\Brawl Online\\Replays"],
  ["C:\\Games\\Brawl Online", "c:\\games\\brawl online\\replays"],
  ["C:\\Games\\Brawl Online", "C:\\Games\\Brawl Online"],
  ["C:\\Games\\Brawl Online", "C:\\Games\\Brawl Online\\"],
  ["C:\\Games\\Brawl Online\\", "C:\\Games\\Brawl Online\\Replays\\"],
  ["C:\\Games\\Brawl Online", "C:\\Games\\Brawl Online 2"],
  ["C:\\Games\\Brawl Online", "C:\\Games\\Brawl"],
  ["C:\\Games\\Brawl Online", "C:\\Games"],
  ["C:\\Games\\Brawl Online", "C:\\"],
  ["C:\\", "C:\\Games"],
  ["C:\\", "C:\\"],
  ["C:", "C:\\Games"],
  ["C:\\", "D:\\Games"],
  ["C:\\Games", "D:\\Games\\a"],
  ["C:/Games/Brawl Online", "C:\\Games\\Brawl Online\\Replays"],
  ["C:\\Games\\a\\..\\b", "C:\\Games\\b\\c"],
  ["C:\\Games\\b", "C:\\Games\\b\\..\\c"],
  ["C:\\Games\\b", "C:\\Games\\b\\c\\.."],
  ["C:\\Games\\b", "C:\\Games\\b\\..name"],
  ["C:\\Games\\b", "C:\\Games\\b\\...\\x"],
  ["C:\\Games\\b", "C:\\Games\\b\\.hidden"],
  ["\\\\server\\share\\a", "\\\\server\\share\\a\\b"],
  ["\\\\server\\share\\a", "\\\\SERVER\\Share\\A\\b"],
  ["\\\\server\\share", "\\\\server\\share\\a"],
  ["\\\\server\\share\\", "\\\\server\\share"],
  ["\\\\server\\share\\a", "\\\\server\\other\\a\\b"],
  ["\\\\server\\share\\a", "\\\\other\\share\\a\\b"],
  ["\\\\server\\share", "C:\\share"],
  ["\\\\?\\C:\\Games", "\\\\?\\C:\\Games\\a"],
  ["\\\\.\\pipe", "\\\\.\\pipe\\x"],
  ["//server/share/a", "//server/share/a/b"],
  ["a", "a\\b"],
  ["a", "a/b"],
  ["a", "b"],
  ["a", "a"],
  ["", "a"],
  ["a", ""],
  ["", ""],
  [".", "a"],
  [".", ".."],
  ["..", "."],
  ["..", "..\\System32"],
  ["C:foo", "C:foo\\bar"],
  ["C:foo", "C:\\Windows\\foo\\bar"],
  ["C:", "C:foo"],
  ["Q:foo", "Q:foo\\bar"],
  ["Q:foo", "Q:\\foo\\bar"],
  ["Q:", "Q:\\"],
  ["\\Games", "\\Games\\a"],
  ["/Games", "/Games/a"],
  ["\\", "\\Games"],
  ["/", "/"],
  ["/home/sam/.config/Brawl Online", "/home/sam/.config/Brawl Online/Replays"],
  ["/home/sam/.config/Brawl Online", "/home/sam/.config/brawl online/Replays"],
  ["/home/sam/.config/Brawl Online/", "/home/sam/.config/Brawl Online"],
  ["/home/sam", "/home/sam/../sam/x"],
  ["/home/sam", "/home/samuel"],
  ["/home/sam", "/home"],
  ["/home/sam", "/"],
  ["/", "/home"],
  ["/home//sam", "/home/sam///x"],
  ["/home/sam", "/home/sam/..x"],
  [
    "/Users/Sam/Library/Application Support/Brawl Online",
    "/Users/Sam/Library/Application Support/Brawl Online/User/Wii",
  ],
  ["C:\\Jeux\\Élève", "C:\\Jeux\\élève\\Replays"],
  ["C:\\Jeux\\Élève", "C:\\Jeux\\ÉLÈVE\\Replays"],
  [`C:\\${DOTTED_I}stanbul`, `C:\\${DOTTED_I}stanbul\\a`],
  [`C:\\${DOTTED_I}stanbul`, `C:\\${DOTTED_I_LOWER}stanbul\\a`],
  [`C:\\${DOTTED_I}stanbul\\a\\b`, `C:\\${DOTTED_I}stanbul\\c`],
  [`C:\\${DOTTED_I}stanbul\\a`, `C:\\${DOTTED_I}stanbul`],
  [`C:\\${DOTTED_I}stanbul`, `D:\\${DOTTED_I}stanbul\\a`],
  [`C:\\x\\${DOTTED_I}`, `C:\\x\\${DOTTED_I}\\${DOTTED_I}\\`],
  [`C:\\x\\${DOTTED_I}\\y`, `C:\\X\\${DOTTED_I}\\Y\\z`],
  ["C:\\ΟΔΟΣ", "C:\\οδος\\a"],
  ["C:\\ΟΔΟΣ", "C:\\οδοσ\\a"],
  ["C:\\Straße", "C:\\STRASSE\\a"],
  ["C:\\ゲーム", "C:\\ゲーム\\リプレイ"],
  ["C:\\😀", "C:\\😀\\😀"],
  ["/データ/ゲーム", "/データ/ゲーム/リプレイ"],
  ["C:\\Games\\a b", "C:\\Games\\a b\\c d"],
  ["C:\\Games\\a", "C:\\Games\\a\\\\b"],
  ["C:\\\\Games\\\\a", "C:\\Games\\a\\b"],
  ["C:\\Games\\a\\.", "C:\\Games\\a\\.\\b"],
  ["C:\\Games\\a", "C:\\Games\\a\\b\\..\\..\\..\\Games\\a\\c"],
  ["C:\\..\\..\\Games", "C:\\Games\\a"],
  ["c:\\", "C:\\a"],
  ["C:\\a", "c:\\A\\B"],
  ["CON", "CON\\a"],
  ["C:\\a:b", "C:\\a:b\\c"],
  ["http://example.invalid/a", "http://example.invalid/a/b"],
];

const drives = ["C:", "c:", "D:", "Q:", ""];
const seps = ["\\", "/", "\\\\"];
const names = [
  "Games",
  "games",
  "GAMES",
  "Brawl Online",
  "a",
  "A",
  "b",
  "..",
  ".",
  "",
  "é",
  "É",
  DOTTED_I,
  DOTTED_I_LOWER,
  "x.y",
  "..x",
  "ゲーム",
];

function randomPath(): string {
  const kind = random();
  const sep = pick(seps);
  let p: string;
  if (kind < 0.55) {
    const drive = pick(drives);
    p = drive + (random() < 0.85 ? sep : "");
  } else if (kind < 0.7) {
    const unc = sep === "/" ? "/" : "\\";
    p = `${unc}${unc}${pick(["server", "SERVER", "srv"])}${unc}${pick(["share", "Share", "s"])}${
      random() < 0.8 ? sep : ""
    }`;
  } else if (kind < 0.85) {
    p = "/";
  } else {
    p = "";
  }
  const depth = Math.floor(random() * 5);
  const parts: string[] = [];
  for (let i = 0; i < depth; i++) {
    parts.push(pick(names));
  }
  p += parts.join(pick(seps));
  if (random() < 0.15) {
    p += pick(seps);
  }
  return p;
}

const pairs: [string, string][] = [...fixed, ...fixed.map(([a, b]) => [b, a] as [string, string])];
for (let i = 0; i < 1500; i++) {
  const parent = randomPath();
  // Half of them: a folder made from the parent, so there are subdirectories among them.
  let dir: string;
  const how = random();
  if (how < 0.35) {
    dir = parent + pick(seps) + pick(names) + (random() < 0.3 ? pick(seps) + pick(names) : "");
  } else if (how < 0.5) {
    dir = (random() < 0.5 ? parent.toUpperCase() : parent.toLowerCase()) + pick(seps) + pick(names);
  } else {
    dir = randomPath();
  }
  pairs.push([parent, dir]);
  pairs.push([dir, parent]);
}

function answers(p: path.PlatformPath, parent: string, dir: string) {
  const relative = p.relative(parent, dir);
  return {
    resolve: p.resolve(parent),
    relative,
    isAbsolute: p.isAbsolute(dir),
    isSubdirectory: Boolean(relative) && !relative.startsWith("..") && !p.isAbsolute(relative),
  };
}

printGolden({
  // path.posix on Windows takes the current folder without its drive, with forward slashes.
  cwd: [{ win32: process.cwd(), posix: path.posix.resolve("") }],
  pairs: pairs.map(([parent, dir]) => {
    const win32 = answers(path.win32, parent, dir);
    if (win32.isSubdirectory !== isSubdirectory(parent, dir)) {
      throw new Error(`isSubdirectory is not path.win32's for ${parent} and ${dir}`);
    }
    return { parent, dir, win32, posix: answers(path.posix, parent, dir) };
  }),
});
