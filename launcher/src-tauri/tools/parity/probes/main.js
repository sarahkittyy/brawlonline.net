/* eslint-disable */
// main's endpoints that start nothing, signed out, with the update server a closed port: the
// required update, the update check's error, an ISO check of files that are not discs, the netplay
// networks, the social, Discord and spectate state. No bug report is sent, no update installed.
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
  const scratch = "E:\\brawl-online-testing\\tauri-launcher\\switch22b";
  const out = {};
  out.requiredAppUpdate = await thrown(() => e.common.requiredAppUpdate());
  out.checkForAppUpdates = await thrown(() => e.common.checkForAppUpdates());
  out.isoMissing = await thrown(() => e.common.checkValidIso(scratch + "\\no-such.iso"));
  out.isoNotADisc = await thrown(() => e.common.checkValidIso(scratch + "\\start.ps1"));
  out.isoFolder = await thrown(() => e.common.checkValidIso(scratch));
  out.takeBrawlLinks = await thrown(() => e.common.takeBrawlLinks());
  out.social = await thrown(() => e.social.getState());
  out.discord = await thrown(() => e.discord.gameState());
  out.spectate = await thrown(() => e.spectate.getState());
  out.spectateList = await thrown(() => e.spectate.list("00000000-0000-4000-8000-000000000000"));
  out.pathExists = [
    await thrown(() => e.utils.pathExists(scratch)),
    await thrown(() => e.utils.pathExists(scratch + "\\no-such")),
  ];
  return out;
})()
