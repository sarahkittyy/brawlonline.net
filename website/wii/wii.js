// The Wii downloads: which version the online ones are. A visitor who logs in (optional) gets them with their account in
// them (account.js).
"use strict";

(() => {
  const $ = (id) => document.getElementById(id);

  // The background video, as on the home page (script.js): still for who asks for less motion or data.
  const video = document.querySelector("video.bg");
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");
  const playVideo = () => {
    if (reduce.matches || (navigator.connection && navigator.connection.saveData)) video.pause();
    else video.play().catch(() => {}); // Blocked autoplay leaves the still.
  };
  playVideo();
  reduce.addEventListener("change", playVideo);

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
})();
