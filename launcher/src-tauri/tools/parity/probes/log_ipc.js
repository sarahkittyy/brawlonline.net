/* eslint-disable */
// electron-log's `ipc` transport: the main process's log lines as they reach the page
// (`__ELECTRON_LOG_IPC__`, posted to the page as `{ cmd: "message", ...message }`, which the page's
// electron-log prints on its console). Each step makes the main process log something, and the
// messages that arrive in the next 1.5 s are kept (those naming the probe or its failed call; any
// other line the launcher logged meanwhile is only counted). Dates are compared by their type.
(async () => {
  const arrived = [];
  const listener = (event) => {
    if (event.data && event.data.cmd === "message") {
      arrived.push(event.data);
    }
  };
  window.addEventListener("message", listener);
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const describe = (message) => {
    const { date, ...rest } = message;
    return { keys: Object.keys(message), date: Object.prototype.toString.call(date), ...rest };
  };
  const ours = (message) => JSON.stringify(message.data).match(/log_ipc probe|log_ipc_none/);
  // A count of the page's searches so far, which the module numbers its lines with.
  const unnumbered = (message) => ({ ...message, data: JSON.parse(JSON.stringify(message.data).replace(/\[Request \d+\]/g, "[Request N]")) });
  const steps = {};
  const step = async (name, act) => {
    arrived.length = 0;
    let result;
    try {
      result = await act();
    } catch (err) {
      result = { threw: String(err && err.message).slice(0, 60) };
    }
    await wait(1500);
    steps[name] = { result, messages: arrived.filter(ours).map(unnumbered).map(describe), others: arrived.filter((m) => !ours(m)).length };
  };
  const send = (message) => window.__electronLog.sendToMain(message);
  // A module's own lines: the replays search of a folder that is not there (under the scratch folder,
  // which `parity.mjs` names with PARITY_SCRATCH).
  await step("moduleLines", () =>
    window.electron.replays
      .searchGames({ folderPath: "E:\\brawl-online-testing\\tauri-launcher\\switch22b\\log_ipc_none", limit: 1 })
      .then((r) => ({ files: r && r.files ? r.files.length : null }), (e) => ({ threw: String(e && e.message).slice(0, 60) })),
  );
  // Messages of the page that are not its logger's come back as the main process's.
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly", "custom"]) {
    await step(`level_${level}`, () =>
      send({ data: [`log_ipc probe ${level}`, 1, true, null], level, scope: "probe", variables: { processType: "probe", extra: "x" } }),
    );
  }
  await step("deep", () =>
    send({
      data: ["log_ipc probe deep", { a: { b: { c: { d: 1 } } }, l: [[[1]]], 2: 0, 1: "", f: false }],
      level: "info",
      variables: ["v0", "v1"],
    }),
  );
  await step("noScope", () => send({ data: ["log_ipc probe no scope"], level: "warn" }));
  await step("ownFields", () => send({ data: ["log_ipc probe own fields"], level: "info", scope: "", own: { n: 1 }, logId: "default" }));
  // The page's own logger's messages are not sent back.
  await step("renderer", () => send({ data: ["log_ipc probe renderer"], level: "warn", variables: { processType: "renderer" } }));
  window.removeEventListener("message", listener);
  const othersSeen = Object.values(steps).reduce((n, s) => n + s.others, 0);
  for (const s of Object.values(steps)) {
    delete s.others;
  }
  return { __ignore: ["othersSeen"], othersSeen, steps };
})()
