// The visitor's account in the Wii download: the file the app writes after a login (wii/app/signin_core.h, and the
// launcher's wii_card/src/profile.rs), put into the zip here in the browser. It holds the play key, so no server
// ever has a zip with one.
"use strict";

(() => {
  const PATH = "Project+/pf/plugins/bo-player.bin";
  // Project+ 3.2.1's own SD card for the Wii, as profile.rs `game_key` names it: the steps put these files on it.
  const GAME = "Project+:87ae4ef122dbbc280340c784572dd2b0";

  const CRC = Uint32Array.from({ length: 256 }, (_, n) => {
    for (let i = 0; i < 8; i++) n = n & 1 ? (n >>> 1) ^ 0xedb88320 : n >>> 1;
    return n;
  });
  const crc32 = (data) => ~data.reduce((crc, b) => (crc >>> 8) ^ CRC[(crc ^ b) & 255], -1) >>> 0;

  /** bo-player.bin for `user` (GET /v1/me/user-json). Throws when the app would refuse it. */
  function encode(user) {
    const plain = /^[!-~]+$/;
    const ok =
      plain.test(user.uid) &&
      plain.test(user.playKey) &&
      /^[A-Z]{2,4}#[1-9][0-9]{0,3}$/.test(user.connectCode) &&
      /[^ ]/.test(user.displayName) &&
      // eslint-disable-next-line no-control-regex
      !/[\x00-\x1f\x7f]/.test(user.displayName);
    const out = new Uint8Array(440);
    out.set([0x42, 0x57, 0x41, 0x31]); // BWA1
    let at = 4;
    for (const [text, size] of [[user.uid, 64], [user.playKey, 256], [user.connectCode, 9], [user.displayName, 61], [GAME, 42]]) {
      const bytes = new TextEncoder().encode(text);
      // (With the zero that ends it.)
      if (!ok || bytes.length >= size) throw new Error("Log out here and log in on the Wii instead.");
      out.set(bytes, at);
      at += size;
    }
    new DataView(out.buffer).setUint32(at, crc32(out.subarray(0, at)));
    return out;
  }

  /** `zip` (of tools/wii/release.py: no comment, no zip64) with one more file, stored. */
  function add(zip, path, data) {
    const end = zip.length - 22;
    const old = new DataView(zip.buffer, zip.byteOffset, zip.length);
    const u32 = (at) => old.getUint32(at, true);
    if (end < 0 || u32(end) !== 0x06054b50 || u32(end + 12) + u32(end + 16) !== end) {
      throw new Error("The download is damaged. Try again.");
    }
    const count = old.getUint16(end + 10, true);
    const dir = u32(end + 16);
    const name = new TextEncoder().encode(path);

    const out = new Uint8Array(zip.length + 30 + 46 + 2 * name.length + data.length);
    const view = new DataView(out.buffer);
    let at = 0;
    const bytes = (b) => (out.set(b, at), (at += b.length));
    const n16 = (...v) => v.forEach((n) => (view.setUint16(at, n, true), (at += 2)));
    const n32 = (...v) => v.forEach((n) => (view.setUint32(at, n, true), (at += 4)));
    // Version needed, flags, stored, 2026-01-01 00:00 as the other files, CRC, sizes, name's length, no extra field.
    const about = () => (n16(20, 0, 0, 0, (46 << 9) | (1 << 5) | 1), n32(crc32(data), data.length, data.length), n16(name.length, 0));

    bytes(zip.subarray(0, dir));
    n32(0x04034b50);
    about();
    bytes(name);
    bytes(data);
    const newDir = at;
    bytes(zip.subarray(dir, end));
    n32(0x02014b50);
    n16((3 << 8) | 20);
    about();
    n16(0, 0, 0);
    n32(0o644 * 65536, dir);
    bytes(name);
    const size = at - newDir;
    n32(0x06054b50);
    n16(0, 0, count + 1, count + 1);
    n32(size, newDir);
    n16(0);
    return out;
  }

  const WiiAccount = { encode, add, signIn: (zip, user) => add(zip, PATH, encode(user)) };
  if (typeof module !== "undefined") module.exports = WiiAccount;
  else window.WiiAccount = WiiAccount;
})();
