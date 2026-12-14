/* eslint-disable */
// The Dolphin manager's questions that start nothing: paths, the play key file, missing DLLs, the
// Project+ versions (their server is a closed port), render jobs, the chat key, and the errors of
// steps that need a Dolphin there is none of. No Dolphin is started, nothing is downloaded. The
// profile folders (<scratch>\switch22b\<name>) are written as <profile>.
(async () => {
  const d = window.electron.dolphin;
  const norm = (v) => JSON.parse(JSON.stringify(v ?? null).replace(/switch22b(\\\\|\/)[a-z]+\d*/g, "switch22b/<profile>"));
  const thrown = async (f) => {
    try {
      return { value: norm(await f()) };
    } catch (x) {
      return { threw: norm(String(x && x.message)), name: x && x.name };
    }
  };
  const events = [];
  const stop = d.onEvent((e) => events.push(e && e.type));
  const out = {};
  out.netplayPaths = await thrown(() => d.getDolphinPaths("netplay"));
  out.playbackPaths = await thrown(() => d.getDolphinPaths("playback"));
  out.badType = await thrown(() => d.getDolphinPaths("nonsense"));
  out.playKeyExists = await thrown(() =>
    d.checkPlayKeyExists({ uid: "u", playKey: "k", connectCode: "ABCD#1", displayName: "Nobody", latestVersion: "" }),
  );
  out.missingDllsNetplay = await thrown(() => d.findMissingDlls("netplay"));
  out.missingDllsPlayback = await thrown(() => d.findMissingDlls("playback"));
  out.pplusVersions = await thrown(() => d.getPPlusVersions());
  out.projectPlus = await thrown(() => d.getProjectPlus());
  out.renderJobs = await thrown(() => d.getRenderJobs());
  out.chatKey = await thrown(() => d.getChatKey());
  out.closeNetplayIfIdle = await thrown(() => d.closeNetplayIfIdle());
  out.cancelRenderUnknown = await thrown(() => d.cancelRender("no-such-job"));
  out.cancelRoomLaunchUnknown = await thrown(() => d.cancelRoomLaunch("no-such-launch"));
  await new Promise((r) => setTimeout(r, 300));
  stop();
  out.events = events;
  return out;
})()
