/* eslint-disable */
// The settings module: what the page reads at start, an update of a few settings, the change
// events it hears, and the errors of updates the module refuses. The two launchers' profile
// folders (<scratch>\switch22b\<name>) are written as <profile>.
(async () => {
  const e = window.electron;
  const norm = (v) => JSON.parse(JSON.stringify(v ?? null).replace(/switch22b(\\\\|\/)[a-z]+\d*/g, "switch22b/<profile>"));
  const thrown = async (f) => {
    try {
      return { value: norm(await f()) };
    } catch (x) {
      return { threw: String(x && x.message), name: x && x.name };
    }
  };
  const out = {};
  out.atStart = norm(e.settings.getAppSettingsSync());
  const heard = [];
  const stop = e.settings.onSettingChanged((updates) => heard.push(norm(updates)));
  out.update = await thrown(() =>
    e.settings.updateSettings([
      { key: "disableChat", value: true },
      { key: "launcherMusicVolume", value: 0.25 },
      { key: "autoUpdateLauncher", value: false },
    ]),
  );
  out.sameValueAgain = await thrown(() => e.settings.updateSettings([{ key: "disableChat", value: true }]));
  out.unknownKey = await thrown(() => e.settings.updateSettings([{ key: "noSuchSetting", value: 1 }]));
  out.notAnArray = await thrown(() => e.settings.updateSettings({ key: "disableChat", value: false }));
  out.emptyList = await thrown(() => e.settings.updateSettings([]));
  await new Promise((r) => setTimeout(r, 500));
  out.heard = heard;
  out.afterUpdate = norm(e.settings.getAppSettingsSync());
  // Back as it was.
  out.restore = await thrown(() =>
    e.settings.updateSettings([
      { key: "disableChat", value: out.atStart.settings.disableChat },
      { key: "launcherMusicVolume", value: out.atStart.settings.launcherMusicVolume },
      { key: "autoUpdateLauncher", value: out.atStart.settings.autoUpdateLauncher },
    ]),
  );
  stop();
  return out;
})()
