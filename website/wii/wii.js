// The Wii downloads: which version the online ones are, and the less-lag codes put into a visitor's own
// Project+/RSBE01.GCT, as tools/wii/low_lag_card.py does. The file never leaves the browser.
"use strict";

(() => {
  const HEADER = [0x00, 0xd0, 0xc0, 0xde, 0x00, 0xd0, 0xc0, 0xde];
  const END = [0xf0, 0, 0, 0, 0, 0, 0, 0];

  /** The file with the codes before its end mark. Throws what is wrong with it. */
  function patch(file, codes) {
    const at = (offset, bytes) => bytes.every((b, i) => file[offset + i] === b);
    if (file.length < 16 || file.length % 8 || !at(0, HEADER) || !at(file.length - 8, END)) {
      throw new Error("This is not a RSBE01.GCT.");
    }
    const view = new DataView(file.buffer, file.byteOffset, file.length);
    for (let i = 0; i < file.length - 8; i += 4) {
      const word = view.getUint32(i);
      const kind = word >>> 24;
      if ((kind === 0x04 || kind === 0xc2) && codes.places.includes(word & 0xffffff)) {
        throw new Error("This file already has less input lag.");
      }
    }
    const add = Uint8Array.from(codes.hex.match(/../g), (h) => parseInt(h, 16));
    if (file.length + add.length > codes.limit) throw new Error("There is no room in this file.");
    const out = new Uint8Array(file.length + add.length);
    out.set(file.subarray(0, file.length - 8));
    out.set(add, file.length - 8);
    out.set(END, out.length - 8);
    return out;
  }

  if (typeof module !== "undefined") {
    module.exports = { patch };
    return;
  }

  const $ = (id) => document.getElementById(id);

  fetch("/updates/launcher/latest-wii.yml", { cache: "no-store" })
    .then((r) => (r.ok ? r.text() : Promise.reject(new Error(String(r.status)))))
    .then((text) => {
      const version = /^version: ([\d.]+)$/m.exec(text);
      if (version) for (const e of document.querySelectorAll(".version")) e.textContent = `v${version[1]}`;
    })
    .catch(() => {
      // No release for the Wii yet.
      for (const e of document.querySelectorAll(".btn.online")) {
        e.removeAttribute("href");
        e.setAttribute("aria-disabled", "true");
      }
      for (const e of document.querySelectorAll(".version")) e.textContent = "Coming soon";
    });

  $("choose").addEventListener("click", () => $("file").click());
  $("file").addEventListener("change", async () => {
    const file = $("file").files[0];
    $("file").value = "";
    $("error").hidden = true;
    $("patched").textContent = "";
    if (!file) return;
    try {
      if (file.size > 1 << 20) throw new Error("This is not a RSBE01.GCT.");
      const out = patch(new Uint8Array(await file.arrayBuffer()), window.LAG_CODES);
      const url = URL.createObjectURL(new Blob([out], { type: "application/octet-stream" }));
      const a = document.createElement("a");
      a.href = url;
      a.download = "RSBE01.GCT";
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 60_000);
      $("patched").textContent = "Saved as RSBE01.GCT";
    } catch (e) {
      $("error").textContent = e.message;
      $("error").hidden = false;
    }
  });
})();
