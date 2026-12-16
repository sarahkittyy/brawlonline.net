import { describe, expect, it } from "vitest";

import { CloneError, decode, encode, wellFormed } from "./codec";

function roundTrip(value: unknown): unknown {
  return decode(JSON.parse(JSON.stringify(encode(value))));
}

describe("the values the page and the app send each other", () => {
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

  it("keeps a RegExp and the primitive wrappers what they are, without their own properties", () => {
    const sent = encode([
      /a\/b/gi,
      new Boolean(false),
      Object.assign(new String("s"), { x: 1 }),
      new Number(-0),
      Object(5n),
    ]);
    expect(JSON.parse(JSON.stringify(sent))).toEqual([
      { $ppo: "regexp", source: "a\\/b", flags: "gi" },
      { $ppo: "booleanObject", v: false },
      { $ppo: "stringObject", v: "s" },
      { $ppo: "numberObject", v: { $ppo: "number", v: "-0" } },
      { $ppo: "bigintObject", v: { $ppo: "bigint", v: "5" } },
    ]);
    const [regexp, bool, text, number, big] = roundTrip([
      /a/g,
      new Boolean(false),
      new String("s"),
      new Number(-0),
      Object(5n),
    ]) as object[];
    expect(regexp).toBeInstanceOf(RegExp);
    expect(String(regexp)).toBe("/a/g");
    expect(bool).toBeInstanceOf(Boolean);
    expect(bool.valueOf()).toBe(false);
    expect(text).toBeInstanceOf(String);
    expect(Object.keys(text)).toEqual(["0"]);
    expect(Object.is(number.valueOf(), -0)).toBe(true);
    expect(typeof big).toBe("object");
    expect(big.valueOf()).toBe(5n);
  });

  it("does not take an object for a wrapper by its prototype or tag", () => {
    expect(encode(Object.create(Boolean.prototype))).toEqual({});
    expect(encode({ [Symbol.toStringTag]: "Boolean", k: 1 })).toEqual({ k: 1 });
    expect(encode(Object.setPrototypeOf(new String("ab"), Object.prototype))).toEqual({
      $ppo: "stringObject",
      v: "ab",
    });
  });

  it("keeps a cycle, and sends an object reached twice twice", () => {
    const o: Record<string, unknown> = { k: 1 };
    o.self = o;
    o.list = [o, new Map([["m", o]])];
    expect(JSON.parse(JSON.stringify(encode(o)))).toEqual({
      k: 1,
      self: { $ppo: "ref", v: 0 },
      list: [
        { $ppo: "ref", v: 0 },
        { $ppo: "map", v: [["m", { $ppo: "ref", v: 0 }]] },
      ],
    });
    const back = roundTrip(o) as { self: unknown; list: [unknown, Map<string, unknown>] };
    expect(back.self).toBe(back);
    expect(back.list[0]).toBe(back);
    expect(back.list[1].get("m")).toBe(back);
    const inner: Record<string, unknown> = {};
    inner.up = inner;
    const shared = { a: inner, b: inner };
    expect(JSON.parse(JSON.stringify(encode(shared)))).toEqual({
      a: { up: { $ppo: "ref", v: 1 } },
      b: { up: { $ppo: "ref", v: 1 } },
    });
    const sharedBack = roundTrip(shared) as { a: { up: unknown }; b: { up: unknown } };
    expect(sharedBack.a.up).toBe(sharedBack.a);
    expect(sharedBack.b.up).toBe(sharedBack.b);
    expect(() => JSON.stringify(roundTrip(o))).toThrow("Converting circular structure to JSON");
  });

  it("gives the app a lone surrogate as U+FFFD, in texts and keys, and keeps pairs", () => {
    const sent = wellFormed(encode({ a: "x\ud800y", "\udc00": ["\ud83d\ude00", "\ud83d"], n: 1 }));
    expect(sent).toEqual({ a: "x\ufffdy", "\ufffd": ["\ud83d\ude00", "\ufffd"], n: 1 });
    expect(wellFormed(encode(new Map([["\ud800", 1]])))).toEqual({ $ppo: "map", v: [["\ufffd", 1]] });
  });
});
