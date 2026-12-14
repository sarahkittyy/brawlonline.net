/* eslint-disable */
/**
 * electron-updater 6.8.9's own rules, without a network: semver 7.7.4 and the update decision
 * (minimumSystemVersion, stagingPercentage), js-yaml's reading of feed files, the staging id
 * (builder-util-runtime's UUID), the feed URL and file chosen per system, the error texts, the
 * progress events' arithmetic, the notification's text and the install commands (NSIS, AppImage).
 *
 *   cd launcher
 *   ELECTRON_RUN_AS_NODE=1 node_modules/electron/dist/electron.exe src-tauri/crates/main/tests/golden/update_engine.golden.js > src-tauri/crates/main/tests/golden/update_engine.json
 */
const path = require("path");
const os = require("os");
const fs = require("fs");
const child_process = require("child_process");
const launcher = path.resolve(__dirname, "../../../../..");
const nm = (p) => path.join(launcher, "node_modules", p);
const semver = require(nm("semver"));
const yaml = require(nm("js-yaml"));
const bur = require(nm("builder-util-runtime"));
const { NsisUpdater, AppImageUpdater, MacUpdater } = require(nm("electron-updater"));
const { AppUpdater } = require(nm("electron-updater/out/AppUpdater"));
const util = require(nm("electron-updater/out/util"));
const Provider = require(nm("electron-updater/out/providers/Provider"));
const { GenericProvider } = require(nm("electron-updater/out/providers/GenericProvider"));
const { ProgressCallbackTransform } = require(nm("builder-util-runtime/out/ProgressCallbackTransform"));

// A seeded generator (mulberry32), written the same in the Rust test.
function rng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// Values with their JavaScript type: numbers as text (NaN, -0), dates, undefined, key order.
function enc(v) {
  if (v === undefined) return { u: 1 };
  if (v === null || typeof v === "boolean" || typeof v === "string") return v;
  if (typeof v === "number") return { n: Object.is(v, -0) ? "-0" : String(v) };
  if (v instanceof Date) return { d: String(v.getTime()) };
  if (Array.isArray(v)) return { a: v.map(enc) };
  if (Buffer.isBuffer(v)) return { b: v.toString("hex") };
  return { o: Object.keys(v).map((k) => [k, enc(v[k])]) };
}
const errOf = (e) => ({ name: e.name, message: String(e.message).split("\n    at ")[0], code: e.code });

const out = {};

// --- semver ---------------------------------------------------------------------------------------
const VERSIONS = [
  "0.2.40", "0.2.41", "0.2.39", "0.2.40-beta", "0.2.40-beta.1", "0.2.40-beta.2", "0.2.40-beta.10", "0.2.40-alpha",
  "0.2.40-1", "0.2.40-01", "0.2.40-beta.01", "0.2.40+build.5", "0.2.40-rc.1+build", "v0.2.40", "V0.2.40", "=0.2.40",
  " 0.2.40 ", "\t0.2.41\n", "0.2", "0.2.40.1", "01.2.3", "1.02.3", "1.2.03", "1.2.3-", "1.2.3+", "1.2.3-a..b",
  "1.2.3-a.b-c", "1.2.3--", "1.2.3-0", "1.2.3-00", "1.2.3-x.7.z.92", "1.0.0-alpha.beta", "1.0.0-alpha.1",
  "1.0.0-alpha", "1.0.0-beta.2", "1.0.0-beta.11", "1.0.0-rc.1", "1.0.0", "2.0.0", "10.0.0", "9007199254740991.0.0",
  "9007199254740992.0.0", "1.2.3-9007199254740991", "1.2.3-9007199254740990", "1.2.3-99999999999999999999",
  "10.0.22631", "10.0.19045", "6.1.7601", "23.1.0", "6.5.0-14-generic", "5.15.0-1034-azure", "11.0", "11.0.0",
  "99.0.0", "abc", "", " ", "1.2.3 4", "1.2.3-ü", "1.2.3-é.1", "0.0.0", "0.0.0-0", "1.2.3-a.1", "1.2.3-a.a",
  "1.2.3-1.a", "1.2.3-a-1", "1.2.3-A", "1.2.3-a", "1.2.3-B", "1.2.3+a+b", "1.2.3-α", "1.".repeat(1) + "2.3",
  "0.1.137", "0.1.200", "0.10.0", "0.9.9", "1.2.3".padEnd(257, "0"), "1.2.3-" + "a".repeat(250), "1.2.3-" + "a".repeat(251),
];
out.semver = {
  versions: VERSIONS.map((v) => {
    const p = semver.parse(v);
    let thrown = null;
    try {
      new semver.SemVer(v);
    } catch (e) {
      thrown = e.message;
    }
    return [v, p ? p.version : null, p ? p.prerelease.map(enc) : null, thrown];
  }),
  compare: [],
};
const valid = VERSIONS.filter((v) => semver.parse(v));
for (const a of valid) for (const b of valid) out.semver.compare.push(semver.compare(semver.parse(a), semver.parse(b)));
// semver.lt with any values (minimumSystemVersion is any YAML value).
out.semver.lt = [];
for (const a of ["10.0.22631", "6.1.7601", "abc", "23.1.0"]) {
  for (const b of ["99.0.0", "10.0.0", "11.0", 11, 10.5, true, null, "abc", "10.0.22631", "v11.0.0", "11.0.0-beta", ["1"], {}]) {
    try {
      out.semver.lt.push([a, enc(b), semver.lt(a, b)]);
    } catch (e) {
      out.semver.lt.push([a, enc(b), { error: e.message }]);
    }
  }
}

