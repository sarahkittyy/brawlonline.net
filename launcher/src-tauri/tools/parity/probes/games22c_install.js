/* eslint-disable */
// Work package 22c, flow 1 (after the start's own install, which both launchers ran from the
// same kept Project+ zip): downloadDolphin of both Dolphin types again, with every Dolphin event
// heard meanwhile, then the paths and Project+ state. The profile folders
// (<scratch>\games22c\<t|e>) are written as <profile>.
(async () => {
  const d = window.electron.dolphin;
  const norm = (v) => JSON.parse(JSON.stringify(v ?? null).replace(/games22[a-z](\\\\|\/)[te]\b/g, "games22c/<profile>"));
  const thrown = async (f) => {
    try {
      return { value: norm(await f()) };
    } catch (x) {
      return { threw: norm(String(x && x.message)), name: x && x.name };
    }
  };
  const events = [];
  const types = ["CLOSED", "DOWNLOAD_START", "DOWNLOAD_PROGRESS", "DOWNLOAD_COMPLETE", "ERROR", "PLAYBACK_STATUS", "PPLUS_PREPARE_PROGRESS", "RENDER_PROGRESS"];
  const stops = types.map((t) => d.onEvent(t, (e) => events.push(norm(e))));
  const out = {};
  out.netplay = await thrown(() => d.downloadDolphin("netplay"));
  out.playback = await thrown(() => d.downloadDolphin("playback"));
  await new Promise((r) => setTimeout(r, 1000));
  out.netplayPaths = await thrown(() => d.getDolphinPaths("netplay"));
  out.playbackPaths = await thrown(() => d.getDolphinPaths("playback"));
  out.missingDlls = await thrown(() => d.findMissingDlls("netplay"));
  stops.forEach((s) => s());
  out.events = events;
  return out;
})()
