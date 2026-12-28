// Brawl Online landing page.

// ---- Config ----------------------------------------------------------------
// Download links per OS. Placeholders until the first builds exist. Keep the hrefs
// in index.html (the no-JavaScript fallback) in step with these.
const DOWNLOADS = {
  windows: "/downloads/BrawlOnline-Setup.exe",
  macos: "/downloads/BrawlOnline.dmg",
  "macos-x64": "/downloads/BrawlOnline-x64.dmg",
  linux: "/downloads/BrawlOnline.AppImage",
  "linux-arm64": "/downloads/BrawlOnline-arm64.AppImage",
};
const OS_NAMES = {
  windows: "Windows",
  macos: "macOS",
  "macos-x64": "macOS (Intel)",
  linux: "Linux",
  "linux-arm64": "Linux (ARM64)",
};
// The launcher's update feed (electron-builder's latest*.yml). The button links the installer it names, so the
// version and size under the button are always those of the file it downloads. `stable` keeps the
// /downloads/ link (the same file, hard-linked by pp-release): an AppImage is run from where it is
// saved, and the launcher's updater renames one whose name holds a version to the new version's name at
// every update, breaking menu entries and Steam shortcuts to it. BrawlOnline.AppImage keeps its name.
const FEED_DIR = "/updates/launcher/";
const FEEDS = {
  windows: { feed: "latest.yml", file: /\.exe$/ },
  macos: { feed: "latest-mac.yml", file: /\.dmg$/, note: "Apple Silicon" },
  "macos-x64": { feed: "latest-mac-x64.yml", file: /\.dmg$/, note: "Intel" },
  linux: { feed: "latest-linux.yml", file: /\.AppImage$/, stable: true },
  "linux-arm64": { feed: "latest-linux-arm64.yml", file: /\.AppImage$/, stable: true },
};
// ----------------------------------------------------------------------------

/**
 * "windows" | "macos" | "macos-x64" | "linux" | "linux-arm64" | "mobile" | "unknown".
 * Pure, so it can be tested with any inputs: detectOS({ ua, platform, touchPoints, uaData, arch }).
 * arch is Chromium's userAgentData architecture ("arm", "x86"), which it gives only when asked
 * (getHighEntropyValues): its user agent and navigator.platform say x86_64 on every Linux and Intel
 * on every Mac. Safari and Firefox never tell an Intel Mac: it gets "macos", and the list has its link.
 * Firefox names the CPU in both ("Linux aarch64").
 */
function detectOS(env) {
  const ua = env.ua || "";
  const platform = env.platform || "";
  const uaData = env.uaData || null;
  // ChromeOS: none of the three builds is a fit there.
  if (/CrOS/.test(ua) || (uaData && /chrome ?os/i.test(uaData.platform || ""))) return "unknown";
  if ((uaData && uaData.mobile) || /Android|iPhone|iPad|iPod|Mobile|Windows Phone/i.test(ua)) return "mobile";
  const p = ((uaData && uaData.platform) || platform || "").toLowerCase();
  if (/^win/.test(p) || /Windows NT/.test(ua)) return "windows";
  if (/mac/.test(p) || /Mac OS X|Macintosh/.test(ua)) {
    // iPadOS asks for the desktop site with a Mac user agent; only a touch screen tells it apart.
    if (env.touchPoints > 1) return "mobile";
    return env.arch === "x86" ? "macos-x64" : "macos";
  }
  if (/linux/.test(p) || /Linux/.test(ua)) {
    // Includes the Steam Deck (x86_64).
    const arm = env.arch === "arm" || /aarch64|arm64|armv8/i.test(platform + " " + ua);
    return arm ? "linux-arm64" : "linux";
  }
  return "unknown";
}

