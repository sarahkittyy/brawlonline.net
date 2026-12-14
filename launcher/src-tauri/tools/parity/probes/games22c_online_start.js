/* eslint-disable */
// Work package 22c, flow 6: what Home's Unranked does when no game runs (use_hand_off.ts, use_play.ts),
// through the page's own calls: the play key from /v1/me (playKeyFromAccount) written if it is not
// on disk (assertPlayKey), the hand-off asked of a running game (joinRoomInGame), then the launch
// prepared (prepareRoomLaunch) and Play (launchNetplayDolphin with bootGame). The answers go to
// window.__g22.calls (games22c_record.js first). Set window.__g22target first for another target
// (default "unranked"; a connect code is a Direct match, "create" a room).
(async () => {
  const e = window.electron;
  const g = window.__g22;
  const norm = (v) => JSON.parse(JSON.stringify(v ?? null).replace(/games22[a-z](\\\\|\/)[te]\b/g, "games22c/<profile>"));
  const step = async (name, f) => {
    try {
      g.calls[name] = { value: norm(await f()) };
      return g.calls[name].value;
    } catch (x) {
      g.calls[name] = { threw: norm(String(x && x.message)), name: x && x.name };
      throw x;
    }
  };
  const target = window.__g22target || "unranked";
  const uid = e.settings.getAppSettingsSync().accounts.activeId;
  const me = await e.accounts.me(uid);
  const j = me.userJson;
  const key = { uid: j.uid, playKey: j.playKey, connectCode: j.connectCode, displayName: j.displayName, latestVersion: j.latestVersion };
  const exists = await step("checkPlayKeyExists", () => e.dolphin.checkPlayKeyExists(key));
  if (!exists) {
    await step("storePlayKeyFile", () => e.dolphin.storePlayKeyFile(key));
  }
  const join = await step("joinRoomInGame", () => e.dolphin.joinRoomInGame(target));
  if (join.outcome !== "not-running") {
    return "joined: " + join.outcome;
  }
  const prepared = await step("prepareRoomLaunch", () => e.dolphin.prepareRoomLaunch(target));
  g.calls.prepareRoomLaunch = { value: { id: typeof prepared.id } };
  await step("launchNetplayDolphin", () => e.dolphin.launchNetplayDolphin({ bootGame: true }));
  return "launched";
})()
