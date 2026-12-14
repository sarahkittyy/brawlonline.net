/* eslint-disable */
/**
 * The launcher's own Electron and its safeStorage, with the profile in a scratch folder, for
 * tests/electron_live.rs to compare the Rust port's stored sessions with:
 *
 *   electron.exe safe_storage.probe.js <scratch userData> write <out.json>
 *       encrypts a list of texts, writes them as the launcher writes sessions.json (uid -> "enc:" + base64), and
 *       says what safeStorage answers to what is not a text or not its own bytes
 *   electron.exe safe_storage.probe.js <scratch userData> read <out.json>
 *       decrypts the sessions.json that is there: uid -> the token, or { error }
 *   electron.exe safe_storage.probe.js <scratch userData> short <out.json>
 *       decrypts "v10" and a few bytes (its own process: Chromium may not come back from it)
 *
 * Nothing is read or written outside the scratch folder.
 */
const { app, safeStorage } = require("electron");
const fs = require("fs");
const path = require("path");

const [userData, mode, outFile] = process.argv.slice(2);
if (!userData || !mode || !outFile) {
  console.error("safe_storage.probe.js <scratch userData> <write|read|short> <out.json>");
  process.exit(2);
}
app.setPath("userData", userData);
// (the launcher's name, as main.ts sets it: on macOS the keychain item is named after it)
app.setName("Brawl Online-dev");

const TEXTS = [
  "tok-1",
  "",
  "a",
  "0123456789abcdef",
  "0123456789abcdef0",
  "héllo ネコ \u{1f600}",
  "x".repeat(1000),
  "q7Jd0mYw3vX1kZ8sB5nR2tL9cF4hG6pA_-",
];

const attempt = (f) => {
  try {
    return { value: f() };
  } catch (e) {
    return { error: `${e.name}: ${e.message}` };
  }
};
const sessionsFile = path.join(userData, "sessions.json");
const out = { mode, electron: process.versions.electron, chrome: process.versions.chrome, platform: process.platform };
out.availableBeforeReady = attempt(() => safeStorage.isEncryptionAvailable());
out.encryptBeforeReady = attempt(() => safeStorage.encryptString("x").toString("base64"));
out.decryptBeforeReady = attempt(() => safeStorage.decryptString(Buffer.from("v10xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx")));

app.whenReady().then(() => {
  out.available = safeStorage.isEncryptionAvailable();
  if (mode === "write") {
    const sessions = {};
    out.texts = TEXTS;
    out.encrypted = TEXTS.map((text, i) => {
      const bytes = safeStorage.encryptString(text);
      sessions[`uid-${i}`] = `enc:${bytes.toString("base64")}`;
      return bytes.toString("base64");
    });
    fs.writeFileSync(sessionsFile, JSON.stringify({ version: 1, sessions }, null, 2));
    const own = safeStorage.encryptString("tok-1");
    const changed = Buffer.from(own);
    changed[changed.length - 1] ^= 1;
    out.errors = {
      encryptUndefined: attempt(() => safeStorage.encryptString(undefined)),
      encryptNumber: attempt(() => safeStorage.encryptString(5)),
      encryptNull: attempt(() => safeStorage.encryptString(null)),
      decryptEmpty: attempt(() => safeStorage.decryptString(Buffer.alloc(0))),
      decryptNoPrefix: attempt(() => safeStorage.decryptString(Buffer.from("tok-1"))),
      decryptV11: attempt(() => safeStorage.decryptString(Buffer.concat([Buffer.from("v11"), own.subarray(3)]))),
      decryptChanged: attempt(() => safeStorage.decryptString(changed)),
      decryptCut: attempt(() => safeStorage.decryptString(own.subarray(0, own.length - 1))),
      decryptNonceOnly: attempt(() => safeStorage.decryptString(own.subarray(0, 15))),
      decryptNonceAndTagOfNothing: attempt(() => safeStorage.decryptString(own.subarray(0, 31))),
      decryptText: attempt(() => safeStorage.decryptString("v10abc")),
      decryptNotUtf8: attempt(() => safeStorage.decryptString(safeStorage.encryptString("café"))),
    };
  } else if (mode === "read") {
    const sessions = JSON.parse(fs.readFileSync(sessionsFile, "utf8")).sessions;
    out.sessions = {};
    for (const [uid, stored] of Object.entries(sessions)) {
      const got = stored.startsWith("enc:")
        ? attempt(() => safeStorage.decryptString(Buffer.from(stored.slice(4), "base64")))
        : { value: stored };
      out.sessions[uid] = "error" in got ? { error: got.error } : got.value;
    }
  } else if (mode === "short") {
    // Written first: this may be the last thing the process does.
    fs.writeFileSync(outFile, JSON.stringify({ ...out, short: "started" }, null, 2));
    out.short = [3, 4, 14].map((n) => attempt(() => safeStorage.decryptString(Buffer.from("v10" + "x".repeat(n - 3)))));
  }
  fs.writeFileSync(outFile, JSON.stringify(out, null, 2));
  // quit, not exit: Chromium writes the profile's Local State (with safeStorage's key) as it closes.
  app.quit();
});