async function currentOS() {
  const env = {
    ua: navigator.userAgent,
    platform: navigator.platform,
    touchPoints: navigator.maxTouchPoints || 0,
    uaData: navigator.userAgentData || null,
  };
  // Chromium tells an arm64 Linux machine or an Intel Mac apart only when asked.
  if (["linux", "macos"].includes(detectOS(env)) && env.uaData && env.uaData.getHighEntropyValues) {
    try {
      env.arch = (await env.uaData.getHighEntropyValues(["architecture"])).architecture;
    } catch (e) {
      // Not given: x86_64 Linux, Apple silicon Mac.
    }
  }
  return detectOS(env);
}

function setupDownloads(os) {
  const dl = document.getElementById("dl");
  const more = document.getElementById("more");
  const links = document.querySelectorAll("#other a[data-os]");
  links.forEach((a) => {
    a.href = DOWNLOADS[a.dataset.os];
    a.setAttribute("aria-label", "Download for " + OS_NAMES[a.dataset.os]);
  });

  const own = document.querySelector('#other a[data-os="' + os + '"]');
  if (own) {
    dl.href = DOWNLOADS[os];
    dl.querySelector("svg").replaceWith(own.querySelector("svg").cloneNode(true));
    dl.querySelector(".dl-label").textContent = "Download for " + OS_NAMES[os];
    showRelease(os, dl);
  } else {
    // Unknown OS or a phone: the neutral icon opens the list of all of them.
    dl.href = "#other";
    dl.addEventListener("click", (e) => {
      e.preventDefault();
      more.open = true;
      more.querySelector("a").focus({ preventScroll: true });
    });
  }
}

function setupVideo() {
  const video = document.querySelector("video.bg");
  if (!video) return;
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");
  const saveData = navigator.connection && navigator.connection.saveData;
  const sync = () => {
    if (reduce.matches || saveData) {
      video.pause();
    } else {
      video.play().catch(() => {}); // A missing file or a blocked autoplay leaves the dark page.
    }
  };
  sync();
  reduce.addEventListener("change", sync);
}

/**
 * { version, files: [{ url, size }] } from the launcher's update feed (latest*.yml).
 * Pure, so it can be tested with any feed text.
 */
function parseFeed(text) {
  const unquote = (v) => v.trim().replace(/^'(.*)'$/, "$1").replace(/^"(.*)"$/, "$1");
  const out = { version: "", files: [] };
  for (const line of text.split(/\r?\n/)) {
    let m;
    if ((m = /^version:(.*)$/.exec(line))) out.version = unquote(m[1]);
    else if ((m = /^  - url:(.*)$/.exec(line))) out.files.push({ url: unquote(m[1]), size: 0 });
    else if ((m = /^    size:(.*)$/.exec(line)) && out.files.length) {
      out.files[out.files.length - 1].size = Number(unquote(m[1])) || 0;
    }
  }
  return out;
}

function formatSize(bytes) {
  return Math.round(bytes / (1024 * 1024)) + " MB";
}

// Points the button at the feed's newest installer (a `stable` one keeps its /downloads/ link) and
// writes "v0.1.46 · 95 MB" under it. If the feed can't be read, the button keeps the stable
// /downloads/ link and the line stays empty.
async function showRelease(os, dl) {
  const meta = document.getElementById("dl-meta");
  const conf = FEEDS[os];
  try {
    const res = await fetch(FEED_DIR + conf.feed, { cache: "no-cache" });
    if (!res.ok) return;
    const feed = parseFeed(await res.text());
    const file = feed.files.find((f) => conf.file.test(f.url));
    if (!feed.version || !file) return;
    const url = FEED_DIR + encodeURIComponent(file.url);
    let size = file.size;
    if (!size) {
      // The Windows feed gives no size; ask the server.
      const head = await fetch(url, { method: "HEAD" });
      size = head.ok ? Number(head.headers.get("Content-Length")) || 0 : 0;
    }
    if (!conf.stable) dl.href = url;
    meta.textContent = ["v" + feed.version, size && formatSize(size), conf.note].filter(Boolean).join(" \u00b7 ");
  } catch (e) {
    // Offline or blocked: the stable link still works.
  }
}

