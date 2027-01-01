// brawlonline.net/t/<code>: a tournament as anyone sees it (docs/design/tournaments-ui.md §8): its head, what is
// being played, and the bracket, entrants, results and details of the event shown. It reads
// GET /v1/tournaments/<code> without a session and reads it again by itself; nothing on the page logs in,
// reports or chats. Its links open the launcher: brawlonline://tournament/<code>?event=<n>, and
// &set=<id>&watch=1 to watch a set (launcher/src/common/brawl_link.ts).
// Everything from the server goes into the page as text (textContent), never as HTML: names are typed by
// players and TOs. The words are the launcher's (launcher/src/renderer/pages/tournaments/tournaments.messages.ts).
"use strict";

(() => {
  const CODE_RE = /^[BCDFGHJKLMNPQRSTVWXZ]{6}$/;
  const TABS = ["bracket", "entrants", "results", "details"];
  const TAB_NAMES = { bracket: "Bracket", entrants: "Entrants", results: "Results", details: "Details" };
  const PHASES = {
    registration: "Registration",
    "check-in": "Check-in",
    running: "Running",
    complete: "Complete",
    cancelled: "Cancelled",
  };

  // P+ v3.2's stages by id, as the launcher names them (launcher/src/common/stages.ts): every stage, since a
  // tournament's games are played on whatever its ruleset lists.
  const STAGES = {
    1: "Battlefield", 2: "Final Destination", 3: "Delfino's Secret", 4: "Luigi's Mansion", 5: "Metal Cavern",
    6: "Bowser's Castle", 7: "Kongo Jungle", 8: "Rumble Falls", 9: "Temple of Time", 11: "Norfair",
    12: "Frigate Husk", 13: "Yoshi's Island", 14: "Halberd", 19: "Lylat Cruise", 20: "Saffron City",
    21: "Spear Pillar", 22: "Port Town Aero Dive", 23: "Infinite Glacier", 24: "Flat Zone 2", 25: "Castle Siege",
    28: "Wario Land", 29: "Distant Planet", 30: "Skyworld", 31: "Fountain of Dreams", 32: "Fourside",
    33: "Smashville", 34: "Shadow Moses Island", 35: "Green Hill Zone", 36: "PictoChat", 37: "Hanenbow",
    41: "Hyrule Temple", 42: "Yoshi's Story", 43: "Jungle Japes", 44: "Onett", 45: "Dream Land",
    46: "Pokémon Stadium 2", 47: "Peach's Castle", 48: "Corneria", 49: "Big Blue", 50: "Planet Zebes",
    51: "Hyrule Castle", 55: "Training Room", 64: "Dracula's Castle", 65: "Mario Circuit", 66: "Clock Town",
    67: "Sky Sanctuary Zone", 68: "Dead Line", 69: "Dinosaur Land", 70: "Minecart Madness", 71: "Golden Temple",
    72: "Bell Tower", 73: "Ceres Space Colony", 74: "Cookie Country", 75: "Venus Lighthouse",
    76: "Mushroom Kingdom", 77: "WarioWare, Inc.", 78: "Subspace", 79: "Rainbow Cruise", 80: "Poké Floats",
    81: "Pirate Ship", 82: "Venom",
  };

  // How often the tournament is read again (seconds), by what is going on.
  const POLL_LIVE = 15;
  const POLL_BEFORE = 60;
  const POLL_AFTER_ERROR = [30, 60];

  // ---------------------------------------------------------------- small things

  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined && text !== null) e.textContent = text;
    return e;
  };
  const add = (parent, ...children) => {
    for (const c of children) {
      if (c) parent.appendChild(c);
    }
    return parent;
  };

  // Material Icons (Google, Apache-2.0), the launcher's own: their unmodified paths (website/LICENSES.txt).
  const ICONS = {
    person:
      "M12 5.9c1.16 0 2.1.94 2.1 2.1s-.94 2.1-2.1 2.1S9.9 9.16 9.9 8s.94-2.1 2.1-2.1m0 9c2.97 0 6.1 1.46 6.1 2.1v1.1H5.9V17c0-.64 3.13-2.1 6.1-2.1M12 4C9.79 4 8 5.79 8 8s1.79 4 4 4 4-1.79 4-4-1.79-4-4-4m0 9c-2.67 0-8 1.34-8 4v2c0 .55.45 1 1 1h14c.55 0 1-.45 1-1v-2c0-2.66-5.33-4-8-4",
    people:
      "M16.67 13.13C18.04 14.06 19 15.32 19 17v3h4v-3c0-2.18-3.57-3.47-6.33-3.87M15 12c2.21 0 4-1.79 4-4s-1.79-4-4-4c-.47 0-.91.1-1.33.24C14.5 5.27 15 6.58 15 8s-.5 2.73-1.33 3.76c.42.14.86.24 1.33.24m-6 0c2.21 0 4-1.79 4-4s-1.79-4-4-4-4 1.79-4 4 1.79 4 4 4m0-6c1.1 0 2 .9 2 2s-.9 2-2 2-2-.9-2-2 .9-2 2-2m0 7c-2.67 0-8 1.34-8 4v3h16v-3c0-2.66-5.33-4-8-4m6 5H3v-.99C3.2 16.29 6.3 15 9 15s5.8 1.29 6 2z",
    link: "M17 7h-3c-.55 0-1 .45-1 1s.45 1 1 1h3c1.65 0 3 1.35 3 3s-1.35 3-3 3h-3c-.55 0-1 .45-1 1s.45 1 1 1h3c2.76 0 5-2.24 5-5s-2.24-5-5-5m-9 5c0 .55.45 1 1 1h6c.55 0 1-.45 1-1s-.45-1-1-1H9c-.55 0-1 .45-1 1m2 3H7c-1.65 0-3-1.35-3-3s1.35-3 3-3h3c.55 0 1-.45 1-1s-.45-1-1-1H7c-2.76 0-5 2.24-5 5s2.24 5 5 5h3c.55 0 1-.45 1-1s-.45-1-1-1",
    check:
      "M9 16.17 5.53 12.7a.9959.9959 0 0 0-1.41 0c-.39.39-.39 1.02 0 1.41l4.18 4.18c.39.39 1.02.39 1.41 0L20.29 7.71c.39-.39.39-1.02 0-1.41a.9959.9959 0 0 0-1.41 0z",
    pause:
      "M8 19c1.1 0 2-.9 2-2V7c0-1.1-.9-2-2-2s-2 .9-2 2v10c0 1.1.9 2 2 2m6-12v10c0 1.1.9 2 2 2s2-.9 2-2V7c0-1.1-.9-2-2-2s-2 .9-2 2",
    called:
      "M18 11v2h4v-2zm-2 6.61c.96.71 2.21 1.65 3.2 2.39.4-.53.8-1.07 1.2-1.6-.99-.74-2.24-1.68-3.2-2.4-.4.54-.8 1.08-1.2 1.61M20.4 5.6c-.4-.53-.8-1.07-1.2-1.6-.99.74-2.24 1.68-3.2 2.4.4.53.8 1.07 1.2 1.6.96-.72 2.21-1.65 3.2-2.4M4 9c-1.1 0-2 .9-2 2v2c0 1.1.9 2 2 2h1v4h2v-4h1l5 3V6L8 9zm5.03 1.71L11 9.53v4.94l-1.97-1.18-.48-.29H4v-2h4.55zM15.5 12c0-1.33-.58-2.53-1.5-3.35v6.69c.92-.81 1.5-2.01 1.5-3.34",
    trophy:
      "M19 5h-2V3H7v2H5c-1.1 0-2 .9-2 2v1c0 2.55 1.92 4.63 4.39 4.94.63 1.5 1.98 2.63 3.61 2.96V19H7v2h10v-2h-4v-3.1c1.63-.33 2.98-1.46 3.61-2.96C19.08 12.63 21 10.55 21 8V7c0-1.1-.9-2-2-2M5 8V7h2v3.82C5.84 10.4 5 9.3 5 8m7 6c-1.65 0-3-1.35-3-3V5h6v6c0 1.65-1.35 3-3 3m7-6c0 1.3-.84 2.4-2 2.82V7h2z",
    play: "M8 6.82v10.36c0 .79.87 1.27 1.54.84l8.14-5.18c.62-.39.62-1.29 0-1.69L9.54 5.98C8.87 5.55 8 6.03 8 6.82",
    star: "m12 17.27 4.15 2.51c.76.46 1.69-.22 1.49-1.08l-1.1-4.72 3.67-3.18c.67-.58.31-1.68-.57-1.75l-4.83-.41-1.89-4.46c-.34-.81-1.5-.81-1.84 0L9.19 8.63l-4.83.41c-.88.07-1.24 1.17-.57 1.75l3.67 3.18-1.1 4.72c-.2.86.73 1.54 1.49 1.08z",
    userplus:
      "M13 8c0-2.21-1.79-4-4-4S5 5.79 5 8s1.79 4 4 4 4-1.79 4-4m-2 0c0 1.1-.9 2-2 2s-2-.9-2-2 .9-2 2-2 2 .9 2 2M1 18v2h16v-2c0-2.66-5.33-4-8-4s-8 1.34-8 4m2 0c.2-.71 3.3-2 6-2 2.69 0 5.78 1.28 6 2zm17-3v-3h3v-2h-3V7h-2v3h-3v2h3v3z",
    usercheck:
      "M11 12c2.21 0 4-1.79 4-4s-1.79-4-4-4-4 1.79-4 4 1.79 4 4 4m0-6c1.1 0 2 .9 2 2s-.9 2-2 2-2-.9-2-2 .9-2 2-2M5 18c.2-.63 2.57-1.68 4.96-1.94l2.04-2c-.39-.04-.68-.06-1-.06-2.67 0-8 1.34-8 4v2h9l-2-2zm15.6-5.5-5.13 5.17-2.07-2.08L12 17l3.47 3.5L22 13.91z",
    cancelled:
      "M12 2C6.47 2 2 6.47 2 12s4.47 10 10 10 10-4.47 10-10S17.53 2 12 2m0 18c-4.41 0-8-3.59-8-8s3.59-8 8-8 8 3.59 8 8-3.59 8-8 8m3.59-13L12 10.59 8.41 7 7 8.41 10.59 12 7 15.59 8.41 17 12 13.41 15.59 17 17 15.59 13.41 12 17 8.41z",
  };
  const SVG_NS = "http://www.w3.org/2000/svg";
  function icon(name, cls) {
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("class", cls ? `i ${cls}` : "i");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("aria-hidden", "true");
    const path = document.createElementNS(SVG_NS, "path");
    path.setAttribute("d", ICONS[name]);
    svg.appendChild(path);
    return svg;
  }

  /** 1st, 2nd, 3rd, 4th, 11th. */
  function placeText(n) {
    const tens = n % 100;
    const suffix = tens >= 11 && tens <= 13 ? "th" : ["th", "st", "nd", "rd"][n % 10] || "th";
    return `${n}${suffix}`;
  }

  /** A set's letter, as start.gg names sets: A ... Z, AA, AB ... by the set's id (bracket_layout.ts). */
  function setLetter(id) {
    let n = id;
    let s = "";
    do {
      s = String.fromCharCode(65 + (n % 26)) + s;
      n = Math.floor(n / 26) - 1;
    } while (n >= 0);
    return s;
  }

  function sourceLabel(source) {
    if (source && "winnerOf" in source) return `Winner of ${setLetter(source.winnerOf)}`;
    if (source && "loserOf" in source) return `Loser of ${setLetter(source.loserOf)}`;
    return source && "seed" in source ? `Seed ${source.seed}` : "";
  }

  /**
   * Where each set of a bracket is drawn (the launcher's rule, lib/tournaments/bracket_layout.ts): rounds are
   * columns, a set sits midway between the sets its players come from, and a first set of its branch takes the
   * next free row. The grand final and its reset are columns at the right of the winners'; a third place set is
   * under the final.
   */
  function layoutBracket(sets) {
    const byId = new Map(sets.map((s) => [s.id, s]));
    const links = [];
    const feeder = (set, slot) => {
      const from = set.from[slot];
      return from && "winnerOf" in from ? from.winnerOf : null;
    };
    const place = (side) => {
      const main = sets.filter((s) => s.side === side);
      const rounds = [...new Set(main.map((s) => s.round))].sort((a, b) => a - b);
      const columnOf = new Map(rounds.map((r, i) => [r, i]));
      const rowOf = new Map();
      let next = 0;
      const visit = (set) => {
        const known = rowOf.get(set.id);
        if (known !== undefined) return known;
        const rows = [];
        for (const slot of [0, 1]) {
          const id = feeder(set, slot);
          const from = id !== null ? byId.get(id) : undefined;
          if (from && from.side === side) {
            rows.push(visit(from));
            links.push([from.id, set.id]);
          }
        }
        const row = rows.length > 0 ? rows.reduce((a, b) => a + b, 0) / rows.length : next++;
        rowOf.set(set.id, row);
        return row;
      };
      for (const set of [...main].sort((a, b) => b.round - a.round || a.id - b.id)) visit(set);
      return {
        columns: rounds.map((round, index) => ({
          side,
          index,
          number: index + 1,
          fromLast: rounds.length - 1 - index,
          bestOf: Math.max(...main.filter((s) => s.round === round).map((s) => s.bestOf)),
        })),
        sets: main.map((set) => ({ set, column: columnOf.get(set.round) || 0, row: rowOf.get(set.id) || 0 })),
        rows: main.length > 0 ? Math.max(next, 1) : 0,
      };
    };
    const winners = place("winners");
    const losers = place("losers");
    const last = winners.sets.reduce((a, b) => (!a || b.column > a.column ? b : a), null);
    const finalRow = last ? last.row : 0;
    let column = winners.columns.length;
    let before = last ? last.set.id : null;
    for (const special of ["grand-final", "grand-final-reset"]) {
      const set = sets.find((s) => s.side === special);
      if (!set) continue;
      winners.columns.push({ side: "winners", index: column, number: column + 1, fromLast: 0, special, bestOf: set.bestOf });
      winners.sets.push({ set, column, row: finalRow });
      winners.rows = Math.max(winners.rows, 1);
      if (before !== null) links.push([before, set.id]);
      before = set.id;
      column++;
    }
    const third = sets.find((s) => s.side === "third-place");
    if (third && last) {
      const row = finalRow + 1.5;
      winners.sets.push({ set: third, column: last.column, row });
      winners.rows = Math.max(winners.rows, Math.ceil(row) + 1);
    }
    return { winners, losers, links };
  }

  /** A column's title, as start.gg names rounds; a single elimination has no "Winners". */
  function roundTitle(column, double) {
    if (column.special === "grand-final") return "Grand final";
    if (column.special === "grand-final-reset") return "Grand final reset";
    if (!double) return ["Final", "Semifinal", "Quarterfinal"][column.fromLast] || `Round ${column.number}`;
    if (column.side === "winners") {
      return ["Winners final", "Winners semifinal", "Winners quarterfinal"][column.fromLast] || `Winners round ${column.number}`;
    }
    return ["Losers final", "Losers semifinal", "Losers quarterfinal"][column.fromLast] || `Losers round ${column.number}`;
  }

  function setRoundName(sets, set, double) {
    if (set.side === "grand-final") return "Grand final";
    if (set.side === "grand-final-reset") return "Grand final reset";
    if (set.side === "third-place") return "Third place";
    const rounds = [...new Set(sets.filter((s) => s.side === set.side).map((s) => s.round))].sort((a, b) => a - b);
    const index = rounds.indexOf(set.round);
    return roundTitle({ side: set.side, index, number: index + 1, fromLast: rounds.length - 1 - index }, double);
  }

  /**
   * What a set is doing, as a spectator needs it: "wait", "called", "held" (for the stream), "live" (a game is
   * being played, or the set is between its games), "done", "skipped" (a grand final reset that is not needed).
   * A set's trouble (a dispute, an objection, an absent player) is the staff's: it shows as what it otherwise is.
   */
  function lookOf(set) {
    if (set.status === "skipped") return "skipped";
    if (set.status === "done") return "done";
    if (set.status === "waiting") return set.held ? "held" : "wait";
    if (set.held) return "held";
    const live = set.live;
    const played = live ? live.score[0] + live.score[1] : 0;
    return live && (live.phase === "playing" || played > 0 || live.game > 1) ? "live" : "called";
  }

  /** A side that forfeited: the loser of a forfeit, and both sides of a set neither came to. */
  function sideForfeited(set, slot) {
    const r = set.result;
    if (!r || r.how === "played") return false;
    return r.how === "both-forfeit" || r.winner !== slot;
  }

  /** The games a side has, or "Forfeit"; "" for a set nothing was played of yet. */
  function sideScore(set, slot) {
    if (sideForfeited(set, slot)) return "Forfeit";
    if (set.result) return String(set.result.score[slot]);
    const look = lookOf(set);
    if (look === "live") return String(set.live.score[slot]);
    return "";
  }

  const profileHref = (code) => `/profile/${code.replace("#", "-").toLowerCase()}`;

  function startText(iso) {
    if (!iso) return null;
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return null;
    return date.toLocaleString(undefined, { weekday: "short", day: "numeric", month: "short", hour: "numeric", minute: "2-digit" });
  }

  function lengthText(settings) {
    return settings.finalsFrom > 0 && settings.finalsBestOf !== settings.bestOf
      ? `Bo${settings.bestOf}, Bo${settings.finalsBestOf} top ${settings.finalsFrom}`
      : `Bo${settings.bestOf}`;
  }

  const formatText = (settings) =>
    settings.format.type === "double-elimination" ? "Double elimination" : "Single elimination";

  /** The code from /t/<code>; /t/?<code> and /t/#<code> also work (a plain static server). */
  function codeFromLocation(loc) {
    const parts = loc.pathname.split("/").filter(Boolean);
    const query = new URLSearchParams(loc.search);
    const candidates = [parts[1], query.get("code"), loc.hash.replace(/^#/, "")];
    for (const c of candidates) {
      const code = (c || "").trim().toUpperCase();
      if (CODE_RE.test(code)) return code;
    }
    return null;
  }

  /** The bracket the page shows for an event: the real one, or before the start the published preview. */
  function bracketOf(event) {
    if (event.bracket && event.bracket.sets.length > 0) return { sets: event.bracket.sets, order: null };
    if (event.preview && event.preview.sets.length > 0) return { sets: event.preview.sets, order: event.preview.order };
    return null;
  }

  /** How long until the tournament is read again, in seconds; null: not again. */
  function pollSeconds(view) {
    if (!view || view.phase === "cancelled" || view.phase === "complete") return null;
    return view.events.some((e) => e.state === "running" || e.state === "check-in") ? POLL_LIVE : POLL_BEFORE;
  }

  // For the tests (website/t/tournament.test.mjs): the parts that are arithmetic.
  window.BrawlTournament = {
    setLetter,
    sourceLabel,
    layoutBracket,
    roundTitle,
    setRoundName,
    lookOf,
    sideForfeited,
    sideScore,
    placeText,
    lengthText,
    codeFromLocation,
    bracketOf,
    pollSeconds,
    profileHref,
  };
  if (typeof document === "undefined" || !document.getElementById("page")) {
    return;
  }

  // ---------------------------------------------------------------- the page

  // A phone has no launcher: nothing that opens one is shown.
  const ua = navigator.userAgent || "";
  if (/Android|iPhone|iPad|iPod|Mobile/i.test(ua) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1)) {
    document.documentElement.dataset.os = "mobile";
  }

  const page = document.getElementById("page");
  const code = codeFromLocation(location);
  const query = new URLSearchParams(location.search);
  const state = {
    view: null,
    event: Number(query.get("event")) || null,
    tab: TABS.includes(query.get("tab")) ? query.get("tab") : null,
    /** The finished set opened to its games, on Results. */
    open: null,
    /** The server could not be reached since the last view. */
    stale: false,
    failures: 0,
  };
  let timer = null;

  function person(member) {
    if (!member.connectCode) return document.createTextNode(member.displayName);
    const a = el("a", null, member.displayName);
    a.href = profileHref(member.connectCode);
    return a;
  }

  /** An entry's name: a player, or a team's two with a slash. */
  function entryNames(entry) {
    const span = el("span", "nm");
    entry.members.forEach((m, i) => {
      if (i > 0) span.appendChild(el("span", "sl", " / "));
      span.appendChild(person(m));
    });
    return span;
  }

  /** What the page knows about the event shown: its bracket, the entries by id, and each entry's seed. */
  function contextOf(view, event) {
    const bracket = bracketOf(event);
    const entryById = new Map(event.entries.map((e) => [e.id, e]));
    const seedOf = new Map(event.entries.filter((e) => e.seed !== null).map((e) => [e.id, e.seed]));
    if (bracket && bracket.order) bracket.order.forEach((id, i) => seedOf.set(id, i + 1));
    const double = event.settings.format.type === "double-elimination";
    return { view, event, bracket, sets: bracket ? bracket.sets : [], entryById, seedOf, double, started: !!event.bracket };
  }

  function watchHref(ctx, set) {
    return `brawlonline://tournament/${ctx.view.code}?event=${ctx.event.event}&set=${set.id}&watch=1`;
  }

  /** A link that opens the launcher; when nothing takes it (no launcher), the download line lights up. */
  function launcherLink(a) {
    a.classList.add("launcher");
    a.addEventListener("click", () => {
      let left = false;
      const away = () => (left = true);
      window.addEventListener("blur", away, { once: true });
      setTimeout(() => {
        window.removeEventListener("blur", away);
        const hint = document.getElementById("no-launcher");
        if (!left && !document.hidden && hint) hint.classList.add("show");
      }, 1500);
    });
    return a;
  }

  /** One side of a set, in a row or in the bracket: seed, name, games. */
  function side(ctx, set, slot) {
    const id = set.entries[slot];
    const entry = id !== null && id !== undefined ? ctx.entryById.get(id) : undefined;
    const box = el("div", `sd ${slot ? "b" : "a"}`);
    if (!entry) {
      add(box, el("span", "seed"), el("span", "nm from", sourceLabel(set.from[slot])));
      return box;
    }
    const lost = set.result && (set.result.winner !== slot || set.result.how === "both-forfeit");
    if (lost) box.classList.add("lose");
    if (entry.out) box.classList.add("out");
    const seed = ctx.seedOf.get(entry.id);
    add(box, el("span", "seed", seed !== undefined ? String(seed) : ""), entryNames(entry));
    const score = sideScore(set, slot);
    if (score !== "") box.appendChild(el("span", "sc", score));
    return box;
  }

  function watchLink(ctx, set) {
    const a = el("a", "watch");
    a.href = watchHref(ctx, set);
    add(a, icon("play"), document.createTextNode("Watch"));
    return launcherLink(a);
  }

  function stateOf(ctx, set) {
    const look = lookOf(set);
    const st = el("span", `st ${look}`);
    const w = el("span", "w");
    if (look === "live") {
      add(w, el("i", "ld"), document.createTextNode(`Game ${set.live.game}`));
      // (An Other Games event's sets are not watched: their players are in a room of their own.)
      add(st, w, ctx.event.settings.game ? null : watchLink(ctx, set));
    } else if (look === "called") {
      add(w, icon("called"), document.createTextNode("Called"));
      st.appendChild(w);
    } else if (look === "held") {
      add(w, icon("pause"), document.createTextNode("Held for the stream"));
      st.appendChild(w);
    } else if (look === "done") {
      w.appendChild(icon("check"));
      st.appendChild(w);
    }
    return st;
  }

  /** A set as one row: letter, round, the two sides, its state. */
  function setRow(ctx, set) {
    const row = el("div", "srow");
    add(
      row,
      el("span", "let", setLetter(set.id)),
      el("span", "rd", setRoundName(ctx.sets, set, ctx.double)),
      side(ctx, set, 0),
      side(ctx, set, 1),
      stateOf(ctx, set),
    );
    return row;
  }

  function panel(title, body, count) {
    const section = el("section", "panel");
    if (title) {
      const h = el("h2");
      h.appendChild(el("span", null, title));
      if (count !== undefined) h.appendChild(el("span", "c", String(count)));
      section.appendChild(h);
    }
    for (const node of [].concat(body)) {
      if (node) section.appendChild(node);
    }
    return section;
  }

  // ---- the head

  function head(ctx) {
    const { view, event } = ctx;
    const section = el("section", "thead");
    const main = el("div", "tmain");
    const line = el("div", "tline");
    const name = el("h1", "tname", view.name);
    if (view.featured) name.appendChild(icon("star", "star"));
    const phase = el("span", `phase ${view.phase}`);
    const phaseIcon = { registration: "userplus", "check-in": "usercheck", complete: "trophy", cancelled: "cancelled" }[view.phase];
    add(phase, phaseIcon ? icon(phaseIcon) : el("i", "pd"), document.createTextNode(PHASES[view.phase] || ""));
    add(line, name, phase);
    const meta = el("p", "tmeta");
    const owner = view.staff.find((m) => m.role === "owner" && !m.banned);
    if (owner) {
      const who = el("span", null, "Owner ");
      const b = el("b");
      b.appendChild(person(owner));
      who.appendChild(b);
      meta.appendChild(who);
    }
    const starts = startText(view.startsAt);
    if (starts) {
      const before = view.phase === "registration" || view.phase === "check-in";
      const when = el("span", null, before ? "Starts " : "");
      when.appendChild(before ? el("b", null, starts) : document.createTextNode(starts));
      meta.appendChild(when);
    }
    add(main, line, meta);

    const acts = el("div", "tacts");
    const buttons = el("div", "tbtns");
    const copy = el("button", "btn");
    copy.type = "button";
    const copyText = el("span", null, "Copy link");
    add(copy, icon("link"), copyText);
    copy.addEventListener("click", () => {
      const done = () => {
        copyText.textContent = "Link copied";
        setTimeout(() => (copyText.textContent = "Copy link"), 1500);
      };
      if (navigator.clipboard) navigator.clipboard.writeText(location.href).then(done, () => {});
    });
    buttons.appendChild(copy);
    if (view.phase !== "cancelled") {
      // Entering is done in the launcher (a parry.gg event's on parry.gg).
      const entering = event.state === "registration" || event.state === "check-in";
      const there = view.platform && view.platform.platform === "parry";
      const open = el("a", "create", entering && !there ? "Enter in Brawl Online" : "Open in Brawl Online");
      open.href = `brawlonline://tournament/${view.code}?event=${event.event}`;
      buttons.appendChild(launcherLink(open));
    }
    acts.appendChild(buttons);
    if (view.phase !== "cancelled") {
      const hint = el("p", "hint launcher", "Don't have the launcher? ");
      hint.id = "no-launcher";
      const a = el("a", null, "Download Brawl Online");
      a.href = "/";
      add(hint, a, document.createTextNode("."));
      acts.appendChild(hint);
    }
    add(section, main, acts);
    return section;
  }

  /** A link inside the page: the same page with another event or tab, without loading it again. */
  function inPage(a, change) {
    const next = { event: state.event, tab: state.tab, ...change };
    const q = new URLSearchParams();
    if (next.event) q.set("event", String(next.event));
    if (next.tab) q.set("tab", next.tab);
    a.href = `?${q.toString()}`;
    a.addEventListener("click", (e) => {
      if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
      e.preventDefault();
      Object.assign(state, change);
      if ("event" in change) state.open = null;
      history.replaceState(null, "", a.href);
      render();
    });
    return a;
  }

  function eventsNav(ctx) {
    if (ctx.view.events.length < 2) return null;
    const nav = el("nav", "events");
    for (const e of ctx.view.events) {
      const a = el("a", e === ctx.event ? "ev on" : "ev");
      add(a, icon(e.settings.players === 2 ? "people" : "person"), el("span", "t", e.name), el("span", "n", String(e.entries.length)));
      nav.appendChild(inPage(a, { event: e.event, tab: null }));
    }
    return nav;
  }

  function rulesetLink(code) {
    const a = el("a", null, code);
    a.href = `/r/${code}`;
    return a;
  }

  /**
   * What the event plays: an Other Games game by its own name, one of Brawl Online's games by the games table's
   * (GET /v1/games); null until that is read. An event on a release retired since plays the one after it.
   */
  function gameName(settings) {
    if (settings.game) return settings.game.build.name;
    if (!settings.pluginGame) return "Project+";
    const games = state.games || [];
    const found = games.find((g) => g.id === settings.pluginGame);
    const now = found && found.retired && found.catalogId ? games.find((g) => !g.retired && g.catalogId === found.catalogId) : null;
    return (now || found || {}).name || null;
  }

  /** The games table, read once, for a page with an event that needs it. */
  async function readGames(view) {
    if (state.games || !view.events.some((e) => e.settings.pluginGame)) return;
    try {
      const resp = await fetch("/v1/games", { headers: { accept: "application/json" } });
      if (resp.ok) state.games = (await resp.json()).games;
    } catch {
      // The page goes without the name; the next read of the tournament tries again.
    }
  }

  function facts(ctx) {
    const s = ctx.event.settings;
    const p = el("p", "facts");
    const game = gameName(s);
    if (game) p.appendChild(el("span", null, game));
    add(p, el("span", null, formatText(s)), el("span", null, lengthText(s)));
    const count = el("span");
    add(count, icon(s.players === 2 ? "people" : "person"), document.createTextNode(`${ctx.event.entries.length}/${s.cap}`));
    p.appendChild(count);
    if (s.ruleset && !s.game) {
      const r = el("span", null, "Ruleset ");
      r.appendChild(rulesetLink(s.ruleset));
      p.appendChild(r);
    }
    return p;
  }

  // ---- what is live, and a finished event's placings

  const placed = (event) => event.entries.filter((e) => e.place !== null).sort((a, b) => a.place - b.place || a.id - b.id);

  function nowPart(ctx, other) {
    const { event } = ctx;
    if (event.state === "complete") {
      const top = placed(event).slice(0, 8);
      if (top.length === 0) return null;
      const places = el("div", "places");
      for (const entry of top) {
        const box = el("div", `place p${entry.place}`);
        add(box, el("span", "p", placeText(entry.place)), entryNames(entry));
        places.appendChild(box);
      }
      const now = el("div", `now one${other ? " other" : ""}`);
      now.appendChild(panel("Results", places));
      return now;
    }
    if (event.state !== "running") return null;
    const live = ctx.sets.filter((s) => lookOf(s) === "live");
    const waiting = ctx.sets.filter((s) => s.status === "ready" && lookOf(s) !== "live");
    if (live.length === 0 && waiting.length === 0) return null;
    const both = live.length > 0 && waiting.length > 0 && event.settings.players === 1;
    const now = el("div", `now${both ? "" : " one"}${event.settings.players === 2 ? " dbl" : ""}${other ? " other" : ""}`);
    if (live.length > 0) now.appendChild(panel("Being played", live.map((s) => setRow(ctx, s)), live.length));
    if (waiting.length > 0) now.appendChild(panel("Called", waiting.map((s) => setRow(ctx, s)), waiting.length));
    return now;
  }

  // ---- tabs

  function tabsShown(ctx) {
    const list = [];
    if (ctx.bracket) list.push("bracket");
    list.push("entrants");
    if (ctx.sets.some((s) => s.status === "done") || placed(ctx.event).length > 0) list.push("results");
    list.push("details");
    return list;
  }

  function tabsNav(shown, tab) {
    const nav = el("nav", "tabs");
    for (const t of shown) {
      nav.appendChild(inPage(el("a", t === tab ? "pill on" : "pill", TAB_NAMES[t]), { tab: t }));
    }
    return nav;
  }

  // ---- the bracket as a tree

  function bracketTree(ctx) {
    const CW = ctx.event.settings.players === 2 ? 226 : 188;
    const CG = 22;
    const BH = 51;
    const PITCH = BH + 10;
    const HH = 34;
    const GAP = 34;
    const layout = layoutBracket(ctx.sets);
    const bk = el("div", "bk");
    const at = new Map();
    const paths = [];
    let top = 0;
    let width = 0;
    for (const block of [layout.winners, layout.losers]) {
      if (block.sets.length === 0) continue;
      for (const column of block.columns) {
        const x = column.index * (CW + CG);
        const h = el("div", "bh");
        h.style.left = `${x}px`;
        h.style.top = `${top}px`;
        h.style.width = `${CW}px`;
        add(h, el("span", null, roundTitle(column, ctx.double)), el("span", "bo", `Bo${column.bestOf}`));
        bk.appendChild(h);
        width = Math.max(width, x + CW);
      }
      let rows = 0;
      for (const { set, column, row } of block.sets) {
        const x = column * (CW + CG);
        const y = top + HH + row * PITCH;
        at.set(set.id, { x, y });
        rows = Math.max(rows, row);
        const look = lookOf(set);
        const box = el("div", `set ${look}`);
        box.style.left = `${x}px`;
        box.style.top = `${y}px`;
        box.style.width = `${CW}px`;
        const letter = el("span", null, setLetter(set.id));
        let gutter;
        if (look === "live" && !ctx.event.settings.game) {
          gutter = el("a", "let");
          gutter.href = watchHref(ctx, set);
          gutter.title = "Watch";
          const play = el("span", "launcher");
          play.appendChild(icon("play"));
          add(gutter, letter, play, el("i", "ld mob"));
          launcherLink(gutter);
          gutter.classList.remove("launcher");
        } else {
          gutter = el("span", "let");
          const mark = { done: "check", called: "called", held: "pause" }[look];
          add(gutter, letter, look === "live" ? el("i", "ld") : mark ? icon(mark) : null);
        }
        add(box, gutter, side(ctx, set, 0), side(ctx, set, 1));
        bk.appendChild(box);
      }
      for (const [from, to] of layout.links) {
        const a = at.get(from);
        const b = at.get(to);
        if (!a || !b || !block.sets.some((p) => p.set.id === to) || !block.sets.some((p) => p.set.id === from)) continue;
        const y1 = a.y + BH / 2 + 0.5;
        const y2 = b.y + BH / 2 + 0.5;
        const xm = b.x - CG / 2 + 0.5;
        paths.push(`M${a.x + CW} ${y1}H${xm}V${y2}H${b.x}`);
      }
      top += HH + rows * PITCH + BH + GAP;
    }
    const height = Math.max(0, top - GAP);
    bk.style.width = `${width}px`;
    bk.style.height = `${height}px`;
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("class", "ln");
    svg.setAttribute("width", String(width));
    svg.setAttribute("height", String(height));
    const path = document.createElementNS(SVG_NS, "path");
    path.setAttribute("d", paths.join(""));
    svg.appendChild(path);
    bk.insertBefore(svg, bk.firstChild);
    const wrap = el("div", "bwrap");
    wrap.id = "bracket";
    wrap.appendChild(bk);
    return wrap;
  }

  // ---- lists

  function entrantsTab(ctx) {
    const { event } = ctx;
    const started = ctx.started;
    const checking = event.state === "check-in";
    const doubles = event.settings.players === 2;
    const seeded = started || ctx.seedOf.size > 0;
    const kind = doubles ? "e-d" : started || seeded ? "e-s" : checking ? "e-c" : "e-n";
    const seedCell = (entry) => {
      const seed = ctx.seedOf.get(entry.id);
      return el("span", "seed", seeded && seed !== undefined ? String(seed) : "");
    };
    const lastCell = (entry) => {
      if (entry.out) return el("span", "pl", "DQ");
      if (entry.place !== null) return el("span", "pl", placeText(entry.place));
      if (!started && checking && entry.checkedIn) {
        const ck = el("span", "ck");
        ck.appendChild(icon("check"));
        return ck;
      }
      return el("span", "pl");
    };
    const row = (entry) => {
      const r = el("div", `erow ${kind}${entry.out ? " out" : ""}`);
      if (doubles) {
        const name = (m) => {
          const span = el("span", "nm");
          if (m) span.appendChild(person(m));
          return span;
        };
        add(r, seedCell(entry), name(entry.members[0]), name(entry.members[1]), lastCell(entry));
      } else {
        const m = entry.members[0];
        const cells = [];
        if (kind === "e-s") cells.push(seedCell(entry));
        cells.push(entryNames(entry), el("span", "code", (m && m.connectCode) || ""));
        if (kind !== "e-n") cells.push(lastCell(entry));
        add(r, ...cells);
      }
      return r;
    };
    const headRow = (second) => {
      const h = el("div", `erow h ${kind}${second ? " second" : ""}`);
      const names = doubles
        ? ["Seed", "Name", "Partner", ""]
        : kind === "e-s"
        ? ["Seed", "Name", "Connect code", ""]
        : kind === "e-c"
        ? ["Name", "Connect code", "Checked in"]
        : ["Name", "Connect code"];
      for (const n of names) h.appendChild(el("span", null, n));
      return h;
    };
    if (event.entries.length === 0) {
      const empty = el("p", "empty", `0/${event.settings.cap}`);
      return panel(null, empty);
    }
    const rows = event.entries.map(row);
    const half = Math.ceil(rows.length / 2);
    const split = el("div", "split");
    const left = el("div");
    add(left, headRow(false), ...rows.slice(0, half));
    const right = el("div");
    add(right, headRow(true), ...rows.slice(half));
    add(split, left, rows.length > 1 ? right : null);
    return panel(null, split);
  }

  /** A finished set's games as a line score, a column a game; a list on a phone. */
  function lineScore(ctx, set) {
    const games = set.games || [];
    const box = el("div", "score");
    if (games.length === 0) return null;
    const sideOf = (slot) => {
      const id = set.entries[slot];
      const entry = id !== null && id !== undefined ? ctx.entryById.get(id) : undefined;
      return entry ? entryNames(entry) : el("span", "nm", sourceLabel(set.from[slot]));
    };
    const stage = (g) => (g.stage !== undefined && g.stage !== null ? STAGES[g.stage] || `Stage ${g.stage}` : "");
    const table = el("table");
    const headRow = el("tr");
    headRow.appendChild(el("th"));
    games.forEach((_, i) => headRow.appendChild(el("th", null, `Game ${i + 1}`)));
    table.appendChild(headRow);
    for (const slot of [0, 1]) {
      const tr = el("tr", set.result && set.result.winner !== slot ? "lose" : null);
      const name = el("td");
      name.appendChild(sideOf(slot));
      tr.appendChild(name);
      for (const g of games) {
        const td = el("td", "g");
        if (g.winner === slot) {
          const tick = el("span", "tk");
          tick.appendChild(icon("check"));
          td.appendChild(tick);
        }
        tr.appendChild(td);
      }
      table.appendChild(tr);
    }
    if (games.some((g) => stage(g) !== "")) {
      const tr = el("tr", "stg");
      tr.appendChild(el("td"));
      for (const g of games) tr.appendChild(el("td", null, stage(g)));
      table.appendChild(tr);
    }
    const list = el("ul", "games");
    games.forEach((g, i) => {
      const li = el("li");
      const w = el("span", "w");
      w.appendChild(sideOf(g.winner));
      add(li, el("span", "g", `Game ${i + 1}`), w, el("span", "s", stage(g)));
      list.appendChild(li);
    });
    add(box, table, list);
    return box;
  }

  function resultsTab(ctx) {
    const { event } = ctx;
    const out = el("div");
    const places = placed(event);
    if (places.length > 0) {
      const half = Math.ceil(places.length / 2);
      const split = el("div", "split");
      for (const part of [places.slice(0, half), places.slice(half)]) {
        if (part.length === 0) continue;
        const col = el("div");
        for (const entry of part) {
          const r = el("div", `erow e-p p${entry.place}`);
          const m = entry.members[0];
          add(
            r,
            el("span", "p", placeText(entry.place)),
            entryNames(entry),
            el("span", "code", event.settings.players === 1 && m && m.connectCode ? m.connectCode : ""),
          );
          col.appendChild(r);
        }
        split.appendChild(col);
      }
      add(out, panel("Results", split), el("div", "gap"));
    }
    const done = ctx.sets
      .filter((s) => s.status === "done")
      .sort((a, b) => (b.endedAt || 0) - (a.endedAt || 0) || b.id - a.id);
    if (done.length > 0) {
      const rows = [];
      for (const set of done) {
        const row = setRow(ctx, set);
        if (set.games && set.games.length > 0) {
          row.classList.add("opens");
          row.tabIndex = 0;
          row.setAttribute("role", "button");
          row.setAttribute("aria-expanded", state.open === set.id ? "true" : "false");
          const toggle = (e) => {
            if (e.target instanceof Element && e.target.closest("a")) return;
            state.open = state.open === set.id ? null : set.id;
            render();
          };
          row.addEventListener("click", toggle);
          row.addEventListener("keydown", (e) => {
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              toggle(e);
            }
          });
        }
        rows.push(row);
        if (state.open === set.id) rows.push(lineScore(ctx, set));
      }
      out.appendChild(panel("Finished", rows, done.length));
    }
    return out;
  }

  function detailsTab(ctx) {
    const { view, event } = ctx;
    const s = event.settings;
    const dl = el("dl", "dl");
    const row = (key, value) => {
      const dd = el("dd");
      dd.appendChild(typeof value === "string" ? document.createTextNode(value) : value);
      add(dl, el("dt", null, key), dd);
    };
    if (view.description) row("Description", el("span", "desc", view.description));
    const starts = startText(view.startsAt);
    if (starts) row("Starts", starts);
    if (s.game) row("Game", s.game.build.name);
    row("Format", formatText(s));
    row("Best of", String(s.bestOf));
    if (s.finalsFrom > 0 && s.finalsBestOf !== s.bestOf) {
      row("Finals best of", String(s.finalsBestOf));
      row("Finals from", `Top ${s.finalsFrom}`);
    }
    row("Entrant cap", String(s.cap));
    if (s.ruleset && !s.game) row("Ruleset", rulesetLink(s.ruleset));
    for (const [role, name] of [["owner", "Owner"], ["admin", "Admin"], ["mod", "Mod"]]) {
      for (const member of view.staff.filter((m) => m.role === role && !m.banned)) {
        const span = el("span");
        span.appendChild(person(member));
        row(name, span);
      }
    }
    return panel(null, dl);
  }

  // ---- the whole page

  function render() {
    const view = state.view;
    if (!view) return;
    const event = view.events.find((e) => e.event === state.event) || view.events[0];
    if (!event) return;
    state.event = event.event;
    const ctx = contextOf(view, event);
    const shown = tabsShown(ctx);
    const tab = shown.includes(state.tab) ? state.tab : shown[0];
    const cancelled = view.phase === "cancelled";

    // The bracket stays where the visitor scrolled it.
    const old = document.getElementById("bracket");
    const scrollLeft = old ? old.scrollLeft : 0;

    const parts = [head(ctx)];
    if (state.stale) parts.push(el("p", "stale", "Can't reach the server right now."));
    parts.push(eventsNav(ctx), facts(ctx));
    if (!cancelled && !(tab === "results" && event.state === "complete")) {
      // On a phone what is live belongs to the Bracket tab: the other tabs start right under the tabs.
      parts.push(nowPart(ctx, tab !== "bracket"));
    }
    parts.push(tabsNav(shown, tab));
    let body;
    if (tab === "bracket") {
      body = bracketTree(ctx);
    } else {
      body = el("div", "narrowpanel");
      body.appendChild(tab === "entrants" ? entrantsTab(ctx) : tab === "results" ? resultsTab(ctx) : detailsTab(ctx));
    }
    parts.push(body);
    const cta = el("p", "cta", "Wii/GCN games with rollback netcode. ");
    const download = el("a", null, "Download Brawl Online");
    download.href = "/";
    cta.appendChild(download);
    parts.push(cta);

    const lit = document.getElementById("no-launcher");
    const wasLit = lit ? lit.classList.contains("show") : false;
    page.replaceChildren(...parts.filter(Boolean));
    if (wasLit) {
      const hint = document.getElementById("no-launcher");
      if (hint) hint.classList.add("show");
    }
    const bracket = document.getElementById("bracket");
    if (bracket) bracket.scrollLeft = scrollLeft;
    document.title = `${view.name} · Brawl Online`;
  }

  function fail(text) {
    const status = el("p", "status error", text);
    page.replaceChildren(status);
  }

  function schedule(seconds) {
    clearTimeout(timer);
    timer = null;
    if (seconds !== null) timer = setTimeout(load, seconds * 1000);
  }

  async function load() {
    clearTimeout(timer);
    timer = null;
    if (document.hidden && state.view) {
      // Not while nobody looks: read once when the tab shows again.
      return;
    }
    let resp;
    try {
      resp = await fetch(`/v1/tournaments/${code}`, { headers: { accept: "application/json" }, cache: "no-store" });
    } catch {
      resp = null;
    }
    if (resp && resp.ok) {
      const view = await resp.json();
      await readGames(view);
      state.view = view;
      state.stale = false;
      state.failures = 0;
      render();
      schedule(pollSeconds(state.view));
      return;
    }
    if (!state.view) {
      if (resp && resp.status === 404) {
        fail(`No tournament has the code ${code}.`);
        return;
      }
      fail(resp && resp.status === 429 ? "Too many requests. Try again in a minute." : "Can't reach the server right now.");
    } else {
      state.stale = true;
      render();
    }
    schedule(POLL_AFTER_ERROR[Math.min(state.failures, POLL_AFTER_ERROR.length - 1)]);
    state.failures += 1;
  }

  if (!code) {
    fail("That isn't a tournament code. Codes are 6 letters, like brawlonline.net/t/CTFGHT.");
    return;
  }
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && timer === null && state.view && pollSeconds(state.view) !== null) {
      void load();
    }
  });
  void load();
})();