// --- js-yaml -----------------------------------------------------------------------------------------
const YAMLS = [
  "version: 0.2.41\nfiles:\n  - url: Brawl-Online-Setup-0.2.41.exe\n    sha512: abc+/=\n    size: 105123456\npath: Brawl-Online-Setup-0.2.41.exe\nsha512: abc+/=\nreleaseDate: '2026-12-01T10:00:00.000Z'\n",
  "version: 0.2.41\r\nfiles:\r\n- url: a.exe\r\n  sha512: x\r\n",
  "version: '0.2.41'\nstagingPercentage: 50\nminimumSystemVersion: \"10.0.0\"\n",
  "version: 1.2\n", "version: 1.10\n", "version: 1\n", "version: 0x1F\n", "version: 0o17\n", "version: 0b101\n", "version: -0\n",
  "version: +12\n", "version: 012\n", "version: 1e3\n", "version: .5\n", "version: 1.\n", "version: .inf\n", "version: -.Inf\n",
  "version: .NaN\n", "version: 1_000\n", "version: 99999999999999999999999\n", "version: " + "9".repeat(400) + "\n",
  "version: true\n", "version: False\n", "version: yes\n", "version: ~\n", "version: null\n", "version:\n", "version: ''\n",
  "version: 2026-12-01\n", "releaseDate: 2026-12-01T10:00:00.000Z\n", "releaseDate: 2026-12-01 10:00:00 +02:00\n",
  "releaseDate: 2026-1-1T1:00:00Z\n", "version: 0.2.41 # a comment\n# a whole line\nfiles: []\n",
  "version: \"0.2.41\\u00e9\\t\\\"x\\\"\"\n", "version: 'it''s'\n", "releaseNotes: |\n  line one\n  line two\n\n",
  "releaseNotes: >\n  folded\n  text\n\n  para\n", "releaseNotes: |-\n  keep\n", "releaseNotes: |+\n  keep\n\n",
  "releaseNotes: plain\n  continued\n  more\n", "releaseNotes: 'quoted\n  continued'\n", "releaseNotes: \"a\n\n  b\"\n",
  "files: [a, b, {url: c.exe, sha512: d}]\n", "packages: {x64: {path: a.7z, sha512: b}}\n", "a: {}\nb: []\n",
  "1: one\n2: two\nb: bee\n0: zero\n-1: minus\n01: lead\n", "null: n\ntrue: t\n1.5: f\n", "\"key with: colon\": v\n",
  "url: http://x/y?a=b#c\n", "key:    spaced   \n", "- a\n- b\n", "just text\n", "<html><body>Maintenance</body></html>\n",
  "", "   \n", "# only a comment\n", "---\nversion: 0.2.41\n...\n", "---\nversion: 0.2.41\n",
  "version: [0.2.41\nfiles: x\n", "version: 0.2.41\n  files: x\n", "version: 0.2.41\nversion: 0.2.42\n", "a:\n\tb: c\n",
  "a: b: c\n", "a: 'unterminated\n", "a: \"bad \\q escape\"\n", "- a\nb: c\n", "a: &x 1\nb: *x\n", "a: !!str 12\n",
  "a:\n  - 1\n  - 2\nb:\n- 3\n", "files:\n  -\n    url: a.exe\n    sha512: b\n", "a: -\n", "a: - b\n", "a: [1, 2,]\n",
  "a: {b: 1, b: 2}\n", "? a\n: b\n", "a: 'x' trailing\n", "a: \"\\x41\\u263A\\U0001F600\"\n", "a: 1:2\n", "a: :x\n",
  "a: x #c\nb: y#nc\n", "a: \u00e9t\u00e9\n", "\ufeffversion: 0.2.41\n", "version: 0.2.41\u0001\n", "a: b\n...\nc: d\n",
  "a: 0.2.41-beta.1\n", "sha512: abc==\nsize: 12.0\nisAdminRightsRequired: true\nblockMapSize: 1e2\n",
];
out.yaml = YAMLS.map((text) => {
  try {
    return [text, enc(yaml.load(text))];
  } catch (e) {
    return [text, { error: e.message.split("\n")[0] }];
  }
});