// The FAQ and Credits dialogs, opened by the links at the top left (and by visiting /#faq or
// /#credits). The Credits link at the bottom of the FAQ swaps one for the other.
function setupDialogs() {
  if (typeof HTMLDialogElement !== "function") return; // Falls back to the :target view.
  // Opened as modals, the :target fallback must not show them a second time.
  document.documentElement.classList.add("js-dialog");
  for (const id of ["faq", "credits"]) setupDialog(id);
}

function setupDialog(id) {
  const dialog = document.getElementById(id);
  if (!dialog) return;
  const show = () => {
    for (const other of document.querySelectorAll("dialog[open]")) if (other !== dialog) other.close();
    if (!dialog.open) dialog.showModal();
  };
  for (const open of document.querySelectorAll(`a[href="#${id}"]`)) {
    open.addEventListener("click", (e) => {
      e.preventDefault();
      show();
    });
  }
  dialog.querySelector(".faq-close").addEventListener("click", (e) => {
    e.preventDefault();
    dialog.close();
  });
  // A click on the backdrop (the dialog element itself, outside its padding box) closes it.
  dialog.addEventListener("click", (e) => {
    if (e.target !== dialog) return;
    const r = dialog.getBoundingClientRect();
    const inside = e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom;
    if (!inside) dialog.close();
  });
  dialog.addEventListener("close", () => {
    if (location.hash === `#${id}`) history.replaceState(null, "", location.pathname + location.search);
  });
  const fromHash = () => {
    if (location.hash === `#${id}`) show();
  };
  window.addEventListener("hashchange", fromHash);
  fromHash();
}

// Rank badges (docs/design/ranked-tiers.md): Layerlab's 2D League Icon Pack with each division's numeral baked
// on. Hovering names the rank.
const RANK_TIERS = {
  bronze: "Bronze", silver: "Silver", gold: "Gold", emerald: "Emerald",
  diamond: "Diamond", master: "Master", legendary: "Legendary",
};
// The emblems' common silhouette (256 x 256), drawn dotted while a player is placing.
const RANK_OUTLINE =
  "M123 9 L112 16 L94 34 L49 35 L32 39 L27 46 L26 64 L17 69 L16 81 L22 116 L27 121 L30 174 L36 191 L52 207 " +
  "L75 223 L116 247 L131 249 L142 245 L194 213 L209 201 L220 188 L225 165 L227 124 L236 116 L240 97 L242 72 " +
  "L238 66 L228 65 L227 46 L222 39 L203 35 L159 34 L136 12 L130 9 Z";

// Badge images load only as their rows come into view (a few rows ahead where the browser can tell, through
// IntersectionObserver's scrollMargin), so a visitor who never scrolls down the list never fetches the lower
// tiers' emblems. Until its image is in, a badge shows the emblems' silhouette in its tier's colour; the image
// fades in over it. The first page's top rows load before the card shows (setupLeaderboard).
const BADGE_AHEAD = "160px 0px";
let badgeObserver = null;

function watchBadge(img) {
  if (typeof IntersectionObserver !== "function") return void loadBadge(img);
  if (!badgeObserver) {
    badgeObserver = new IntersectionObserver((entries) => {
      for (const e of entries) if (e.isIntersecting) loadBadge(e.target);
    }, { rootMargin: BADGE_AHEAD, scrollMargin: BADGE_AHEAD });
  }
  badgeObserver.observe(img);
}

// Starts a badge's image if it hasn't started; resolves once it has loaded or failed (a failed one keeps the
// silhouette).
function loadBadge(img) {
  if (badgeObserver) badgeObserver.unobserve(img);
  const src = img.dataset.src;
  if (!src) return Promise.resolve();
  delete img.dataset.src;
  const badge = img.parentNode;
  return new Promise((resolve) => {
    img.addEventListener("load", () => { badge.classList.add("ready"); resolve(); }, { once: true });
    img.addEventListener("error", () => resolve(), { once: true });
    img.src = src;
    // Already in the browser's memory (another row of the same rank): no fade.
    if (img.complete && img.naturalWidth) badge.classList.add("ready", "instant");
  });
}

