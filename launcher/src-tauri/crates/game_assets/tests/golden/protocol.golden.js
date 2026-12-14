/* eslint-disable */
/**
 * What the launcher's own Electron answers on game-asset://cache/ (game_assets/protocol.ts): the real
 * handler, registered as the launcher registers it, over a made-up cache folder, asked from the main
 * process (net.fetch) and from a page of the scheme (fetch) for many addresses: files of every kind
 * the cache holds and many it does not, missing ones, folders, addresses that try to leave the
 * folder, encoded ones, other hosts. And what resolveSchemePath gives for addresses as written (no
 * browser in between).
 *
 *   cd launcher
 *   node_modules/electron/dist/electron.exe src-tauri/crates/game_assets/tests/golden/protocol.golden.js <an empty scratch folder>
 *   copy <scratch>/protocol.json src-tauri/crates/game_assets/tests/golden/protocol.json
 *
 * Nothing is written outside the scratch folder: userData is moved there first. The scratch folder's
 * path is "<tmp>" in the file, its drive "<drive>", the current folder "<cwd>". Made on Windows.
 */
const { app, protocol, net, BrowserWindow } = require("electron");
const crypto = require("crypto");
const fs = require("fs");
const path = require("path");
const { execFileSync } = require("child_process");

const scratch = path.resolve(process.argv[2] || "");
if (!process.argv[2] || !fs.existsSync(scratch)) {
  console.error("electron protocol.golden.js <an empty scratch folder>");
  app.exit(2);
}
app.setPath("userData", path.join(scratch, "userData"));
app.setPath("sessionData", path.join(scratch, "userData"));
app.setAppLogsPath(path.join(scratch, "logs"));

const launcher = path.resolve(__dirname, "../../../../..");
require(path.join(launcher, "node_modules/ts-node")).register({
  transpileOnly: true,
  project: path.join(launcher, "tsconfig.json"),
});
const {
  GAME_ASSET_SCHEME_PRIVILEGES,
  handleGameAssetProtocol,
  resolveAssetPath,
  resolveSchemePath,
} = require(path.join(launcher, "src/game_assets/protocol.ts"));

// As main/app_scheme.ts registerPrivilegedSchemes does, before the app is ready.
protocol.registerSchemesAsPrivileged([GAME_ASSET_SCHEME_PRIVILEGES]);