// --- staging id (builder-util-runtime's UUID) --------------------------------------------------
const ids = [
  "130d5e21-637f-502c-879d-4285c9c171d9", "cd110407-c98f-5236-86de-1d1127676e19", "CD110407-C98F-5236-86DE-1D1127676E19",
  "cd110407-c98f-5236-86de-1D1127676e19", "00000000-0000-0000-0000-000000000000", "ffffffff-ffff-ffff-ffff-ffffffffffff",
  "not a uuid", "cd110407-c98f-5236-86de-1d1127676e19\n", " cd110407-c98f-5236-86de-1d1127676e19", "cd110407c98f523686de1d1127676e19",
  "cd110407-c98f-5236-86de-1d1127676e1g", "",
];
out.uuid = {
  check: ids.map((id) => [id, !!bur.UUID.check(id)]),
  share: ids.slice(0, 6).map((id) => [id, bur.UUID.parse(id).readUInt32BE(12)]),
  v5: [],
};
const r1 = rng(7);
for (let i = 0; i < 6; i++) {
  const bytes = Buffer.alloc(i === 0 ? 0 : 4096 - i * 3);
  for (let j = 0; j < bytes.length; j++) bytes[j] = Math.floor(r1() * 256);
  out.uuid.v5.push([bytes.length, bur.UUID.v5(bytes, bur.UUID.OID)]);
}

// --- the decision ------------------------------------------------------------------------------
function makeUpdater(version, platform = "win32") {
  const logs = [];
  const appStub = {
    version, name: "Brawl Online", isPackaged: true, whenReady: () => Promise.resolve(),
    userDataPath: os.tmpdir(), baseCachePath: os.tmpdir(), appUpdateConfigPath: "x", onQuit() {}, quit() {}, relaunch() {},
  };
  const Cls = platform === "linux" ? AppImageUpdater : NsisUpdater;
  const u = new Cls(null, appStub);
  u._testOnlyOptions = { platform };
  u.logger = {
    info: (m) => logs.push(["info", String(m)]), warn: (m) => logs.push(["warn", String(m)]),
    error: (m) => logs.push(["error", String(m)]), debug: (m) => logs.push(["debug", String(m)]),
  };
  return { u, logs };
}
async function decide() {
  const rows = [];
  const rd = rng(11);
  const versions = ["0.2.40", "0.2.41", "0.2.39", "0.2.41-beta.1", "0.2.40-beta.1", "1.0.0", "0.2.40+b", "abc", 1.2, undefined, null, "v0.2.41", " 0.2.41"];
  const staging = [undefined, null, 0, 1, 15, 16, 50, 99, 100, 101, -5, "50", " 50%", "lots", 0.5, 15.9, 1e21, true, "", "0x10", [20]];
  const minimum = [undefined, null, "", "99.0.0", "10.0.0", "10.0.22631", "10.0.22632", "eleven", 11, "11.0", 0];
  const osReleases = ["10.0.22631", "6.1.7601", "23.1.0", "6.5.0-14-generic", "weird"];
  const stagingIds = ids.slice(0, 6);
  for (const current of ["0.2.40", "0.2.41-beta.1", "1.0.0"]) {
    for (const v of versions) {
      rows.push(await one(current, { version: v }, stagingIds[0], "10.0.22631"));
    }
  }
  for (let i = 0; i < 260; i++) {
    const pick = (list) => list[Math.floor(rd() * list.length)];
    const info = { version: pick(versions.slice(0, 7)) };
    const s = pick(staging);
    if (s !== undefined) info.stagingPercentage = s;
    const m = pick(minimum);
    if (m !== undefined) info.minimumSystemVersion = m;
    rows.push(await one(pick(["0.2.40", "0.2.41-beta.1"]), info, pick(stagingIds), pick(osReleases)));
  }
  return rows;
}
async function one(current, info, stagingId, osRelease) {
  const { u, logs } = makeUpdater(current);
  u.stagingUserIdPromise = { value: Promise.resolve(stagingId) };
  const release = os.release;
  os.release = () => osRelease;
  let answer;
  try {
    answer = await u.isUpdateAvailable(info);
  } catch (e) {
    answer = { error: errOf(e) };
  }
  os.release = release;
  return { current, info: enc(info), stagingId, osRelease, answer, logs };
}