// The emblems' silhouette as an <svg>.
function outlineSvg(cls) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 256 256");
  svg.setAttribute("aria-hidden", "true");
  if (cls) svg.setAttribute("class", cls);
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", RANK_OUTLINE);
  svg.appendChild(path);
  return svg;
}

// The badge for a leaderboard entry, or null without a rank (an older server).
function rankBadge(entry) {
  const badge = document.createElement("span");
  badge.className = "rb";
  badge.tabIndex = 0;
  const left = Number(entry.setsToPlace) || 0;
  if (left > 0) {
    badge.dataset.tier = "placing";
    badge.dataset.name = left === 1 ? "Placing: 1 more ranked set" : "Placing: " + left + " more ranked sets";
    badge.appendChild(outlineSvg(""));
    const tag = document.createElement("span");
    tag.className = "rb-tag";
    tag.textContent = left + " more";
    badge.appendChild(tag);
    return badge;
  }
  const rank = entry.rank;
  const name = rank && RANK_TIERS[rank.tier];
  if (!name) return null;
  const division = rank.tier === "legendary" ? 0 : Number(rank.division);
  if (rank.tier !== "legendary" && ![1, 2, 3].includes(division)) return null;
  const label = division ? name + " " + division : name;
  badge.dataset.tier = rank.tier;
  badge.dataset.name = label;
  badge.appendChild(outlineSvg("rb-ph"));
  const img = document.createElement("img");
  img.dataset.src = "assets/ranks/" + rank.tier + (division ? "-" + division : "") + ".png";
  img.alt = label;
  img.width = 128;
  img.height = 128;
  badge.appendChild(img);
  watchBadge(img);
  return badge;
}

// ---- The Ranked leaderboard ---------------------------------------------------
// GET /v1/ranked/leaderboard from the accounts API (same origin; server/crates/accounts/src/leaderboard.rs):
// keyset pages (`next` is the cursor for `after`), and `q` keeps only the players whose name or connect code
// holds it, each with their position on the whole board. The server allows 30 pages a minute and 600 an
// hour per IP (the launcher's leaderboard on the same connection counts too); this page keeps under that
// by itself:
// - the first page is LB_FIRST rows, enough to fill the card and show its scroll bar; later pages are
//   LB_PAGE rows, asked for only when the list is scrolled to within LB_AHEAD px of its end, one at a time;
// - every request takes a token from a bucket of LB_BURST that refills one every LB_REFILL_MS, so no
//   minute holds more than 30 (10 at once, then one every 3 s); without a token it waits;
// - a search waits for a pause in typing (LB_DEBOUNCE_MS) and starts at most one a second
//   (LB_SEARCH_GAP_MS), as the launcher's search box does;
// - a search's rows are kept for LB_KEEP_MS (the last LB_KEEP searches), so typing it again or clearing
//   the box asks for nothing; the whole board's rows are kept for as long as the page is open;
// - a 429 holds every request for its Retry-After and shows the server's message until then;
// - a page that fails is asked for again only on a scroll at least LB_RETRY_MS later; if the first page
//   fails, the leaderboard stays hidden.
const LB_URL = "/v1/ranked/leaderboard";
const LB_FIRST = 30;
const LB_PAGE = 50;
const LB_AHEAD = 400;
const LB_BURST = 10;
const LB_REFILL_MS = 3000;
const LB_DEBOUNCE_MS = 300;
const LB_SEARCH_GAP_MS = 1000;
const LB_KEEP_MS = 60000;
const LB_KEEP = 10;
const LB_RETRY_MS = 10000;
const LB_MAX_QUERY = 64;
const LB_BADGES_FIRST = 10; // the card is ten rows tall
const LB_BADGE_WAIT_MS = 1500;
// The launcher's own words (leaderboard_page.messages.ts).
const LB_TEXT = {
  search: "Search by name or code",
  clear: "Clear search",
  noMatches: (q) => `No ranked player matches "${q}".`,
  players: (n) => (n === 1 ? "1 ranked player" : n + " ranked players"),
};