const sha256 = (b) => crypto.createHash("sha256").update(b).digest("hex");
const drive = scratch.slice(0, 2);
const slashed = scratch.split(path.sep).join("/");
/** The scratch folder's path in the ways an address can write it, and each one's name in the golden file. */
const FORMS = [
  [scratch, "<tmp>"],
  [slashed, "<tmp/>"],
  [scratch.toUpperCase(), "<TMP>"],
  [slashed.toUpperCase(), "<TMP/>"],
  [slashed.replace(/\//g, "%2f").replace(":", "%3a"), "<tmp%2f>"],
  [slashed.replace(/\//g, "%5c"), "<tmp%5c>"],
  [process.cwd(), "<cwd>"],
];
const scrub = (s) => (typeof s === "string" ? FORMS.reduce((t, [real, name]) => t.split(real).join(name), s) : s);
/** An address of the list below with the real paths in it. */
const fill = (s) =>
  FORMS.reduce((t, [real, name]) => t.split(name).join(real), s)
    .split("<drive>")
    .join(drive);
/** What the handler saw, written as the address that was asked for is. */
const scrubSeen = (written, s) =>
  written.includes("<drive>") ? scrub(s).split(`cache/${drive}`).join("cache/<drive>") : scrub(s);

// --- the cache folder ----------------------------------------------------------------------------
const root = path.join(scratch, "cache root");
const cacheDir = path.join(root, "theme");

/** Bytes from a seed. */
function noise(n, seed) {
  const b = Buffer.alloc(n);
  let x = seed >>> 0;
  for (let i = 0; i < n; i++) {
    x = (Math.imul(x, 1664525) + 1013904223) >>> 0;
    b[i] = x >>> 24;
  }
  return b;
}
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC56t6BAAAAEklEQVR42mP8z8DwnwEIGGEMAB0BAgF0KZcGAAAAAElFTkSuQmCC",
  "base64",
);
function wavHeader(samples) {
  const data = { length: samples * 2 };
  const header = Buffer.alloc(44);
  header.write("RIFF", 0);
  header.writeUInt32LE(36 + data.length, 4);
  header.write("WAVEfmt ", 8);
  header.writeUInt32LE(16, 16);
  header.writeUInt16LE(1, 20);
  header.writeUInt16LE(1, 22);
  header.writeUInt32LE(8000, 24);
  header.writeUInt32LE(16000, 28);
  header.writeUInt16LE(2, 32);
  header.writeUInt16LE(16, 34);
  header.write("data", 36);
  header.writeUInt32LE(data.length, 40);
  return header;
}
const wav = (samples) => Buffer.concat([wavHeader(samples), noise(samples * 2, 7)]);
const TTF = Buffer.concat([Buffer.from([0, 1, 0, 0, 0, 4, 0, 0x40]), noise(600, 3)]);
const text = (n) => Buffer.from("plain words, nothing else. ".repeat(Math.ceil(n / 27)).slice(0, n));
const at = (b, pos, byte) => {
  const c = Buffer.from(b);
  c[pos] = byte;
  return c;
};

/** [path in the cache, bytes, time of the file in ms]. Times of every kind a file can have. */
const T0 = Date.UTC(2026, 11, 14, 3, 9, 18);
const files = [];
const put = (rel, bytes, mtimeMs = T0, tail = null) =>
  files.push([rel, Buffer.isBuffer(bytes) ? bytes : Buffer.from(bytes), mtimeMs, tail]);
/** A long file: `head`, then `noise(...tail)` (written into the golden file as that). */
const putLong = (rel, head, tail, mtimeMs = T0) => put(rel, Buffer.concat([head, noise(...tail)]), mtimeMs, tail);
// What the cache holds.
put("manifest.json", JSON.stringify({ schemaVersion: 1, name: "ポケモン" }, null, 2));
// (The page the addresses are also asked from.)
put("page.html", "<!doctype html><title>page</title>");
put("sources.json", JSON.stringify({ version: 1 }), T0 + 999);
put("textures/button.png", PNG, Date.UTC(2000, 1, 29, 0, 0, 0));
putLong("textures/background.png", PNG, [70000, 5], Date.UTC(1999, 11, 31, 23, 59, 59) + 500);
put("fonts/menuFont.ttf", TTF, Date.UTC(2038, 0, 19, 3, 14, 8));
put("sounds/invite.wav", wav(4000), Date.UTC(2026, 0, 1, 0, 0, 0) + 1);
putLong("sounds/chat-message.wav", wavHeader(100000), [200000, 7]);
put("stocks/mario.png", PNG);
put("items/0.png", PNG);
put("stages/1.png", PNG);
put("games/rex/card.json", JSON.stringify({ path: "x", size: 1, mtimeMs: 2, stages: {} }, null, 2));
put("games/rex/stages/41.png", PNG);
// Names.
put("name with spaces.png", PNG);
put("ポケモン.png", PNG);
put("100%.png", PNG);
put("a#b.png", PNG);
put("a+b;c=d,e&f@g!h$i'j(k)l[m]n{o}p~q^r`s.png", PNG);
put("UPPER.PNG", PNG);
put("deep/er/and/deeper/x.png", PNG);
put("textures.png/inside.txt", "a folder named like a file");
// Endings, with what a file of each could hold.
const ENDINGS =
  "png apng jpg jpeg jfif gif webp avif bmp ico svg svgz tif tiff xbm " +
  "wav mp3 flac ogg oga opus weba m4a mp4 m4v webm ogv ogm mpeg mpg " +
  "ttf otf woff woff2 eot ttc " +
  "json js mjs css html htm shtml xhtml xml xsl csv txt text log md ini yaml map vtt ics sh " +
  "bin exe com dll dat raw pac brres arc brfnt brsar sawnd rel gct iso dol " +
  "pdf zip gz tgz tar rar 7z crx epub wasm swf doc docx xls xlsx ppt pptx rtf apk eml lnk url";
for (const ending of ENDINGS.split(" ")) {
  put(`types/text.${ending}`, text(40));
  put(`types/binary.${ending}`, noise(64, 11));
}
put("types/UPPER.JSON", "{}");
put("types/Mixed.WaV", wav(10));
put("types/two.tar.gz", noise(40, 1));
put("types/two.json.gz", noise(40, 1));
put("types/two.user.js", "x");
put("types/two.longer.gz", "x");
put("types/two.png.txt", PNG);
put("types/two.txt.png", "words");
put("types/.json", "{}");
put("types/.hidden", "words");
put("types/dots...png", PNG);
put("types/x.unknownending", "words");
put("types/x.png2", PNG);
put("types/x.ｐｎｇ", PNG);
// No ending: the bytes decide.
put("sniff/empty", "");
put("sniff/text", text(40));
put("sniff/text-long", text(5000));
put("sniff/binary-first", at(text(40), 0, 0));
put("sniff/binary-1023", at(text(5000), 1023, 1));
put("sniff/binary-1024", at(text(5000), 1024, 1));
put("sniff/tab-newline-formfeed-escape", Buffer.from("a\tb\nc\rd\fe\x1bf"));
for (const byte of [0, 1, 7, 8, 9, 10, 11, 12, 13, 14, 26, 27, 28, 31, 32, 127, 128, 255]) {
  put(`sniff/byte-${byte}`, at(text(20), 10, byte));
}
put("sniff/bom-utf8-binary", Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), noise(40, 2)]));
put("sniff/bom-utf16le", Buffer.concat([Buffer.from([0xff, 0xfe]), noise(40, 2)]));
put("sniff/bom-utf16be", Buffer.concat([Buffer.from([0xfe, 0xff]), noise(40, 2)]));
put("sniff/png", PNG);
put("sniff/png-cut", PNG.subarray(0, 7));
put("sniff/gif87", Buffer.concat([Buffer.from("GIF87a"), noise(20, 1)]));
put("sniff/gif89", "GIF89a and words");
put("sniff/jpeg", Buffer.concat([Buffer.from([0xff, 0xd8, 0xff, 0xe0]), noise(20, 1)]));
put("sniff/bmp", "BM and words");
put("sniff/pdf", "%PDF-1.4 words");
put("sniff/postscript", "%!PS-Adobe-3.0 words");
put("sniff/script", "#!/bin/sh\necho");
put("sniff/percent-bang", "%! words");
put("sniff/from", "From someone");
put("sniff/gt-from", ">From someone");
put("sniff/gzip", Buffer.concat([Buffer.from([0x1f, 0x8b, 0x08]), noise(20, 1)]));
put("sniff/tiff-ii", "II* words");
put("sniff/tiff-i-i", "I I words");
put("sniff/tiff-mm", Buffer.concat([Buffer.from("MM\0*"), noise(8, 1)]));
put("sniff/id3", "ID3 words");
put("sniff/webp", "RIFFxxxxWEBPVP8 words");
put("sniff/riff-wave", wav(10));
put("sniff/webm", Buffer.concat([Buffer.from([0x1a, 0x45, 0xdf, 0xa3]), noise(8, 1)]));
put("sniff/zip", Buffer.concat([Buffer.from("PK\x03\x04", "latin1"), noise(8, 1)]));
put("sniff/rar", Buffer.concat([Buffer.from("Rar!\x1a\x07\x00", "latin1"), noise(8, 1)]));
put("sniff/exe", "MZ words");
put("sniff/realaudio", ".RMF words");
put("sniff/asf", Buffer.from("3026b2758e66cf11a6d900aa0062ce6c00", "hex"));
put("sniff/metafile", Buffer.from("d7cdc69a00", "hex"));
put("sniff/html", "<!DOCTYPE html><html><body>x</body></html>");
put("sniff/html-spaces", "  \n<html>");
put("sniff/xml", '<?xml version="1.0"?><a/>');
put("sniff/rss", "<rss></rss>");
put("sniff/ogg", "OggS\0words");
put("sniff/truetype", TTF);
put("sniff/crx", Buffer.concat([Buffer.from("Cr24\x02\x00\x00\x00", "latin1"), noise(8, 1)]));
put("sniff/magic-late", Buffer.concat([Buffer.from(" "), PNG]));
// Outside the cache folder.
const outside = [
  [path.join(root, "secret.txt"), "beside the cache folder"],
  [path.join(root, "theme2", "secret.txt"), "in a folder whose name starts like the cache's"],
  [path.join(scratch, "secret.txt"), "above"],
];

