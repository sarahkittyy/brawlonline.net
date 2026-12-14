/* eslint-disable */
// Work package 22c, flow 3: Brawlback against a local stand-in (tools/staging/fake_brawlback.mjs, the launcher's
// test mode: PPO_BRAWLBACK_SERVER, PPO_BRAWLBACK_TEST_PLAYER, PPO_BRAWLBACK_ZIP and PPO_BRAWLBACK_PPLUS_ZIP from
// staging's kept files, nothing from GitHub). window.__bbstep = "setUp" | "connect" | "rooms" | "disconnect" picks the
// step; each one's answer and every state event heard go to window.__bb, which window.__bbstep = "collect" returns.
// Times, progress counts and the profile folder are masked.
(async () => {
  const b = window.electron.brawlback;
  const step = window.__bbstep;
  const mask = (v) =>
    JSON.parse(
      JSON.stringify(v ?? null, (k, x) => (/(At|at|Ms|ms|current|total|bytes|Bytes)$/.test(k) && typeof x === "number" ? "<n>" : x)).replace(
        /games22[a-z](\\\\|\/)[te]\b/g,
        "games22c/<profile>",
      ),
    );
  if (!window.__bb) {
    window.__bb = { states: [], answers: {} };
    window.__bbstop = b.onState((s) => window.__bb.states.push(mask(s)));
  }
  const bb = window.__bb;
  const call = async (name, f) => {
    try {
      bb.answers[name] = { value: mask(await f()) };
    } catch (x) {
      bb.answers[name] = { threw: String(x && x.message), name: x && x.name };
    }
  };
  if (step === "collect") {
    // Runs of job progress folded to their first and last.
    const states = bb.states.filter((s, i, all) => {
      const key = (x) => JSON.stringify({ ...x, job: x && x.job ? { kind: x.job.kind, phase: x.job.phase } : null });
      return i === 0 || i === all.length - 1 || key(s) !== key(all[i - 1]) || key(s) !== key(all[i + 1]);
    });
    return { answers: bb.answers, states, stateCount: bb.states.length, __ignore: ["stateCount"] };
  }
  if (step === "setUp") {
    await call("getStateBefore", () => b.getState());
    // Not awaited here: the set-up unpacks ~600 MB; "collect" later.
    bb.answers.setUp = { pending: true };
    call("setUp", () => b.setUp());
    return "setting up";
  }
  if (step === "connect") {
    await call("connect", () => b.connect("sign-in"));
    await call("getStateConnected", () => b.getState());
    return "connected";
  }
  if (step === "rooms") {
    await call("watchRooms", () => b.watchRooms(true));
    await new Promise((r) => setTimeout(r, 4000));
    await call("getStateRooms", () => b.getState());
    await call("unwatchRooms", () => b.watchRooms(false));
    return "rooms";
  }
  if (step === "disconnect") {
    await call("disconnect", () => b.disconnect());
    await call("getStateAfter", () => b.getState());
    return "disconnected";
  }
  return "no step";
})()
