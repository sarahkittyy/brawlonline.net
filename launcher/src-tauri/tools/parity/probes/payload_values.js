/* eslint-disable */
// Values JSON has no word for, sent by the page as an endpoint's whole payload (replays.searchGames
// hands its argument to ipcRenderer.invoke as it is, and its handler reads `limit` first): what the
// page gets back. No replay folder is read: each value is refused before a search starts, or
// searches the scratch profile's empty replay folder.
(async () => {
  const e = window.electron;
  const outcome = async (make) => {
    try {
      const value = make();
      const answer = await e.replays.searchGames(value);
      return { resolved: answer === undefined ? "undefined" : JSON.stringify(answer).slice(0, 80) };
    } catch (x) {
      return { name: x.name, message: x.message.replace(/\[Request \d+\]/g, "[Request N]") };
    }
  };
  const cases = {
    nothing: () => undefined,
    null: () => null,
    number: () => 5,
    nan: () => NaN,
    bigint: () => 5n,
    zeroBigint: () => 0n,
    date: () => new Date(0),
    map: () => new Map([["limit", 1]]),
    bytes: () => new Uint8Array([1]),
    hole: () => [1, , 3],
    fn: () => () => 1,
    fnField: () => ({ limit: 1, f() {} }),
    symbol: () => Symbol("s"),
    symbolField: () => ({ limit: 1, s: Symbol("s") }),
    cycle: () => {
      const o = { limit: "x" };
      o.self = o;
      return o;
    },
    cycleLimit: () => {
      const o = { limit: 1 };
      o.self = o;
      return o;
    },
    cycleList: () => {
      const a = [1];
      a.push(a);
      return { limit: 1, a };
    },
    deepCycle: () => {
      const o = { limit: 1, a: { b: [{ c: {} }] } };
      o.a.b[0].c.d = o.a;
      return o;
    },
    cycleAfterBigint: () => {
      const o = { limit: 1, b: 1n };
      o.self = o;
      return o;
    },
    regexp: () => /a/g,
    booleanObject: () => new Boolean(false),
    stringObject: () => new String("s"),
    wrapperLimit: () => ({ limit: new Number(1) }),
    regexpLimit: () => ({ limit: /1/ }),
    bigintObjectField: () => ({ limit: 1, b: Object(1n) }),
    bigintField: () => ({ limit: 1n }),
    loneSurrogate: () => "a\ud800",
    loneSurrogateFolder: () => ({ folder: "C:\\no-such\ud800", limit: 1 }),
  };
  const out = {};
  for (const [name, make] of Object.entries(cases)) {
    out[name] = await outcome(make);
  }
  return out;
})()