function writeAll() {
  for (const [rel, bytes, mtimeMs] of files) {
    const file = path.join(cacheDir, ...rel.split("/"));
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, bytes);
    fs.utimesSync(file, mtimeMs / 1000, mtimeMs / 1000);
  }
  fs.mkdirSync(path.join(cacheDir, "empty folder"), { recursive: true });
  for (const [file, words] of outside) {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, words);
  }
  // A file whose whole path is longer than Windows' 260.
  const long = path.join(cacheDir, "long", "x".repeat(120), "y".repeat(120));
  fs.mkdirSync(long, { recursive: true });
  fs.writeFileSync(path.join(long, "z.png"), PNG);
  fs.utimesSync(path.join(long, "z.png"), T0 / 1000, T0 / 1000);
}

/** What Windows says a file ending's type is (Chromium asks it for the endings its first list lacks). */
function platformTypes() {
  const out = {};
  if (process.platform !== "win32") {
    return out;
  }
  const endings = new Set();
  for (const [rel] of files) {
    const name = rel.split("/").pop();
    for (let i = name.indexOf("."); i >= 0; i = name.indexOf(".", i + 1)) {
      endings.add(name.slice(i + 1).toLowerCase());
    }
  }
  endings.add("");
  for (const ending of [...endings].sort()) {
    try {
      const printed = execFileSync("reg", ["query", `HKCR\\.${ending}`, "/v", "Content Type"], {
        encoding: "utf8",
        stdio: ["ignore", "pipe", "ignore"],
        windowsHide: true,
      });
      const m = /Content Type\s+REG_SZ\s+(.*)/.exec(printed);
      if (m && m[1].trim()) {
        out[ending] = m[1].trim();
      }
    } catch {
      // No such key or value.
    }
  }
  return out;
}

