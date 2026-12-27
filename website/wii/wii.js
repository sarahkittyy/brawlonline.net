// The Wii downloads: which version the online ones are, and the less-lag codes put into a visitor's own
// Project+/RSBE01.GCT, as tools/wii/low_lag_card.py does. The file never leaves the browser. A visitor who logs in
// (optional) gets the online ones with their account in them (account.js).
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
      if (version) $("version").textContent = `v${version[1]}`;
    })
    .catch(() => {
      // No release for the Wii yet.
      for (const e of document.querySelectorAll(".btn.feed")) {
        e.removeAttribute("href");
        e.setAttribute("aria-disabled", "true");
      }
      $("version").textContent = "Coming soon";
    });

  function save(data, name, type) {
    const url = URL.createObjectURL(new Blob([data], { type }));
    const a = document.createElement("a");
    a.href = url;
    a.download = name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 60_000);
  }

  function say(id, text) {
    $(id).textContent = text;
    $(id).hidden = !text;
  }

  // ---- the account
  function showAccount(session) {
    const user = session && session.user;
    $("who").textContent = user ? `${user.displayName} ${user.connectCode}`.trim() : "Optional - Skips signup on an actual Wii";
    $("log-in").hidden = !!user;
    $("log-out").hidden = !user;
    $("private").hidden = !user;
    $("then-log-in").hidden = !!user;
  }
  showAccount(BrawlAuth.session());
  BrawlAuth.onChange(showAccount);
  BrawlAuth.refresh();
  $("account").hidden = false;

  $("log-in").addEventListener("click", () => {
    say("login-error", "");
    say("get-error", "");
    $("login").showModal();
  });
  $("cancel").addEventListener("click", () => $("login").close());
  $("login").addEventListener("close", () => ($("password").value = ""));
  $("login-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const email = $("email").value.trim();
    const password = $("password").value;
    if (!email || !password) return say("login-error", "Enter your email and password.");
    say("login-error", "");
    $("submit").disabled = true;
    try {
      await BrawlAuth.login(email, password);
      $("login").close();
    } catch (err) {
      say("login-error", err.message);
      $("password").select();
    } finally {
      $("submit").disabled = false;
    }
  });
  $("log-out").addEventListener("click", async () => {
    say("get-error", "");
    $("log-out").disabled = true;
    await BrawlAuth.logout();
    $("log-out").disabled = false;
  });

  // Logged in: the same zip, with the account put in here. Logged out, the link is a plain download.
  let getting = false;
  async function getLoggedIn(link) {
    say("get-error", "");
    try {
      const [zip, user] = await Promise.all([
        fetch(link.href).then(
          (r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error("The download failed. Try again."))),
          () => Promise.reject(new Error("Can't reach the server. Check your connection.")),
        ),
        BrawlAuth.api("/v1/me/user-json"),
      ]);
      const name = link.pathname.split("/").pop().replace(".zip", `-${user.connectCode.replace("#", "-")}.zip`);
      save(WiiAccount.signIn(new Uint8Array(zip), user), name, "application/zip");
    } catch (err) {
      say("get-error", err.message);
    }
  }
  for (const link of document.querySelectorAll(".btn.feed")) {
    link.addEventListener("click", async (e) => {
      if (!link.hasAttribute("href") || !BrawlAuth.session()) return;
      e.preventDefault();
      if (getting) return;
      getting = true;
      await getLoggedIn(link);
      getting = false;
    });
  }

  // ---- the codes alone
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
      save(out, "RSBE01.GCT", "application/octet-stream");
      $("patched").textContent = "Saved as RSBE01.GCT";
    } catch (e) {
      $("error").textContent = e.message;
      $("error").hidden = false;
    }
  });
})();