// --- URLs and files ----------------------------------------------------------------------------
function urls() {
  const rows = { channel: [], base: [], files: [], findFile: [] };
  for (const platform of ["win32", "darwin", "linux"]) {
    for (const arch of ["x64", "arm64", "ia32", "arm"]) {
      const saved = process.arch;
      Object.defineProperty(process, "arch", { value: arch, configurable: true });
      const { u } = makeUpdater("0.2.40", platform);
      const p = new GenericProvider({ provider: "generic", url: "https://brawlonline.net/updates/launcher" }, u, { platform, isUseMultipleRangeRequest: true, executor: null });
      rows.channel.push([platform, arch, p.channel]);
      Object.defineProperty(process, "arch", { value: saved, configurable: true });
    }
  }
  const realNow = Date.now;
  const bases = [
    "https://brawlonline.net/updates/launcher", "https://brawlonline.net/updates/launcher/", "https://brawlonline.net",
    "https://brawlonline.net/updates/launcher?token=x", "https://brawlonline.net/updates/launcher/?", "http://127.0.0.1:8080/a b/c",
    "https://brawlonline.net/updates/launcher#frag", "https://BRAWLONLINE.net:443/x/../y", "https://brawlonline.net/updates/l%C3%A4uncher",
    "https://user:pw@brawlonline.net/u",
  ];
  const files = ["latest.yml", "Brawl-Online-Setup-0.2.41.exe", "sub/x.exe", "/abs/x.exe", "../up.exe", "https://cdn.example/x.exe", "a b.exe", "%41.exe", "x.exe?y=1", "ä.exe", "//other.host/x.exe"];
  let t = 1797000000000;
  for (const base of bases) {
    for (const file of files) {
      Date.now = () => t;
      const b = util.newBaseUrl(base);
      rows.base.push([base, file, t, util.newUrlFromBase(file, b, true).href, util.newUrlFromBase(file, b, false).href]);
      t += 7777777;
    }
  }
  Date.now = realNow;
  const infos = [
    { version: "1", files: [{ url: "a.exe", sha512: "s" }] },
    { version: "1", files: [{ url: "a.exe", sha2: "s" }, { url: "b.zip", sha512: "t", size: 5 }] },
    { version: "1", files: [{ url: "a.exe" }] },
    { version: "1", files: [] , path: "p.exe", sha512: "q" },
    { version: "1", path: "p.exe", sha2: "q" },
    { version: "1", path: "p.exe" },
    { version: "1" },
    { version: "1", files: [], token: "secret", releaseNotes: "n" },
    { version: "1", files: [{ url: "a.exe", sha512: "s", password: "pw", publicKey: 3 }] },
    { version: "1", files: [{ url: "a.exe", sha512: "s" }], packages: { x64: { path: "p-x64.7z", sha512: "z" }, ia32: { path: "p-ia32.7z" } } },
    { version: "1", files: [{ url: "a.exe", sha512: "s" }], packages: { ia32: { path: "p-ia32.7z" } } },
  ];
  for (const info of infos) {
    try {
      const resolved = Provider.resolveFiles(info, util.newBaseUrl("https://brawlonline.net/updates/launcher"));
      rows.files.push([enc(info), resolved.map((f) => [f.url.href, enc(f.info), f.packageInfo ? enc(f.packageInfo) : null])]);
    } catch (e) {
      rows.files.push([enc(info), { error: errOf(e) }]);
    }
  }
  const lists = [
    ["a.exe"], ["a.zip", "b.exe"], ["a-ia32.exe", "a-x64.exe"], ["a-arm64.exe", "a.exe"], ["A.EXE"], ["a.zip"],
    ["x.AppImage", "x.deb"], ["x.deb", "x.rpm"], ["x.deb", "y.tar.gz"], ["x-arm64.AppImage", "x-x86_64.AppImage"],
    ["m-arm64.zip", "m-x64.zip", "m.dmg"], ["m.dmg", "m.pkg"], [],
  ];
  for (const arch of ["x64", "arm64", "ia32"]) {
    Object.defineProperty(process, "arch", { value: arch, configurable: true });
    for (const names of lists) {
      const fs2 = names.map((n) => ({ url: new URL(n, "https://h/d/"), info: { url: n } }));
      for (const [ext, not] of [["exe", undefined], ["AppImage", ["rpm", "deb", "pacman"]], ["zip", ["pkg", "dmg"]]]) {
        try {
          const f = Provider.findFile(fs2, ext, not);
          rows.findFile.push([arch, names, ext, f ? f.info.url : null]);
        } catch (e) {
          rows.findFile.push([arch, names, ext, { error: errOf(e) }]);
        }
      }
      for (const arm of [false, true]) {
        rows.findFile.push([arch, names, `mac-${arm}`, MacUpdater.filterFilesForArch(fs2, arm).map((f) => f.info.url)]);
      }
    }
  }
  Object.defineProperty(process, "arch", { value: "x64", configurable: true });
  return rows;
}