/**
 * A token bucket of `size` tokens that refills one every `refillMs`. take(now) spends a token and gives 0,
 * or, without a whole one, gives the ms until there is one. Pure apart from its own state.
 */
function tokenBucket(size, refillMs) {
  let tokens = size;
  let at = null;
  return {
    take(now) {
      if (at !== null) tokens = Math.min(size, tokens + (now - at) / refillMs);
      at = now;
      if (tokens >= 1) {
        tokens -= 1;
        return 0;
      }
      return Math.ceil((1 - tokens) * refillMs);
    },
  };
}

// One leaderboard row. Everything from the server goes in as text.
function leaderboardRow(e) {
  const tr = document.createElement("tr");
  const cell = (cls, text) => {
    const td = document.createElement("td");
    td.className = cls;
    td.textContent = text;
    tr.appendChild(td);
  };
  cell("pos", String(e.position));
  cell("rank", "");
  const badge = rankBadge(e);
  if (badge) tr.lastChild.appendChild(badge);
  cell("name", "");
  // The name opens the player's profile (/profile/<code>, docs/design/profiles.md).
  const code = String(e.connectCode || "");
  const name = document.createElement(code ? "a" : "span");
  name.textContent = String(e.displayName || "");
  if (code) name.href = "/profile/" + encodeURIComponent(code.replace("#", "-").toLowerCase());
  tr.lastChild.appendChild(name);
  cell("code", code);
  cell("rating", Number(e.rating).toFixed(1));
  return tr;
}

