/* eslint-disable */
// Work package 22c: starts recording the Dolphin manager's events (and the other game modules'
// events the page listens to) into window.__g22, cleared. games22c_collect.js returns them.
(() => {
  const e = window.electron;
  if (window.__g22 && window.__g22.stops) {
    window.__g22.stops.forEach((s) => s && s());
  }
  const g = { events: [], stops: [], calls: {} };
  const norm = (v) => JSON.parse(JSON.stringify(v ?? null).replace(/games22[a-z](\\\\|\/)[te]\b/g, "games22c/<profile>"));
  const add = (source) => (ev) => g.events.push({ source, at: Date.now(), event: norm(ev) });
  const types = ["CLOSED", "DOWNLOAD_START", "DOWNLOAD_PROGRESS", "DOWNLOAD_COMPLETE", "ERROR", "PLAYBACK_STATUS", "PPLUS_PREPARE_PROGRESS", "RENDER_PROGRESS"];
  for (const t of types) {
    g.stops.push(e.dolphin.onEvent(t, add("dolphin")));
  }
  for (const [mod, names] of Object.entries({
    mods: ["onEvent"],
    games: ["onState"],
    emissary: ["onState", "onRelaunch"],
    projectPunch: ["onState"],
    brawlback: ["onState"],
    replays: ["onStatsPageRequest"],
    common: ["onBrawlLink"],
  })) {
    for (const n of names) {
      if (e[mod] && typeof e[mod][n] === "function") {
        try {
          g.stops.push(e[mod][n](add(`${mod}.${n}`)));
        } catch (x) {}
      }
    }
  }
  window.__g22 = g;
  // A call made by a later eval: its answer or error kept here.
  window.__g22call = (name, f) => {
    g.calls[name] = { pending: true };
    Promise.resolve()
      .then(f)
      .then(
        (v) => (g.calls[name] = { value: norm(v) }),
        (x) => (g.calls[name] = { threw: norm(String(x && x.message)), name: x && x.name }),
      );
    return "called";
  };
  return "recording";
})()