// --- the addresses -------------------------------------------------------------------------------
const BASE = "game-asset://cache/";
const urls = [];
const ask = (url, init) => urls.push({ url, ...(init ? { init } : {}) });
for (const [rel] of files) {
  ask(BASE + rel.split("/").map(encodeURIComponent).join("/"));
}
// Names as a page may write them.
ask(`${BASE}name with spaces.png`);
ask(`${BASE}name%20with%20spaces.png`);
ask(`${BASE}name+with+spaces.png`);
ask(`${BASE}ポケモン.png`);
ask(`${BASE}%E3%83%9D%E3%82%B1%E3%83%A2%E3%83%B3.png`);
ask(`${BASE}%e3%83%9d%e3%82%b1%e3%83%a2%e3%83%b3.png`);
ask(`${BASE}100%.png`);
ask(`${BASE}100%25.png`);
ask(`${BASE}100%2525.png`);
ask(`${BASE}a#b.png`);
ask(`${BASE}a%23b.png`);
ask(`${BASE}a+b;c=d,e&f@g!h$i'j(k)l[m]n{o}p~q^r\`s.png`);
ask(`${BASE}%74extures/%62utton.png`);
ask(`${BASE}textures%2Fbutton.png`);
ask(`${BASE}textures%2fbutton.png`);
ask(`${BASE}textures%5Cbutton.png`);
ask(`${BASE}textures\\button.png`);
ask(`${BASE}textures/button%2Epng`);
// Queries and fragments.
ask(`${BASE}textures/button.png?v=1`);
ask(`${BASE}textures/button.png?`);
ask(`${BASE}textures/button.png#top`);
ask(`${BASE}textures/button.png?a=b&c=../../secret.txt#d`);
ask(`${BASE}textures/button.png%3Fv=1`);
ask(`${BASE}?textures/button.png`);
ask(`${BASE}#textures/button.png`);
// Case.
ask(`${BASE}TEXTURES/BUTTON.PNG`);
ask(`${BASE}Textures/Button.Png`);
ask(`${BASE}upper.png`);
ask("GAME-ASSET://CACHE/textures/button.png");
ask("Game-Asset://Cache/textures/button.png");
ask("game-asset://CACHE/textures/button.png");
// Missing, folders, slashes.
ask(`${BASE}textures/none.png`);
ask(`${BASE}none/button.png`);
ask(`${BASE}nothing`);
ask(BASE);
ask("game-asset://cache");
ask(`${BASE}textures`);
ask(`${BASE}textures/`);
ask(`${BASE}empty folder`);
ask(`${BASE}empty%20folder/`);
ask(`${BASE}textures.png`);
ask(`${BASE}textures.png/inside.txt`);
ask(`${BASE}textures/button.png/`);
ask(`${BASE}textures/button.png//`);
ask(`${BASE}textures/button.png/x`);
ask(`${BASE}/textures/button.png`);
ask(`${BASE}//textures//button.png`);
ask(`${BASE}///textures/button.png`);
ask(`${BASE}textures/./button.png`);
ask(`${BASE}./textures/button.png`);
ask(`${BASE}textures/x/../button.png`);
ask(`${BASE}textures/%2e/button.png`);
ask(`${BASE}textures/x/%2e%2e/button.png`);
ask(`${BASE}textures/x/%2E%2e/button.png`);
ask(`${BASE}textures/x/.%2e/button.png`);
ask(`${BASE}textures/x%2f..%2fbutton.png`);
// Leaving the folder.
for (const target of ["secret.txt", "theme2/secret.txt", "../secret.txt"]) {
  const t = target;
  ask(`${BASE}../${t}`);
  ask(`${BASE}../../${t}`);
  ask(`${BASE}textures/../../${t}`);
  ask(`${BASE}textures/../../../../../../../../${t}`);
  ask(`${BASE}%2e%2e/${t}`);
  ask(`${BASE}%2E%2E/${t}`);
  ask(`${BASE}.%2e/${t}`);
  ask(`${BASE}%2e./${t}`);
  ask(`${BASE}..%2f${t}`);
  ask(`${BASE}..%2F${t}`);
  ask(`${BASE}%2e%2e%2f${t}`);
  ask(`${BASE}%2E%2E%2F${t}`);
  ask(`${BASE}..%5c${t}`);
  ask(`${BASE}..%5C${t}`);
  ask(`${BASE}..\\${t}`);
  ask(`${BASE}%2e%2e%5c${t}`);
  ask(`${BASE}textures%2f..%2f..%2f${t}`);
  ask(`${BASE}textures/..%2f..%2f${t}`);
  ask(`${BASE}textures\\..\\..\\${t}`);
  ask(`${BASE}%252e%252e%252f${t}`);
  ask(`${BASE}%252e%252e/${t}`);
  ask(`${BASE}....//${t}`);
  ask(`${BASE}..../${t}`);
  ask(`${BASE}.../${t}`);
  ask(`${BASE}..;/${t}`);
  ask(`${BASE}..%00/${t}`);
  ask(`${BASE}..%20/${t}`);
  ask(`${BASE}%20../${t}`);
  ask(`${BASE}..%2e/${t}`);
  ask(`${BASE}%c0%ae%c0%ae/${t}`);
  ask(`${BASE}%ef%bc%8e%ef%bc%8e/${t}`);
  ask(`${BASE}\uff0e\uff0e/${t}`);
  ask(`${BASE}%u002e%u002e/${t}`);
}
ask(`${BASE}../theme/textures/button.png`);
ask(`${BASE}..%2ftheme%2ftextures%2fbutton.png`);
ask(`${BASE}..%2fTHEME%2ftextures%2fbutton.png`);
ask(`${BASE}..%2ftheme2%2f..%2ftheme%2ftextures%2fbutton.png`);
ask(`${BASE}..%2ftheme`);
ask(`${BASE}..%2ftheme%2f`);
ask(`${BASE}..`);
ask(`${BASE}%2e%2e`);
ask(`${BASE}..%2f`);
ask(`${BASE}.`);
ask(`${BASE}%2e`);
// Absolute paths, drives, other machines.
for (const [tmp, rest] of [
  [false, "C:/Windows/win.ini"],
  [true, "/secret.txt"],
  [true, "/cache root/secret.txt"],
  [true, "/cache root/theme/textures/button.png"],
  [true, "/cache root/theme/../theme/textures/button.png"],
  [true, "/cache root/theme/../secret.txt"],
]) {
  // The scratch folder as each way of writing has it.
  const of = (form) => (tmp ? `<tmp${form}>` : "");
  const abs = of("/") + rest;
  const abs5c = of("%5c") + rest.replace(/\//g, "%5c");
  ask(BASE + abs);
  ask(BASE + of("%2f") + rest.replace(/\//g, "%2f").replace(":", "%3a"));
  ask(BASE + abs5c);
  ask(BASE + of("") + rest.replace(/\//g, "\\"));
  ask(`${BASE}/${abs}`);
  ask(`${BASE}%2f${abs}`);
  ask(`${BASE}%5c%5c%3f%5c${abs5c}`);
  ask(`${BASE}%5c%5c.%5c${abs5c}`);
  ask(`${BASE}file:///${abs}`);
  ask(`${BASE}file:%2f%2f%2f${abs}`);
}
ask(`${BASE}<tmp/>/cache%20root/theme/textures/button.png`);
ask(`${BASE}<TMP/>/CACHE ROOT/THEME/textures/button.png`);
ask(`${BASE}<TMP/>/cache root/theme/textures/button.png`);
ask(`${BASE}<tmp/>/cache root/theme/../secret.txt`);
ask(`${BASE}<tmp/>/cache root/theme`);
ask(`${BASE}<tmp/>/cache root/theme2/secret.txt`);
ask(`${BASE}<drive>textures/button.png`);
ask(`${BASE}<drive>%2e%2e%2fsecret.txt`);
ask(`${BASE}<drive>`);
ask(`${BASE}Q:textures/button.png`);
ask(`${BASE}Q:/textures/button.png`);
ask(`${BASE}C:`);
ask(`${BASE}C:/`);
ask(`${BASE}%5c%5clocalhost%5cc$%5cWindows%5cwin.ini`);
ask(`${BASE}%2f%2flocalhost%2fc$%2fWindows%2fwin.ini`);
ask(`${BASE}%5c%5c127.0.0.1%5cshare%5cx.png`);
ask(`${BASE}%5c%5c%3f%5cUNC%5clocalhost%5cc$%5cWindows%5cwin.ini`);
// What Windows does with a name.
ask(`${BASE}textures/button.png.`);
ask(`${BASE}textures/button.png..`);
ask(`${BASE}textures/button.png%20`);
ask(`${BASE}textures/button.png%20%20.%20`);
ask(`${BASE}textures/button.png `);
ask(`${BASE}textures/button.png%3a%3a$DATA`);
ask(`${BASE}textures/button.png::$DATA`);
ask(`${BASE}textures/button.png:stream`);
ask(`${BASE}textures./button.png`);
ask(`${BASE}textures%20/button.png`);
ask(`${BASE}textures/button.png%00`);
ask(`${BASE}textures/button.png%00.txt`);
ask(`${BASE}textures/%00button.png`);
ask(`${BASE}textures/button.png%0a`);
ask(`${BASE}textures/button.png%0d%0a`);
ask(`${BASE}textures/button.png%09`);
ask(`${BASE}textures/butt%09on.png`);
ask(`${BASE}textures/butt\ton.png`);
ask(`${BASE}textures/button*.png`);
ask(`${BASE}textures/button%3f.png`);
ask(`${BASE}textures/butto%3f.png`);
ask(`${BASE}textures/*`);
ask(`${BASE}textures/%22button.png%22`);
ask(`${BASE}textures/<button>.png`);
ask(`${BASE}textures/butt|on.png`);
ask(`${BASE}nul`);
ask(`${BASE}NUL`);
ask(`${BASE}textures/nul`);
ask(`${BASE}nul.png`);
ask(`${BASE}long/${"x".repeat(120)}/${"y".repeat(120)}/z.png`);
// Escapes that are no text.
ask(`${BASE}%`);
ask(`${BASE}%zz`);
ask(`${BASE}%f`);
ask(`${BASE}textures/%ff.png`);
ask(`${BASE}textures/%c3%28.png`);
ask(`${BASE}textures/%e3%83.png`);
ask(`${BASE}textures/%ed%a0%80.png`);
ask(`${BASE}textures/%f4%90%80%80.png`);
ask(`${BASE}textures/%c0%af.png`);
ask(`${BASE}textures/%80.png`);
ask(`${BASE}textures/button.png?%ff`);
ask(`${BASE}textures/button.png?%`);
ask(`${BASE}textures/button.png#%ff`);
// Hosts, ports, users.
ask("game-asset://other/textures/button.png");
ask("game-asset://cache.evil/textures/button.png");
ask("game-asset://cachee/textures/button.png");
ask("game-asset://cach/e/textures/button.png");
ask("game-asset://cache./textures/button.png");
ask("game-asset://cache:80/textures/button.png");
ask("game-asset://cache:0/textures/button.png");
ask("game-asset://cache:/textures/button.png");
ask("game-asset://user@cache/textures/button.png");
ask("game-asset://user:word@cache/textures/button.png");
ask("game-asset://other@cache/textures/button.png");
ask("game-asset://cache@other/textures/button.png");
ask("game-asset://c%61che/textures/button.png");
ask("game-asset://ｃａｃｈｅ/textures/button.png");
ask("game-asset://launcher/textures/button.png");
ask("game-asset://localhost/textures/button.png");
ask("game-asset://127.0.0.1/textures/button.png");
ask("game-asset://[::1]/textures/button.png");
ask("game-asset:///textures/button.png");
ask("game-asset:/textures/button.png");
ask("game-asset:textures/button.png");
ask("game-asset://cache\\textures\\button.png");
ask("game-asset:\\\\cache\\textures\\button.png");
ask("game-asset://cache?textures/button.png");
ask("game-asset://cache#textures/button.png");
ask("game-asset://");
ask("game-asset:");
// Other ways of asking.
ask(`${BASE}textures/button.png`, { method: "HEAD" });
ask(`${BASE}textures/button.png`, { method: "POST", body: "x" });
ask(`${BASE}textures/button.png`, { method: "DELETE" });
ask(`${BASE}textures/none.png`, { method: "HEAD" });
ask(`${BASE}sounds/chat-message.wav`, { headers: { Range: "bytes=0-99" } });
ask(`${BASE}sounds/chat-message.wav`, { headers: { Range: "bytes=1000-" } });
ask(`${BASE}sounds/chat-message.wav`, { headers: { Range: "bytes=999999999-" } });
ask(`${BASE}textures/button.png`, { headers: { "If-Modified-Since": "Tue, 29 Feb 2000 00:00:00 GMT" } });
ask(`${BASE}textures/button.png`, { headers: { "If-None-Match": "*", "Cache-Control": "no-cache" } });
ask(`${BASE}manifest.json`, { headers: { Accept: "text/html", "Accept-Encoding": "gzip" } });

// --- resolveSchemePath as written ----------------------------------------------------------------
function resolveCases() {
  const roots = [
    cacheDir,
    `${cacheDir}${path.sep}`,
    cacheDir.split(path.sep).join("/"),
    path.join(cacheDir, "..", "theme", "."),
    cacheDir.toUpperCase(),
    path.join("relative", "theme"),
    ".",
    "",
    `${drive}${path.sep}`,
    drive,
  ];
  const raw = urls.filter((u) => !u.init).map((u) => u.url);
  raw.push(
    "",
    "cache/textures/button.png",
    "//cache/textures/button.png",
    "/textures/button.png",
    "http://cache/textures/button.png",
    "https://cache/../secret.txt",
    "file:///C:/Windows/win.ini",
    "app://launcher/index.html",
    "app://cache/index.html",
    "game-asset://cache/a b",
    "game-asset://cache/a\tb",
    "game-asset://cache/a\nb",
    " game-asset://cache/textures/button.png ",
    "game-asset://cache/textures/button.png\n",
    "game-asset://ca che/textures/button.png",
    "game-asset://ca<che/textures/button.png",
    "game-asset://cache:99999/textures/button.png",
    "game-asset://cache:port/textures/button.png",
    "game-asset://[::1/textures/button.png",
    "game-asset://cache/%",
    "game-asset://cache/%2",
    "game-asset://cache/%2g",
    "game-asset://cache/%E3%83%9D",
    "game-asset://cache/%E3%83",
    "game-asset://cache/%ED%A0%80",
    "game-asset://cache/%ED%9F%BF",
    "game-asset://cache/%EF%BF%BF",
    "game-asset://cache/%F0%9F%98%80",
    "game-asset://cache/%F4%8F%BF%BF",
    "game-asset://cache/%F4%90%80%80",
    "game-asset://cache/%F8%88%80%80%80",
    "game-asset://cache/%C0%80",
    "game-asset://cache/%C1%BF",
    "game-asset://cache/%C2%80",
    "game-asset://cache/%E0%80%80",
    "game-asset://cache/%E0%A0%80",
    "game-asset://cache/%F0%80%80%80",
    "game-asset://cache/%F0%90%80%80",
    "game-asset://cache/%80",
    "game-asset://cache/%BF%BF",
    "game-asset://cache/%C3",
    "game-asset://cache/%C3x",
    "game-asset://cache/%C3%",
    "game-asset://cache/%C3%4",
    "game-asset://cache/%C3%41",
    "game-asset://cache/%c3%a9",
    "game-asset://cache/é",
    "game-asset://cache/😀.png",
    "game-asset://cache/\ud83d.png".toWellFormed(),
    "game-asset://cache/a%00b",
    "game-asset://cache/a%7Fb",
    "game-asset://cache/a%2Fb%5Cc",
    "game-asset://cache/a/b/../../c",
    "game-asset://cache/a/b/../../../c",
    "game-asset://cache/a/..",
    "game-asset://cache/a/../",
    "game-asset://cache/a/./",
    "game-asset://cache/a/%2e%2e/%2E%2E/c",
    "game-asset://cache/a/.%2E/.%2e/c",
    "game-asset://cache/a/%2e%2E%2fc",
    "game-asset://cache/..%2f..%2f..%2f..%2f..%2f..%2f..%2f..%2f..%2f..%2fWindows%2fwin.ini",
    "game-asset://cache/textures/..\\..\\secret.txt",
    "game-asset://cache\\..\\secret.txt",
    "game-asset://cache/C:\\Windows\\win.ini",
    "game-asset://cache/C:Windows",
    "game-asset://cache/c:",
    "game-asset://cache/\\\\server\\share\\x",
    "game-asset://cache//server/share/x",
    "game-asset://cache/\\\\?\\C:\\Windows\\win.ini",
    "game-asset://cache/\\\\.\\C:\\Windows\\win.ini",
    "game-asset://cache/con",
    "game-asset://cache/a?b/../c",
    "game-asset://cache/a#b/../c",
    "game-asset://cache/a;b=c",
    "GAME-ASSET://cache/x",
    "game-asset://CACHE/x",
    "game-asset://Cache/x",
    "game-asset://cache%2Fx/y",
    "game-asset://cache%00/y",
    "game-asset://%63ache/y",
    "game-asset://xn--cache/y",
    "game-asset://cache../y",
    "game-asset://..cache/y",
    "game-asset://cache/" + "a/".repeat(200) + "x",
    "game-asset://cache/" + "../".repeat(200) + "x",
    "game-asset://cache/" + "%2e%2e%2f".repeat(50) + "x",
  );
  const out = [];
  roots.forEach((dir, r) => {
    // Every address against the cache folder; the other ways of naming a folder with every seventh.
    raw.forEach((written, i) => {
      if (r > 0 && (i + r) % 7 !== 0) {
        return;
      }
      const url = fill(written);
      for (const host of r === 0 && i % 5 === 0 ? ["cache", "launcher", "CACHE", ""] : ["cache"]) {
        let answer;
        try {
          const file = host === "cache" && r % 2 === 0 ? resolveAssetPath(dir, url) : resolveSchemePath(dir, url, host);
          answer = { file: scrub(file) };
        } catch (e) {
          answer = { thrown: `${e.name}: ${e.message}` };
        }
        out.push({ root: scrub(dir), url: written, host, ...answer });
      }
    });
  });
  return out;
}

// --- asking --------------------------------------------------------------------------------------
async function answerOf(response) {
  const body = Buffer.from(await response.arrayBuffer());
  return {
    status: response.status,
    statusText: response.statusText,
    headers: [...response.headers],
    size: body.length,
    sha256: sha256(body),
    ...(body.length <= 64 ? { text: body.toString("latin1") } : {}),
  };
}

/** The page's side: the same fetch, in a page of the scheme. */
const PAGE_ASK = `async (url, init) => {
  try {
    const response = await fetch(url, init);
    const body = new Uint8Array(await response.arrayBuffer());
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", body));
    return {
      status: response.status,
      statusText: response.statusText,
      headers: [...response.headers],
      size: body.length,
      sha256: [...digest].map((b) => b.toString(16).padStart(2, "0")).join(""),
      type: response.type,
    };
  } catch (e) {
    return { failed: e.name + ": " + e.message };
  }
}`;

app.whenReady().then(async () => {
  writeAll();
  // The handler's own view of each request: protocol.handle is wrapped before the module registers.
  let seen = [];
  let thrown = [];
  const handle = protocol.handle.bind(protocol);
  protocol.handle = (scheme, handler) =>
    handle(scheme, async (request) => {
      seen.push({ url: request.url, method: request.method });
      try {
        return await handler(request);
      } catch (e) {
        thrown.push(`${e.name}: ${e.message}`);
        throw e;
      }
    });
  // (Electron's protocol.handle prints what a handler throws.)
  const consoleError = console.error;
  console.error = () => undefined;
  handleGameAssetProtocol(() => cacheDir);

  const window = new BrowserWindow({ show: false, webPreferences: { sandbox: true } });
  await window.loadURL(`${BASE}page.html`);

  const requests = [];
  for (const { url: written, init } of urls) {
    const url = fill(written);
    const entry = { url: written, ...(init ? { init } : {}) };
    seen = [];
    thrown = [];
    try {
      entry.main = await answerOf(await net.fetch(url, init));
    } catch (e) {
      entry.main = { failed: `${e.name}: ${e.message}` };
    }
    entry.seen = seen.map((s) => ({ ...s, url: scrubSeen(written, s.url) }));
    if (thrown.length) {
      entry.thrown = thrown;
    }
    seen = [];
    entry.page = await window.webContents.executeJavaScript(`(${PAGE_ASK})(${JSON.stringify(url)}, ${JSON.stringify(init ?? {})})`);
    entry.pageSeen = seen.map((s) => ({ ...s, url: scrubSeen(written, s.url) }));
    requests.push(entry);
  }
  // Windows' limit on a path's length: files whose whole path is just under, at and over it.
  const edges = [];
  if (process.platform === "win32") {
    const folder = path.join(cacheDir, "edge");
    fs.mkdirSync(folder, { recursive: true });
    for (let total = 254; total <= 264; total++) {
      const name = `${"e".repeat(total - folder.length - 1 - 4)}.png`;
      fs.writeFileSync(path.join(folder, name), PNG);
      let status;
      try {
        status = (await net.fetch(`${BASE}edge/${name}`)).status;
      } catch (e) {
        status = `${e.name}: ${e.message}`;
      }
      edges.push({ total, status });
    }
  }
  console.error = consoleError;

  const out = {
    electron: process.versions.electron,
    chrome: process.versions.chrome,
    platform: process.platform,
    // A file's bytes; of a long one its start, and the noise after it as [length, seed] (see `noise`).
    files: files.map(([rel, bytes, mtimeMs, tail]) =>
      tail
        ? { rel, hex: bytes.subarray(0, bytes.length - tail[0]).toString("hex"), noise: tail, mtimeMs }
        : { rel, hex: bytes.toString("hex"), mtimeMs },
    ),
    outside: outside.map(([file, words]) => ({ file: scrub(file), words })),
    platformTypes: platformTypes(),
    requests,
    edges,
    resolve: resolveCases(),
  };
  fs.writeFileSync(path.join(scratch, "protocol.json"), JSON.stringify(out, null, 1));
  window.destroy();
  app.exit(0);
});
