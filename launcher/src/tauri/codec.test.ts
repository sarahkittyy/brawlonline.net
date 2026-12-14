import { describe, expect, it } from "vitest";

import { CloneError, decode, encode, wellFormed } from "./codec";

function roundTrip(value: unknown): unknown {
  return decode(JSON.parse(JSON.stringify(encode(value))));
}

describe("the Tauri launcher's IPC values", () => {
  it("arrive as a structured clone would deliver them", () => {
    const value = {
      text: "a",
      missing: undefined,
      nothing: null,
      when: new Date(1734048000000),
      list: [1, undefined, NaN, -Infinity, -0],
      bytes: new Uint8Array([0, 1, 254, 255]),
      floats: new Float32Array([1.5, -2]),
      map: new Map<string, unknown>([["k", { n: 1 }]]),
      set: new Set([1, 2]),
      big: 12345678901234567890n,
    };
    const got = roundTrip(value) as typeof value;
    expect(got).toEqual(value);
    expect("missing" in got).toBe(true);
    expect(got.when).toBeInstanceOf(Date);
    expect(got.bytes).toBeInstanceOf(Uint8Array);
    expect(got.floats).toBeInstanceOf(Float32Array);
    expect(Object.is(got.list[4], -0)).toBe(true);
  });

  it("keeps an error's name and message", () => {
    const error = new TypeError("bad");
    const got = roundTrip({ error }) as { error: Error };
    expect(got.error).toBeInstanceOf(Error);
    expect(got.error.name).toBe("TypeError");
    expect(got.error.message).toBe("bad");
  });

  it("drops a class and keeps its own fields", () => {
    class Point {
      constructor(readonly x: number) {}
      double() {
        return this.x * 2;
      }
    }
    expect(roundTrip(new Point(2))).toEqual({ x: 2 });
  });

  it("refuses a function, as a structured clone does", () => {
    expect(() => encode({ f: () => 1 })).toThrow(CloneError);
  });

  it("keeps an invalid Date invalid", () => {
    const back = roundTrip({ at: new Date(NaN) }) as { at: Date };
    expect(back.at).toBeInstanceOf(Date);
    expect(Number.isNaN(back.at.getTime())).toBe(true);
  });

  it("keeps an own __proto__ key a key", () => {
    const back = roundTrip(JSON.parse('{"__proto__": {"x": 1}, "y": 2}')) as Record<string, unknown>;
    expect(Object.keys(back)).toEqual(["__proto__", "y"]);
    expect(Object.getPrototypeOf(back)).toBe(Object.prototype);
  });

  it("keeps an object that has the tag's own key apart from a tag", () => {
    const value = { $ppo: "date", v: 5 };
    expect(roundTrip(value)).toEqual(value);
  });

  it("sends a hole in a list as undefined, not as JSON's null", () => {
    // eslint-disable-next-line no-sparse-arrays
    expect(JSON.stringify(encode([1, , 3]))).toBe('[1,{"$ppo":"undefined"},3]');
    expect(JSON.stringify(encode(new Array(2)))).toBe('[{"$ppo":"undefined"},{"$ppo":"undefined"}]');
    expect(JSON.stringify(encode([null]))).toBe("[null]");
  });

  it("gives the Rust side a lone surrogate as U+FFFD, in texts and keys, and keeps pairs", () => {
    const sent = wellFormed(encode({ a: "x\ud800y", "\udc00": ["\ud83d\ude00", "\ud83d"], n: 1 }));
    expect(sent).toEqual({ a: "x\ufffdy", "\ufffd": ["\ud83d\ude00", "\ufffd"], n: 1 });
    expect(wellFormed(encode(new Map([["\ud800", 1]])))).toEqual({ $ppo: "map", v: [["\ufffd", 1]] });
  });
});
