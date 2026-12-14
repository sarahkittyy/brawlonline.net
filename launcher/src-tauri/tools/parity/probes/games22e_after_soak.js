/* eslint-disable */
// Work package 22c, flow 7: after the soak (Unranked games between the two launchers' games), what the page shows
// of them: the replays each launcher's game saved in its own profile (Replays tab: the folder tree, a search, a
// game's stats) and the account's match history from staging (Match history), with the profile folder written as
// <profile>. The two launchers are signed in as different players (Red, Blue), so the history's own-player fields
// are compared by type.
(async () => {
  const e = window.electron;
  const r = e.replays;
  const root = e.settings.getAppSettingsSync().settings.rootSlpPath;
  const uid = e.settings.getAppSettingsSync().accounts.activeId;
  const norm = (v) => JSON.parse(JSON.stringify(v ?? null).split(JSON.stringify(root).slice(1, -1)).join("<profile>\\\\replays"));
  const thrown = async (f) => {
    try {
      return { value: norm(await f()) };
    } catch (x) {
      return { threw: String(x && x.message), name: x && x.name };
    }
  };
  const out = { __ignore: ["history.value.matches", "search.value.files.0.fileId", "search.value.files.1.fileId", "search.value.files.2.fileId", "tree.value"] };
  out.tree = await thrown(() => r.initializeFolderTree([root]));
  out.select = await thrown(() => r.selectTreeFolder(root + "\\2026-12"));
  out.search = await thrown(() => r.searchGames({ folderPath: root + "\\2026-12", limit: 10, orderBy: { field: "startTime", direction: "desc" } }));
  const files = (out.search.value && out.search.value.files) || [];
  out.count = files.length;
  out.names = files.map((f) => f.fileName);
  out.frames = files.map((f) => f.lastFrame);
  const first = files[0] && files[0].fullPath ? files[0].fullPath.replace("<profile>\\replays", root) : null;
  out.stats = first ? await thrown(() => r.calculateGameStats(first)) : null;
  out.versions = await thrown(() => r.versionCounts());
  const history = await thrown(() => e.accounts.matchHistory(uid, { limit: 5 }));
  out.history = history;
  const matches = (history.value && (history.value.matches || history.value.items)) || [];
  out.historyRecent = matches.slice(0, 3).map((m) => ({ keys: Object.keys(m), mode: m.mode, opponent: JSON.stringify(m).includes('"Red"') && JSON.stringify(m).includes('"Blue"') }));
  return out;
})()