// The leaderboard card: rank badge and rating, one decimal, as the launcher shows it. Hidden until the first
// page has loaded, and for good if it can't be read or nobody is rated yet.
function setupLeaderboard() {
  const section = document.getElementById("top10");
  const scroller = document.getElementById("top-scroll");
  const status = document.getElementById("top-status");
  const bar = document.getElementById("top-bar");
  const box = document.getElementById("top-search");
  const input = document.getElementById("top-q");
  const button = document.getElementById("top-search-btn");
  const board = newList("", document.getElementById("top-rows"));
  if (!section || !scroller || !status || !bar || !box || !input || !button || !board.body) return;
  const thumb = bar.firstElementChild;
  const table = board.body.parentNode;
  const bucket = tokenBucket(LB_BURST, LB_REFILL_MS);
  const searches = new Map(); // lower-cased search text -> its list, oldest first
  let active = board;
  let shown = false;
  let heldUntil = 0; // after a 429
  let heldMessage = "";
  let wakeTimer = 0;
  let scrollFrame = 0;

  function newList(q, body) {
    return {
      q, body: body || document.createElement("tbody"), seen: new Set(), next: null, started: false,
      done: false, loading: false, waiting: false, failedAt: 0, keptAt: Date.now(), scrollTop: 0,
    };
  }

  // Near the end of the rows; never while the card is not laid out (hidden), where every list looks short.
  function nearEnd() {
    if (!scroller.clientHeight) return false;
    return scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < LB_AHEAD;
  }

  function updateStatus() {
    let text = "";
    let busy = false;
    if (heldUntil > Date.now()) text = heldMessage;
    else if (active.loading || active.waiting) busy = true;
    else if (active.q && active.done && active.seen.size === 0) text = LB_TEXT.noMatches(active.q);
    status.textContent = text;
    status.classList.toggle("busy", busy && !text);
    status.hidden = !text && !busy;
    scroller.setAttribute("aria-busy", String(busy));
    updateBar();
  }

  // The drawn scroll bar: the thumb's size and place follow the rows' scroll; hidden when they all fit.
  function updateBar() {
    const room = scroller.scrollHeight - scroller.clientHeight;
    bar.hidden = room < 1 || !scroller.clientHeight;
    if (bar.hidden) return;
    const track = bar.clientHeight;
    const height = Math.max(24, (track * scroller.clientHeight) / scroller.scrollHeight);
    thumb.style.height = height + "px";
    thumb.style.transform = "translateY(" + ((track - height) * Math.min(1, scroller.scrollTop / room)) + "px)";
  }

  // Dragging the thumb scrolls the rows; a press on the track above or below it scrolls a screenful.
  bar.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    if (e.target !== thumb) {
      const above = e.clientY < thumb.getBoundingClientRect().top;
      scroller.scrollBy({ top: (above ? -1 : 1) * scroller.clientHeight * 0.9 });
      return;
    }
    const startY = e.clientY;
    const startTop = scroller.scrollTop;
    const perPx = (scroller.scrollHeight - scroller.clientHeight) / Math.max(1, bar.clientHeight - thumb.offsetHeight);
    bar.setPointerCapture(e.pointerId);
    bar.classList.add("drag");
    const move = (ev) => {
      scroller.scrollTop = startTop + (ev.clientY - startY) * perPx;
    };
    const up = () => {
      bar.classList.remove("drag");
      bar.removeEventListener("pointermove", move);
      bar.removeEventListener("pointerup", up);
      bar.removeEventListener("pointercancel", up);
    };
    bar.addEventListener("pointermove", move);
    bar.addEventListener("pointerup", up);
    bar.addEventListener("pointercancel", up);
  });

  function wake(ms) {
    clearTimeout(wakeTimer);
    wakeTimer = setTimeout(pump, ms);
  }

  // Asks for the shown list's next page if it needs one and a request may go now; otherwise waits.
  function pump() {
    const list = active;
    list.waiting = false;
    if (list.loading || list.done) return updateStatus();
    if (list.started && !nearEnd()) return updateStatus();
    const now = Date.now();
    if (list.failedAt && (!shown || now - list.failedAt < LB_RETRY_MS)) return updateStatus();
    if (heldUntil > now) {
      wake(heldUntil - now);
      return updateStatus();
    }
    const wait = bucket.take(now);
    if (wait > 0) {
      list.waiting = true;
      wake(wait);
      return updateStatus();
    }
    load(list);
  }

  async function load(list) {
    list.loading = true;
    list.failedAt = 0;
    updateStatus();
    // changes=false: the card shows no 24-hour moves, so the server skips working them out.
    const params = new URLSearchParams({ limit: String(list.started ? LB_PAGE : LB_FIRST), changes: "false" });
    if (list.next) params.set("after", list.next);
    if (list.q) params.set("q", list.q);
    try {
      const res = await fetch(LB_URL + "?" + params, { cache: "no-cache" });
      if (res.status === 429) {
        const secs = Number(res.headers.get("Retry-After"));
        heldUntil = Date.now() + (secs > 0 ? secs : 10) * 1000;
        heldMessage = "";
        try {
          heldMessage = String((await res.json()).error.message || "");
        } catch (e) {
          // No message: the list just waits.
        }
      } else if (res.ok) {
        append(list, await res.json());
      } else {
        list.failedAt = Date.now();
      }
    } catch (e) {
      // Offline or blocked: the page works without it.
      list.failedAt = Date.now();
    }
    list.loading = false;
    if (list === active) pump();
    else updateStatus();
  }

  function append(list, page) {
    const entries = page && Array.isArray(page.entries) ? page.entries : [];
    for (const e of entries) {
      // A player who dropped below the cursor between two pages comes again: once is enough.
      const id = String(e.uid || e.connectCode || e.position);
      if (list.seen.has(id)) continue;
      list.seen.add(id);
      list.body.appendChild(leaderboardRow(e));
    }
    list.started = true;
    list.next = page && typeof page.next === "string" && page.next ? page.next : null;
    list.done = !list.next || !entries.length;
    if (list === board && !shown) {
      if (!board.seen.size) return; // Nobody rated yet: stays hidden.
      const total = Number(page.total) || 0;
      document.getElementById("top-total").textContent = LB_TEXT.players(total);
      shown = true;
      // The rows the card shows first get their badges before it appears (at most LB_BADGE_WAIT_MS), so it
      // doesn't come up with empty badges; the rest load as they are scrolled to.
      const first = Array.from(board.body.rows).slice(0, LB_BADGES_FIRST);
      const imgs = first.map((tr) => tr.querySelector(".rb img")).filter(Boolean);
      Promise.race([
        Promise.all(imgs.map(loadBadge)),
        new Promise((resolve) => setTimeout(resolve, LB_BADGE_WAIT_MS)),
      ]).then(() => {
        section.hidden = false;
        document.getElementById("top-hint").hidden = false;
        pump();
      });
    }
  }

  function show(list) {
    if (list === active) return;
    active.scrollTop = scroller.scrollTop;
    table.replaceChild(list.body, active.body);
    active = list;
    scroller.scrollTop = list.scrollTop;
    pump();
  }

  // ---- Search: the magnifier opens a box over the title; clearing it shows the whole board again. ----
  let applied = "";
  let lastSearchAt = -Infinity;
  let searchTimer = 0;

  function applySearch(q) {
    clearTimeout(searchTimer);
    applied = q;
    if (!q) return show(board);
    const key = q.toLowerCase();
    let list = searches.get(key);
    if (list && Date.now() - list.keptAt > LB_KEEP_MS) list = null;
    searches.delete(key);
    if (!list) {
      list = newList(q);
      lastSearchAt = Date.now();
    }
    searches.set(key, list);
    for (const [k, l] of searches) {
      if (searches.size <= LB_KEEP) break;
      if (l === list) continue;
      searches.delete(k);
      if (badgeObserver) for (const img of l.body.querySelectorAll("img[data-src]")) badgeObserver.unobserve(img);
    }
    show(list);
  }

  // The search to run for the box's text: trimmed, after a pause in typing, at most one a second.
  function onText(now) {
    const wanted = Array.from(input.value.trim()).slice(0, LB_MAX_QUERY).join("");
    clearTimeout(searchTimer);
    if (wanted === applied) return;
    if (!wanted) return applySearch("");
    const gap = lastSearchAt + LB_SEARCH_GAP_MS - Date.now();
    const wait = now ? Math.max(0, gap) : Math.max(LB_DEBOUNCE_MS, gap);
    searchTimer = setTimeout(() => applySearch(wanted), wait);
  }

  function setOpen(open) {
    box.classList.toggle("open", open);
    section.classList.toggle("searching", open);
    button.setAttribute("aria-expanded", String(open));
    button.setAttribute("aria-label", open ? LB_TEXT.clear : LB_TEXT.search);
    input.tabIndex = open ? 0 : -1;
    if (open) {
      input.focus({ preventScroll: true });
    } else {
      input.value = "";
      onText(true);
    }
  }

  button.addEventListener("click", () => {
    const open = !box.classList.contains("open");
    setOpen(open);
    if (!open) button.focus();
  });
  input.addEventListener("input", () => onText(false));
  input.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      setOpen(false);
      button.focus();
    } else if (e.key === "Enter") {
      e.preventDefault();
      onText(true);
    }
  });
  // Leaving an empty box closes it.
  input.addEventListener("blur", (e) => {
    if (!input.value.trim() && e.relatedTarget !== button) setOpen(false);
  });

  scroller.addEventListener("scroll", () => {
    if (!scrollFrame) {
      scrollFrame = requestAnimationFrame(() => {
        scrollFrame = 0;
        updateBar();
        pump();
      });
    }
  }, { passive: true });
  window.addEventListener("resize", () => pump());
  pump();
}

