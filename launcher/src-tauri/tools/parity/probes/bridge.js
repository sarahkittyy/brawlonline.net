/* eslint-disable */
// What the page has before any call: `window.electron` as the preload left it.
(async () => {
  const e = window.electron;
  const shape = (v, depth = 0) =>
    typeof v === "function"
      ? `fn/${v.length}/${v.name}/${String(v)}`
      : v && typeof v === "object" && depth < 3
      ? Object.fromEntries(Object.keys(v).map((k) => [k, shape(v[k], depth + 1)]))
      : typeof v;
  const out = { __ignore: ["bootstrap.updateState"] };
  out.api = shape({ ...e, bootstrap: null });
  out.bootstrap = e.bootstrap;
  out.frozen = {
    root: Object.isFrozen(e),
    path: Object.isFrozen(e.path),
    bootstrap: Object.isFrozen(e.bootstrap),
    flags: Object.isFrozen(e.bootstrap.flags),
    fn: Object.isFrozen(e.path.join),
    returned: Object.isFrozen(e.settings.getAppSettingsSync()),
    log: Object.isFrozen(window.__electronLog),
  };
  const descriptor = (name) => {
    const { value, ...rest } = Object.getOwnPropertyDescriptor(window, name) ?? {};
    return rest;
  };
  out.descriptors = { electron: descriptor("electron"), log: descriptor("__electronLog") };
  out.process = typeof process;
  out.sameFunctionTwice = e.path.join === e.path.join;
  out.path = {
    join: e.path.join("C:\\a", "..", "b", "c.txt"),
    joinPosix: e.path.join("/a", "../b", "c.txt"),
    sub: [e.utils.isSubdirectory("C:\\a", "C:\\a\\b"), e.utils.isSubdirectory("C:\\a", "C:\\b"), e.utils.isSubdirectory("C:\\a", "D:\\a\\b")],
  };
  const thrown = (f) => {
    try {
      return { value: f() };
    } catch (x) {
      return { name: x.name, message: x.message, ctor: x.constructor.name, keys: Object.keys(x), code: x.code };
    }
  };
  out.errors = {
    joinNumber: thrown(() => e.path.join(1)),
    joinNull: thrown(() => e.path.join("a", null)),
    joinObject: thrown(() => e.path.join({})),
    filePathOfObject: thrown(() => e.utils.getFilePath({})),
    filePathOfMemoryFile: thrown(() => e.utils.getFilePath(new File(["a"], "a.txt"))),
  };
  out.exists = [await e.utils.pathExists("C:\\Windows"), await e.utils.pathExists("C:\\no-such-folder-here")];
  out.rejection = await e.dolphin
    .downloadDolphin("no-such-kind")
    .then(() => "resolved")
    .catch((x) => ({ name: x.name, ctor: x.constructor.name, keys: Object.keys(x), start: x.message.slice(0, 48) }));
  return out;
})()
