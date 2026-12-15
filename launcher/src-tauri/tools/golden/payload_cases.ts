/* eslint-disable @typescript-eslint/no-explicit-any */
/**
 * The odd payloads a payload golden gives each endpoint (crates/<crate>/tests/golden/payload.golden.ts), shared by
 * the scripts written after it so that every crate is swept with the same values:
 *
 * - the whole payload: none, null, a number, NaN, a text, a list, a boolean, a BigInt (1n and 0n), a Date, a Map,
 *   then {}, the channel's own payload with an extra field and with an extra BigInt;
 * - for each field the channel reads: the field missing, undefined, null, numbers, texts, booleans, lists, objects,
 *   a BigInt (1n and 0n) and a Date, the other fields as the channel's own payload has them.
 *
 * A step's payload is made anew for each use (`payload()`); the handler is given a structured clone of it, as
 * Electron's main process is (`callHandler`).
 */

export const MISSING = Symbol("missing");

/** A field's values. */
export const KINDS: [string, () => unknown][] = [
  ["missing", () => MISSING],
  ["undefined", () => undefined],
  ["null", () => null],
  ["5", () => 5],
  ["0", () => 0],
  ["-1.5", () => -1.5],
  ["NaN", () => NaN],
  ['"x"', () => "x"],
  ['""', () => ""],
  ['"5"', () => "5"],
  ["true", () => true],
  ["false", () => false],
  ["[]", () => []],
  ['["x"]', () => ["x"]],
  ["{}", () => ({})],
  ["{a: 1}", () => ({ a: 1 })],
  ["1n", () => BigInt(1)],
  ["0n", () => BigInt(0)],
  ["Date", () => new Date(0)],
];

/**
 * A field's values that KINDS lacks and Electron's structured clone keeps: a RegExp, the wrapper objects and an object
 * that contains itself (the bridge carries each tagged). A script adds them after KINDS (`[...KINDS, ...ODD_KINDS]`),
 * so that its golden file only gains steps.
 */
export const ODD_KINDS: [string, () => unknown][] = [
  ["RegExp", () => /a.b/gi],
  // eslint-disable-next-line no-new-wrappers
  ["new Number(1)", () => new Number(1)],
  // eslint-disable-next-line no-new-wrappers
  ["new Boolean(false)", () => new Boolean(false)],
  // eslint-disable-next-line no-new-wrappers
  ['new String("x")', () => new String("x")],
  ["Object(1n)", () => Object(BigInt(1))],
  [
    "cycle",
    () => {
      const o: any = { k: 1 };
      o.self = o;
      return o;
    },
  ],
];

/** Whole payloads. */
export const WHOLE: [string, () => unknown][] = [
  ["no payload", () => undefined],
  ["null", () => null],
  ["5", () => 5],
  ["NaN", () => NaN],
  ['"x"', () => "x"],
  ["[]", () => []],
  ["true", () => true],
  ["1n", () => BigInt(1)],
  ["0n", () => BigInt(0)],
  ["Date", () => new Date(0)],
  ["Map", () => new Map([["a", 1]])],
];

export type PayloadStep = { channel: string; name: string; payload: () => unknown };

/** `base()` with `key` set to `make()`'s value (deleted for MISSING). */
export const withField = (base: () => any, key: string, make: () => unknown) => () => {
  const payload = base();
  const value = make();
  if (value === MISSING) {
    delete payload[key];
  } else {
    payload[key] = value;
  }
  return payload;
};

/**
 * The steps of one channel: every whole payload, {}, the channel's own payload (`base`) with an extra field and an
 * extra BigInt, then each of `fields` given each kind of value. `kinds` replaces KINDS for a channel whose values
 * would reach something real (a server, a program).
 */
export function payloadMatrix(
  channel: string,
  base: () => any,
  fields: string[],
  kinds: [string, () => unknown][] = KINDS,
): PayloadStep[] {
  const steps: PayloadStep[] = [];
  for (const [name, make] of WHOLE) {
    steps.push({ channel, name: `payload ${name}`, payload: make });
  }
  steps.push({ channel, name: "payload {}", payload: () => ({}) });
  steps.push({ channel, name: "extra field", payload: () => ({ ...base(), extra: 1 }) });
  steps.push({ channel, name: "extra BigInt", payload: () => ({ ...base(), extra: BigInt(2) }) });
  for (const key of fields) {
    for (const [name, make] of kinds) {
      steps.push({ channel, name: `${key} ${name}`, payload: withField(base, key, make) });
    }
  }
  return steps;
}

/**
 * A channel's ODD_KINDS steps (the whole payload, then each of `fields`), for a script whose golden file was made
 * before ODD_KINDS: added after its other steps, so that the file only gains steps.
 */
export function oddSteps(channel: string, base: () => any, fields: string[]): PayloadStep[] {
  const steps: PayloadStep[] = ODD_KINDS.map(([name, make]) => ({ channel, name: `payload ${name}`, payload: make }));
  for (const key of fields) {
    for (const [name, make] of ODD_KINDS) {
      steps.push({ channel, name: `${key} ${name}`, payload: withField(base, key, make) });
    }
  }
  return steps;
}

type Handler = (event: unknown, payload: unknown) => Promise<unknown>;

/**
 * The step's call through utils/ipc.ts's handler (as `ipcMain.handle` registered it) with a structured clone of its
 * payload: `{ result }` in the bridge's form (codec.ts `encode`), or `{ error }`, the rejection's `String(err)`.
 */
export async function callHandler(
  handlers: Map<string, Handler>,
  step: PayloadStep,
  encode: (value: unknown) => unknown,
): Promise<{ result: unknown } | { error: string }> {
  const handler = handlers.get(step.channel);
  if (!handler) {
    throw new Error(`no handler of ${step.channel}`);
  }
  try {
    const answered = (await handler({}, structuredClone(step.payload()))) as { result: unknown };
    return { result: encode(answered.result) };
  } catch (err) {
    return { error: String(err) };
  }
}