// The "!" on the Blog button (index.html, style.css): shown while the newest post was published
// after the one the visitor last saw on /blog. Opening /blog leaves a cookie with its newest post's
// publish time (accounts, blog.rs SEEN_COOKIE); /v1/blog/latest says when the newest was published.
// Someone who has never opened the blog gets it for a post from the last BLOG_NEW_DAYS days.
const BLOG_SEEN_COOKIE = "bo_blog_seen";
const BLOG_NEW_DAYS = 30;

/** Whether the badge shows. Pure (Unix seconds; seen is null without the cookie). */
function blogHasNew(latestSecs, seenSecs, nowSecs) {
  if (!Number.isFinite(latestSecs) || latestSecs <= 0) return false;
  if (seenSecs === null || !Number.isFinite(seenSecs)) return nowSecs - latestSecs < BLOG_NEW_DAYS * 86400;
  return latestSecs > seenSecs;
}

function blogSeenSecs() {
  for (const part of document.cookie.split(";")) {
    const [name, value] = part.trim().split("=");
    if (name === BLOG_SEEN_COOKIE) return Number(value);
  }
  return null;
}

async function setupBlogBadge() {
  const pill = document.querySelector(".blog-pill");
  const badge = pill && pill.querySelector(".new-badge");
  if (!badge) return;
  let latest = null;
  try {
    const res = await fetch("/v1/blog/latest", { cache: "no-cache" });
    if (!res.ok) return;
    latest = (await res.json()).latest;
  } catch (e) {
    return; // Offline or blocked: no badge.
  }
  if (!latest) return;
  const sync = () => {
    const show = blogHasNew(Number(latest.publishedAt), blogSeenSecs(), Date.now() / 1000);
    badge.hidden = !show;
    pill.classList.toggle("has-new", show);
    if (show) {
      pill.title = "New post: " + String(latest.title || "");
      pill.setAttribute("aria-label", "Blog (new post: " + String(latest.title || "") + ")");
    } else {
      pill.removeAttribute("title");
      pill.removeAttribute("aria-label");
    }
  };
  sync();
  // Back from the blog (the page restored from the back/forward cache): the cookie is new.
  window.addEventListener("pageshow", sync);
}

