/* eslint-disable */
// Work package 22c: what games22c_record.js heard and the answers of the calls made through
// window.__g22call, in order, without times (kept as the gaps between events, ignored), and
// DOWNLOAD_PROGRESS / RENDER_PROGRESS / PLAYBACK_STATUS runs folded to their first and last.
(() => {
  const g = window.__g22 || { events: [], calls: {} };
  const out = { calls: g.calls, events: [], counts: {} };
  const kind = (x) => `${x.source}:${x.event && x.event.type}`;
  for (let i = 0; i < g.events.length; i++) {
    const x = g.events[i];
    const k = kind(x);
    out.counts[k] = (out.counts[k] || 0) + 1;
    const folded = /DOWNLOAD_PROGRESS|RENDER_PROGRESS|PLAYBACK_STATUS|onProgress/.test(k);
    const prev = g.events[i - 1];
    const next = g.events[i + 1];
    if (folded && prev && kind(prev) === k && next && kind(next) === k) {
      continue;
    }
    out.events.push({ kind: k, event: x.event });
  }
  out.__ignore = ["counts"];
  return out;
})()
