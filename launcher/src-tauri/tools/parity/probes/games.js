/* eslint-disable */
// The games catalog (its server is a closed port here), Project Punch, EmissaryRecomp (releases from
// a folder that is not there), Brawlback (its server a closed port) and the game assets: each one's
// state, asked again with a refresh, and the games on disk. Nothing is installed or started.
// Profile folders are written as <profile>.
(async () => {
  const e = window.electron;
  const norm = (v) => JSON.parse(JSON.stringify(v ?? null).replace(/switch22b(\\\\|\/)[a-z]+\d*/g, "switch22b/<profile>"));
  const thrown = async (f) => {
    try {
      return { value: norm(await f()) };
    } catch (x) {
      return { threw: norm(String(x && x.message)), name: x && x.name };
    }
  };
  const out = {};
  out.games = await thrown(() => e.games.getState());
  out.gamesRefresh = await thrown(() => e.games.getState(true));
  out.gamesOnDisk = await thrown(() => e.games.onDisk());
  out.cancelGameUnknown = await thrown(() => e.games.cancel("no-such-game"));
  out.punch = await thrown(() => e.projectPunch.getState());
  out.punchRefresh = await thrown(() => e.projectPunch.getState(true));
  out.punchCancel = await thrown(() => e.projectPunch.cancel());
  out.emissary = await thrown(() => e.emissary.getState());
  out.emissaryRefresh = await thrown(() => e.emissary.getState(true));
  out.emissaryCancel = await thrown(() => e.emissary.cancel());
  out.brawlback = await thrown(() => e.brawlback.getState());
  out.brawlbackCancelJob = await thrown(() => e.brawlback.cancelJob());
  out.brawlbackCancelConnect = await thrown(() => e.brawlback.cancelConnect());
  out.assets = await thrown(() => e.gameAssets.getState());
  out.stageIconsPPlus = await thrown(() => e.gameAssets.gameStageIcons(null));
  out.stageIconsUnknown = await thrown(() => e.gameAssets.gameStageIcons("no-such-game"));
  return out;
})()
