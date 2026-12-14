/* eslint-disable */
// The replays module on a scratch folder of replays (17 .brep copied into <scratch>\replays, in
// 2026-12 and sub): the folder tree, a search, players, versions, a game's stats and highlights.
// Only reads: nothing is deleted. PARITY_REPLAYS is the folder (the default is switch22b's).
(async () => {
  const r = window.electron.replays;
  const root = "E:\\brawl-online-testing\\tauri-launcher\\switch22b\\replays";
  const thrown = async (f) => {
    try {
      return { value: await f() };
    } catch (x) {
      return { threw: String(x && x.message), name: x && x.name };
    }
  };
  const progress = [];
  const stop = r.onReplayLoadProgressUpdate((p) => progress.push(p));
  const out = { __ignore: [] };
  out.tree = await thrown(() => r.initializeFolderTree([root]));
  out.select = await thrown(() => r.selectTreeFolder(root + "\\2026-12"));
  const options = { folderPath: root + "\\2026-12", limit: 5, orderBy: { field: "startTime", direction: "desc" } };
  out.search = await thrown(() => r.searchGames(options));
  const continuation = out.search.value && out.search.value.continuation;
  out.searchNext = continuation ? await thrown(() => r.searchGames({ ...options, continuation })) : null;
  out.searchAll = await thrown(() => r.searchGames({ limit: 100 }));
  out.byLastFrame = await thrown(() => r.searchGames({ folderPath: root + "\\sub", orderBy: { field: "lastFrame", direction: "asc" } }));
  out.allPaths = await thrown(() => r.getAllFilePaths({ folderPath: root + "\\2026-12" }));
  out.missingFolder = await thrown(() => r.searchGames({ folderPath: root + "\\none" }));
  out.players = await thrown(() => r.searchPlayers("a"));
  out.playersLimited = await thrown(() => r.searchPlayers("e", 2));
  out.versions = await thrown(() => r.versionCounts());
  const first = out.allPaths.value && out.allPaths.value.slice().sort()[0];
  out.stats = first ? await thrown(() => r.calculateGameStats(first)) : null;
  out.stadiumStats = first ? await thrown(() => r.calculateStadiumStats(first)) : null;
  out.highlights = first ? await thrown(() => r.getHighlights(first)) : null;
  out.statsMissingFile = await thrown(() => r.calculateGameStats(root + "\\no such.brep"));
  out.allHighlights = await thrown(() => r.getAllHighlights());
  out.forMatches = await thrown(() => r.findReplaysForMatches(["no-such-match"], [root]));
  await new Promise((res) => setTimeout(res, 300));
  stop();
  out.progressEvents = progress.length > 0;
  return out;
})()