// --- progress ----------------------------------------------------------------------------------
function progress() {
  const rows = [];
  const rp = rng(23);
  const realNow = Date.now;
  for (let i = 0; i < 40; i++) {
    let now = 1797000000000 + Math.floor(rp() * 1000);
    Date.now = () => now;
    const total = i === 0 ? NaN : i === 1 ? 0 : Math.floor(rp() * 200000) + 1;
    const token = new bur.CancellationToken();
    const events = [];
    const t = new ProgressCallbackTransform(total, token, (p) => events.push(enc(p)));
    const steps = [];
    let sent = 0;
    const n = Math.floor(rp() * 12);
    for (let k = 0; k < n; k++) {
      now += Math.floor(rp() * 900);
      const len = i % 5 === 0 && k === n - 1 ? total - sent : Math.floor(rp() * 30000);
      sent += len;
      steps.push([now, len]);
      t._transform(Buffer.alloc(Math.max(len, 0)), null, () => {});
    }
    now += Math.floor(rp() * 50);
    steps.push([now, "end"]);
    t._flush(() => {});
    rows.push({ total: enc(total), steps, events });
  }
  Date.now = realNow;
  return rows;
}

// --- texts and errors --------------------------------------------------------------------------
function texts() {
  const rows = {};
  rows.notification = ["0.2.41", "1.0.0-beta.1", "{appName}", "$&"].map((v) => [v, AppUpdater.formatDownloadNotification(v, "Brawl Online")]);
  rows.httpError = [];
  for (const [status, message, headers, description] of [
    [404, "Not Found", { "content-type": "text/html", "content-length": "5" }, "method: GET url: https://h/x\n\nPlease"],
    [500, "Internal Server Error", { "set-cookie": ["a=1", "b=2"], authorization: "Bearer x", "x-api-key": 7 }, "Data:\n x"],
    [503, "", {}, null],
    [418, "I'm a teapot", { "content-type": "application/json" }, { a: 1, token: "t" }],
  ]) {
    const e = bur.createHttpError({ statusCode: status, statusMessage: message, headers }, description);
    rows.httpError.push([status, e.name, e.message, e.code]);
  }
  rows.safeStringify = [
    { a: 1, token: "t", nested: { secretKey: { x: 1 }, list: [{ password: "p" }] }, b: undefined, c: NaN, d: new Date(0), "x-auth": 1, monkey: "m", key: 2 },
    "plain", [1, "two", null],
  ].map((v) => bur.safeStringifyJson(v));
  return rows;
}

