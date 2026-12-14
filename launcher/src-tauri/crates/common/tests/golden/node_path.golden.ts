/**
 * Node's path module (Electron 34's Node 20.19.1, the same lib/path.js as src/tauri/bridge/node_path.js),
 * both flavours, for src/node_path.rs (crates/common): `normalize`, `isAbsolute`, `extname`,
 * `basename`, `dirname`, `resolve` of each path, `join` and `resolve` of lists, `relative` of pairs.
 * The paths are the union of those ppo-replays (tests/golden/js.golden.ts) and ppo-dolphin-base
 * (tests/golden/node_path.golden.ts) were checked with, and random lists from a fixed seed.
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/node_path.golden.ts > src-tauri/crates/common/tests/golden/node_path.json
 */
import path from "path";

import { printGolden, seededRandom } from "./_lines";

const random = seededRandom(0x9a7b);
const pick = <T>(list: T[]): T => list[Math.floor(random() * list.length)];

// ppo-replays' paths.
const REPLAYS = [
  "",
  ".",
  "..",
  "/",
  "\\",
  "//",
  "\\\\",
  "a",
  "a/b",
  "a\\b",
  "a/b/",
  "a//b",
  "./a",
  "../a",
  "a/..",
  "a/../..",
  "a/./b/../c",
  "/a/b",
  "/a/../..",
  "\\a\\b",
  "C:",
  "c:",
  "C:\\",
  "C:/",
  "C:a",
  "C:..",
  "C:\\a\\b",
  "C:/a/b/",
  "C:\\a\\..\\..\\b",
  "c:\\A\\B",
  "D:\\x",
  "D:x",
  "\\\\server\\share",
  "\\\\server\\share\\",
  "\\\\server\\share\\a\\b",
  "//server/share/a",
  "\\\\server",
  "\\\\server\\",
  "\\\\\\server\\share",
  "\\\\.\\C:\\a",
  "\\\\?\\C:\\a",
  "a:b",
  "a:b/c",
  "./C:",
  "x/C:/y",
  "C:\\Users\\player\\Documents\\Brawl Online",
  "C:\\Users\\player\\Documents\\Brawl Online\\",
  "C:\\Users\\player\\Documents\\Brawl Online\\2026-10",
  "C:\\Users\\player\\Documents\\Brawl Online (2)",
  "C:\\USERS\\PLAYER\\documents\\brawl online\\2026-10\\a.brep",
  "C:\\Users\\Ä\\İstanbul\\ΣΑΣ",
  "c:\\users\\ä\\i̇stanbul\\σας\\x",
  "/Documents/Brawl Online 🎮",
  "/Games/Brawl Online/Replays",
  "/home/p/.config/Brawl Online/User/Replays",
  "/home/p/.config/Brawl Online/User",
  "a.brep",
  "a.BREP",
  ".brep",
  "a.",
  "a..",
  "a.b.c",
  "dir.x/file",
  "dir.x\\file",
  "dir/.hidden",
  "dir/..",
  "dir/a.brep/",
  "dir\\a.brep\\\\",
  "C:a.brep",
  "C:.brep",
  "2026-10-20 1635 Room G1 - a (Mario) vs b (Link).brep",
  "C:\\r\\2026-10-20 1635 Room G1.brep",
  "/r/2026-10-20 1635 Room G1.brep",
];
// ppo-dolphin-base's paths.
const DOLPHIN = [
  "C:\\Users\\player\\AppData\\Roaming\\Brawl Online",
  "C:/Users/player/AppData/Roaming/Brawl Online/",
  "C:\\Users\\player\\..\\other\\.\\x",
  "C:foo",
  "C:foo\\..\\..\\bar",
  "D:\\Games\\Brawl\\sd.raw",
  "d:\\games\\brawl\\SD.RAW",
  "\\\\server\\share\\dir\\file.iso",
  "//server/share/dir/../x",
  "\\\\\\triple",
  "\\Windows\\System32",
  "/usr/bin",
  "relative\\path",
  "relative/path/",
  "a\\..\\..\\b",
  "..\\..\\x",
  ".\\x\\.",
  "x\\\\y//z",
  "Dolphin.exe",
  "E:\\Roms\\Wii\\SSBB=NTSC.iso",
  "E:\\Jeux\\Pokémon\\été.iso",
  "E:\\ゲーム\\ブロール.iso",
  "C:\\a\\😀\\b",
  "C:\\a b\\c d\\",
  "C:\\a\\b\\..",
  "C:\\a\\b\\..\\",
  "C:\\..",
  "con:",
  "a\\b:c",
  ".\\C:\\x",
  "C:\\Users\\İ\\x",
  "C:\\dir.with.dots\\file.tar.gz",
  "C:\\trailing.\\",
  "file",
  "dir\\",
  "\\\\.\\pipe\\x",
  "///",
  "/home/player/.config/Brawl Online",
  "/home/player/.config/Brawl Online/",
  "/a/b/../c/./d",
  "/a/b/../../../x",
  "../../x/..",
  "./x/.",
  "x//y///z",
  "/Applications/Brawl Online.app/Contents/MacOS/Dolphin",
  "/tmp/.mount_BrawlXYZ/usr/lib",
  "/home/été/ブロール.iso",
  "/a/😀/b",
  "/a b/c d/",
  "/a/b/..",
  "relative",
  "dir/",
  "C:\\not\\posix",
  "/a\\b/c",
];
// More: extensions, lone surrogates' neighbours, drive letters past Z, roots alone.
const MORE = [
  "a.b/",
  "a.b\\",
  ".",
  "..a",
  "...",
  ".a.b",
  "a/.b.",
  "C:\\.x",
  "C:\\a.b\\..",
  "[:\\x",
  "@:\\x",
  "Z:\\",
  "z:",
  "1:\\x",
  "\\\\server\\share\\.",
  "//./x",
  "\\\\?\\UNC\\s\\h\\x",
  "/..",
  "//a",
  "///a/b",
  "a/b/c/../../..",
  "C:\\a\\b\\c\\..\\..\\..\\..",
  "   ",
  " a ",
  "a\tb",
  "C:\\Program Files (x86)\\Brawl Online\\Brawl Online.exe",
  "/tmp/brawl-online-XXXXXX",
  "C:\\Users\\player\\AppData\\Local\\Temp\\brawl-online-abc123",
];

