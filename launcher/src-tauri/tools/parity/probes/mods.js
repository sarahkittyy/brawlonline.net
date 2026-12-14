/* eslint-disable */
// The mods module with no build added: its state, and its questions about builds and folders that
// are not there. Nothing is added, hashed or played. Profile folders are written as <profile>.
(async () => {
  const m = window.electron.mods;
  const norm = (v) => JSON.parse(JSON.stringify(v ?? null).replace(/switch22b(\\\\|\/)[a-z]+\d*/g, "switch22b/<profile>"));
  const thrown = async (f) => {
    try {
      return { value: norm(await f()) };
    } catch (x) {
      return { threw: norm(String(x && x.message)), name: x && x.name };
    }
  };
  const none = "E:\\brawl-online-testing\\tauri-launcher\\switch22b\\no-such-folder";
  const out = {};
  out.state = await thrown(() => m.getState());
  out.inspectMissing = await thrown(() => m.inspectFolder(none));
  out.inspectReplays = await thrown(() => m.inspectFolder("E:\\brawl-online-testing\\tauri-launcher\\switch22b\\replays"));
  out.onlineBuildOf = await thrown(() => m.onlineBuildOf("no-such-build"));
  out.hasOnlineGame = await thrown(() => m.hasOnlineGame("no-such-game"));
  out.saveInfo = await thrown(() => m.saveInfo("no-such-build"));
  out.codeLists = await thrown(() => m.codeLists("no-such-build"));
  out.databaseCodes = await thrown(() => m.databaseCodes("no-such-build"));
  out.cardCodesets = await thrown(() => m.cardCodesets(none + "\\sd.raw", none + "\\game.iso"));
  out.dismissError = await thrown(() => m.dismissError());
  out.stateAfter = await thrown(() => m.getState());
  return out;
})()
