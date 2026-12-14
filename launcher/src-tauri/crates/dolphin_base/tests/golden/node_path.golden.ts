/* eslint-disable */
// Node's path module, both flavours, on the paths src/dolphin builds and on awkward ones.
import { emit, pick, rng } from "./_support";
import path from "path";

const win = [
  "", ".", "..", "C:", "C:\\", "c:/", "C:\\Users\\player\\AppData\\Roaming\\Brawl Online",
  "C:/Users/player/AppData/Roaming/Brawl Online/", "C:\\Users\\player\\..\\other\\.\\x", "C:foo", "C:foo\\..\\..\\bar",
  "D:\\Games\\Brawl\\sd.raw", "d:\\games\\brawl\\SD.RAW", "\\\\server\\share", "\\\\server\\share\\", "\\\\server\\share\\dir\\file.iso",
  "//server/share/dir/../x", "\\\\server", "\\\\\\triple", "\\", "/", "\\Windows\\System32", "/usr/bin", "relative\\path", "relative/path/",
  "a\\..\\..\\b", "..\\..\\x", ".\\x\\.", "x\\\\y//z", "Dolphin.exe", "E:\\Roms\\Wii\\SSBB=NTSC.iso", "E:\\Jeux\\Pokémon\\été.iso",
  "E:\\ゲーム\\ブロール.iso", "C:\\a\\😀\\b", "C:\\a b\\c d\\", "C:\\a\\b\\..", "C:\\a\\b\\..\\", "C:\\..", "C:..", "con:", "a:b", "a\\b:c", ".\\C:\\x",
  "C:\\Users\\İ\\x", "C:\\dir.with.dots\\file.tar.gz", "C:\\trailing.\\", "file", "dir\\", "\\\\?\\C:\\x", "\\\\.\\pipe\\x",
];
const posix = [
  "", ".", "..", "/", "//", "///", "/home/player/.config/Brawl Online", "/home/player/.config/Brawl Online/", "/a/b/../c/./d",
  "/a/b/../../../x", "a/b", "a/b/", "../x", "../../x/..", "./x/.", "x//y///z", "/Applications/Brawl Online.app/Contents/MacOS/Dolphin",
  "/tmp/.mount_BrawlXYZ/usr/lib", "/home/été/ブロール.iso", "/a/😀/b", "/a b/c d/", "/a/b/..", "relative", "dir/", "C:\\not\\posix", "/a\\b/c",
];

const random = rng(20261213);
const winParts = ["C:", "c:", "D:\\", "\\", "/", "..", ".", "a", "b c", "été", "x.iso", "\\\\srv\\sh", "", "a\\b", "a/b", "..\\", "C:x", "😀"];
const posixParts = ["/", "..", ".", "a", "b c", "été", "x.iso", "", "a/b", "../", "//", "😀", "/root"];
const combos = (parts: string[], n: number): string[][] =>
  Array.from({ length: n }, () => Array.from({ length: 1 + Math.floor(random() * 4) }, () => pick(random, parts)));

const winCwd = process.cwd();
const posixCwd = path.posix.resolve("");
const winCombos = [...win.map((p) => [p]), ...combos(winParts, 300), ["C:\\a", "b", "..\\c"], ["C:\\a", "D:\\b", "c"], ["a", "C:\\b"], ["C:", "x"], ["Z:", "x"], ["\\x", "y"], ["//s/h", "x"], [winCwd, "Online", "join-room.json"]];
const posixCombos = [...posix.map((p) => [p]), ...combos(posixParts, 300), ["/a", "b", "../c"], ["a", "/b"], ["/x", "/y", "z"]];
const single = (f: typeof path.win32, list: string[][]) =>
  [...new Set(list.map((c) => c.join(f.sep)).concat(list.map((c) => c[0])))].map((p) => ({
    path: p,
    normalize: f.normalize(p),
    dirname: f.dirname(p),
    basename: f.basename(p),
    isAbsolute: f.isAbsolute(p),
  }));
const pairs = (f: typeof path.win32, list: string[]) =>
  Array.from({ length: 400 }, () => [pick(random, list), pick(random, list)] as const).map(([from, to]) => ({
    from,
    to,
    relative: f.relative(from, to),
  }));

emit({
  win32: {
    cwd: winCwd,
    driveCwd: Object.fromEntries(Object.entries(process.env).filter(([k]) => /^=[A-Za-z]:$/.test(k))),
    join: winCombos.map((parts) => ({ parts, out: path.win32.join(...parts) })),
    resolve: winCombos.map((parts) => ({ parts, out: path.win32.resolve(...parts) })),
    single: single(path.win32, winCombos),
    relative: pairs(path.win32, win.concat(winCombos.map((c) => c.join("\\")))),
  },
  posix: {
    cwd: posixCwd,
    join: posixCombos.map((parts) => ({ parts, out: path.posix.join(...parts) })),
    resolve: posixCombos.map((parts) => ({ parts, out: path.posix.resolve(...parts) })),
    single: single(path.posix, posixCombos),
    relative: pairs(path.posix, posix.concat(posixCombos.map((c) => c.join("/")))),
  },
});