const PATHS = [...new Set([...REPLAYS, ...DOLPHIN, ...MORE])];
const PARTS = [
  "C:",
  "c:",
  "D:\\",
  "\\",
  "/",
  "..",
  ".",
  "a",
  "b c",
  "été",
  "x.iso",
  "\\\\srv\\sh",
  "",
  "a\\b",
  "a/b",
  "..\\",
  "C:x",
  "😀",
  "//",
  "/root",
  "../",
];

const pairs: [string, string][] = [];
for (let i = 0; i < 1200; i++) {
  pairs.push([pick(PATHS), pick(PATHS)]);
}
const lists: string[][] = [];
for (let i = 0; i < 600; i++) {
  lists.push(Array.from({ length: 1 + Math.floor(random() * 4) }, () => pick(PATHS)));
}
for (let i = 0; i < 600; i++) {
  lists.push(Array.from({ length: 1 + Math.floor(random() * 4) }, () => pick(PARTS)));
}
lists.push(
  ["C:\\a", "b", "..\\c"],
  ["C:\\a", "D:\\b", "c"],
  ["a", "C:\\b"],
  ["C:", "x"],
  ["Z:", "x"],
  ["\\x", "y"],
  ["//s/h", "x"],
  [],
  ["", ""],
);

const drives: Record<string, string | null> = {};
for (const letter of "ABCDEFGHIJKLMNOPQRSTUVWXYZ") {
  const value = process.env[`=${letter}:`];
  if (value !== undefined) {
    drives[`${letter}:`] = value;
  }
}

const groups: Record<string, unknown[]> = {};
for (const name of ["win32", "posix"] as const) {
  const p = path[name];
  groups[`${name}_cwd`] = [{ cwd: p.resolve(""), drives, sep: p.sep, delimiter: p.delimiter }];
  groups[`${name}_one`] = PATHS.map((x) => [
    x,
    p.normalize(x),
    p.isAbsolute(x),
    p.extname(x),
    p.basename(x),
    p.dirname(x),
    p.resolve(x),
  ]);
  groups[`${name}_pairs`] = pairs.map(([a, b]) => [a, b, p.relative(a, b)]);
  groups[`${name}_lists`] = lists.map((list) => [list, p.join(...list), p.resolve(...list)]);
}
printGolden(groups);
