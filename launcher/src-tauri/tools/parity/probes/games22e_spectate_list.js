/* eslint-disable */
// Work package 22c, flow 2 (read-only): the live games list (spectate_list) and Spectate's state while the two
// launchers' games play each other, as Home > Spectate asks for them. Values that move between two asks (spectator
// counts, times, frame numbers) are compared by type only.
(async () => {
  const e = window.electron;
  const uid = e.settings.getAppSettingsSync().accounts.activeId;
  const shape = (v) =>
    Array.isArray(v)
      ? v.map(shape)
      : v && typeof v === "object"
        ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, /(At|Time|time|frame|Frame|count|Count|spectators|ms|seconds)$/.test(k) && typeof x === "number" ? "<number>" : shape(x)]))
        : v;
  const thrown = async (f) => {
    try {
      return { value: shape(await f()) };
    } catch (x) {
      return { threw: String(x && x.message), name: x && x.name };
    }
  };
  const list = await thrown(() => e.spectate.list(uid));
  // Ours: the game between Red and Blue, found by its players' names.
  const ours = (list.value && (list.value.games || list.value.list || list.value) && JSON.stringify(list.value).includes('"Red"')) || false;
  return { list, oursListed: ours, state: await thrown(() => e.spectate.getState()), refused: await thrown(() => e.spectate.list("not-a-signed-in-account")) };
})()
