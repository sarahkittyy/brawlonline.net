/* /link/ (docs/design/tournaments.md section 21): connects a Brawl Online account to a start.gg
   account. Both ways end here, with both accounts and the question:

   - From the launcher: its Link opens start.gg's consent page in the browser, and accounts sends the
     browser here. Nobody need be logged in on the site: accounts gave this browser a key to what
     start.gg said (a cookie this script cannot read), good for ten minutes, and says whose account it is
     (GET /v1/link/startgg/pending).
   - From the site (an organizer's sign-up links here): without anything waiting, the login
     (/login/?next=/link/, BrawlAuth.requireLogin), then, unless the account is linked already, a link
     asked for (POST /v1/me/links/startgg) and the address it answers with: start.gg's consent page.

   Approve files the link (POST /v1/link/startgg/pending); Cancel drops it and goes to the home page. */
(function () {
  "use strict";

  const $ = (id) => document.getElementById(id);
  // When this tab last sent the browser to start.gg: coming back within a minute with nothing
  // waiting (Back from its page) must not send it straight there again.
  const SENT = "brawlonline.link.sent";

  function show(id) {
    ["confirm", "done", "already", "off"].forEach((other) => ($(other).hidden = other !== id));
  }

  /** One account's line: whose it is, its name, and what else names it (a code, an address). */
  function account(where, name, detail, href) {
    const row = document.createElement("div");
    row.className = "account";
    const plate = document.createElement("span");
    plate.className = "plate";
    plate.textContent = where;
    const who = document.createElement(href ? "a" : "span");
    who.className = "who";
    who.textContent = name;
    if (href) {
      who.href = href;
      who.rel = "noopener noreferrer";
      who.target = "_blank";
    }
    row.append(plate, who);
    if (detail) {
      const more = document.createElement("span");
      more.className = "detail";
      more.textContent = detail;
      row.append(more);
    }
    return row;
  }

  /** `startgg`: {name, id, url}; `brawl`: {displayName, connectCode}. */
  function accounts(el, startgg, brawl) {
    const rows = [];
    if (startgg) rows.push(account("start.gg", startgg.name || startgg.id, "", startgg.url || null));
    rows.push(account("Brawl Online", brawl.displayName, brawl.connectCode || "", null));
    $(el).replaceChildren(...rows);
  }

  function fail(err) {
    $("off-text").textContent = err && err.message ? err.message : "Something went wrong. Try again later.";
    show("off");
  }

  async function toStartgg() {
    const answer = await BrawlAuth.api("/v1/me/links/startgg", { method: "POST", json: {} });
    sessionStorage.setItem(SENT, String(Date.now()));
    location.assign(answer.url);
  }

  const PENDING = "/v1/link/startgg/pending";

  /** One of the calls this browser's key is for: its answer, null when nothing waits. */
  async function pending(method) {
    const response = await fetch(PENDING, { method, credentials: "same-origin", cache: "no-store" });
    if (response.status === 204) return null;
    const body = await response.json().catch(() => null);
    if (response.ok) return body;
    if (response.status === 404 && method === "GET") return null;
    throw new Error((body && body.error && body.error.message) || "Something went wrong. Try again later.");
  }

  function ask(waiting, brawl) {
    sessionStorage.removeItem(SENT);
    accounts("confirm-accounts", waiting && waiting.startgg, brawl);
    show("confirm");
    $("approve").addEventListener("click", async () => {
      $("approve").disabled = true;
      $("error").hidden = true;
      try {
        if (!waiting) {
          // Nothing came back from start.gg yet: there first.
          await toStartgg();
          return;
        }
        const linked = await pending("POST");
        accounts("done-accounts", linked.startgg, linked.account);
        show("done");
      } catch (err) {
        $("error").textContent = err.message;
        $("error").hidden = false;
        $("approve").disabled = false;
      }
    });
    $("cancel").addEventListener("click", async () => {
      $("cancel").disabled = true;
      await pending("DELETE").catch(() => {});
      location.assign("/");
    });
  }

  async function main() {
    try {
      const waiting = await pending("GET");
      if (waiting) {
        ask(waiting, waiting.account);
        return;
      }
      const session = await BrawlAuth.requireLogin();
      const links = await BrawlAuth.api("/v1/me/links");
      const linked = links.links.find((link) => link.platform === "startgg");
      if (linked) {
        accounts("already-accounts", linked, session.user);
        show("already");
        return;
      }
      if (Date.now() - Number(sessionStorage.getItem(SENT) || 0) < 60000) {
        ask(null, session.user);
        return;
      }
      await toStartgg();
    } catch (err) {
      fail(err);
    }
  }

  main();
})();