// --- install commands --------------------------------------------------------------------------
function installs() {
  const rows = { nsis: [], appimage: [] };
  for (const isSilent of [false, true]) {
    for (const isForceRunAfter of [false, true]) {
      for (const isAdminRightsRequired of [false, true, undefined]) {
        const { u, logs } = makeUpdater("0.2.40");
        const spawned = [];
        u.spawnLog = (cmd, args) => {
          logs.push(["info", `Executing: ${cmd} with args: ${args}`]);
          spawned.push([cmd, args]);
          return Promise.resolve(true);
        };
        u.downloadedUpdateHelper = { file: "C:\\Users\\p\\AppData\\Local\\brawl-online-launcher-updater\\pending\\Brawl-Online-Setup-0.2.41.exe", packageFile: null };
        const saved = process.resourcesPath;
        process.resourcesPath = "C:\\Program Files\\Brawl Online\\resources";
        const answer = u.doInstall({ isSilent, isForceRunAfter, isAdminRightsRequired });
        process.resourcesPath = saved;
        rows.nsis.push({ options: [isSilent, isForceRunAfter, enc(isAdminRightsRequired)], answer, spawned, logs });
      }
    }
  }
  const unlinkSync = fs.unlinkSync;
  const execFileSync = child_process.execFileSync;
  const saved = { join: path.join, dirname: path.dirname, basename: path.basename, isAbsolute: path.isAbsolute };
  const cases = [
    ["/home/p/Apps/Brawl-Online-0.2.40-x86_64.AppImage", "/home/p/.cache/brawl-online-launcher-updater/pending/Brawl-Online-0.2.41-x86_64.AppImage"],
    ["/home/p/Apps/BrawlOnline.AppImage", "/c/pending/Brawl-Online-0.2.41-x86_64.AppImage"],
    ["/home/p/Apps/Brawl-Online-0.2.41-x86_64.AppImage", "/c/pending/Brawl-Online-0.2.41-x86_64.AppImage"],
    ["/home/p/Apps/Brawl Online 1.2.AppImage", "/c/pending/Brawl-Online-0.2.41-x86_64.AppImage"],
    ["/home/p/Apps/v1.2.3.AppImage", "/c/pending/new.AppImage"],
    ["relative/Brawl.AppImage", "/c/pending/x.AppImage"],
    ["/home/p/with\0nul.AppImage", "/c/pending/x.AppImage"],
    [undefined, "/c/pending/x.AppImage"],
    ["/home/p/x.AppImage", null],
  ];
  for (const [appImage, installer] of cases) {
    for (const isForceRunAfter of [false, true]) {
      const { u, logs } = makeUpdater("0.2.40", "linux");
      const calls = [];
      fs.unlinkSync = (p) => calls.push(["unlink", p]);
      child_process.execFileSync = (cmd, args, opts) => {
        calls.push(["execFileSync", cmd, args, opts && opts.env ? Object.keys(opts.env).filter((k) => k.startsWith("APPIMAGE")).sort().map((k) => [k, opts.env[k]]) : null]);
        return "";
      };
      u.spawnLog = (cmd, args, env) => {
        calls.push(["spawnLog", cmd, args, Object.keys(env).filter((k) => k.startsWith("APPIMAGE")).sort().map((k) => [k, env[k]])]);
        return Promise.resolve(true);
      };
      u.on("appimage-filename-updated", (p) => calls.push(["appimage-filename-updated", p]));
      u.on("error", (e) => calls.push(["error", e.message]));
      u.downloadedUpdateHelper = installer == null ? null : { file: installer };
      Object.assign(path, { join: path.posix.join, dirname: path.posix.dirname, basename: path.posix.basename, isAbsolute: path.posix.isAbsolute });
      const env = process.env.APPIMAGE;
      if (appImage === undefined) delete process.env.APPIMAGE;
      else process.env.APPIMAGE = appImage;
      let answer;
      try {
        answer = u.doInstall({ isSilent: false, isForceRunAfter });
      } catch (e) {
        answer = { error: errOf(e) };
      }
      if (env === undefined) delete process.env.APPIMAGE;
      else process.env.APPIMAGE = env;
      Object.assign(path, saved);
      fs.unlinkSync = unlinkSync;
      child_process.execFileSync = execFileSync;
      rows.appimage.push({ appImage: enc(appImage), installer, isForceRunAfter, answer, calls, logs });
    }
  }
  return rows;
}

(async () => {
  out.decide = await decide();
  out.urls = urls();
  out.progress = progress();
  out.texts = texts();
  out.installs = installs();
  process.stdout.write(JSON.stringify(out) + "\n");
})();