/**
 * The launcher link a Discord activity's button opens (the launcher's renderer/lib/discord): `/?join=KFQB`
 * joins that room, `/?watch=<stream>` watches that live game on the Spectate tab. Discord's buttons
 * take only web links, so the page hands them on as brawlonline:// links; without the launcher the
 * page is the download page. `/?mod=247084`, the link the launcher's Skins page copies, opens that
 * GameBanana mod's page there. Pure: launcherLink("?join=KFQB").
 */
function launcherLink(search) {
  const q = new URLSearchParams(search || "");
  const join = (q.get("join") || "").toUpperCase();
  if (/^[BCDFGHJKLMNPQRSTVWXZ]{4}$/.test(join)) {
    return "brawlonline://room/join?code=" + join;
  }
  const watch = (q.get("watch") || "").toLowerCase();
  if (/^[0-9a-f]{12}$/.test(watch)) {
    return "brawlonline://watch?stream=" + watch;
  }
  const mod = q.get("mod") || "";
  if (/^[1-9][0-9]{0,9}$/.test(mod)) {
    return "brawlonline://mod?id=" + mod;
  }
  return null;
}

function openLauncherLink() {
  const link = launcherLink(window.location.search);
  if (link) {
    window.location.href = link;
  }
}

window.BrawlOnline = { detectOS, parseFeed, blogHasNew, launcherLink, tokenBucket, DOWNLOADS };
openLauncherLink();
currentOS().then(setupDownloads);
setupVideo();
setupDialogs();
setupLeaderboard();
setupBlogBadge();
