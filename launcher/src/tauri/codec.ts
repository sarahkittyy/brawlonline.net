/**
 * What Electron's IPC carries between the page and the main process is a structured clone: `undefined`,
 * Date, Map, Set, typed arrays, NaN, Error objects, RegExp, the primitive wrappers (`new Boolean`) and objects that
 * contain themselves arrive as themselves. The Tauri launcher's IPC
 * is JSON, so both ends put those values in tagged objects (`{ $ppo: "date", v: 1734048000000 }`) and
 * take them out again: a payload reads the same on the other side as it did under Electron.
 *
 * The Rust side knows the same tags (src-tauri/crates/ipc/src/js.rs).
 */

const TAG = "$ppo";

type Tagged = {
  [TAG]: string;
  v?: unknown;
  t?: string;
  name?: string;
  message?: string;
  stack?: string;
  source?: string;
  flags?: string;
};

const TYPED_ARRAYS: Record<string, (buffer: ArrayBuffer) => unknown> = {
  Uint8Array: (b) => new Uint8Array(b),
  Uint8ClampedArray: (b) => new Uint8ClampedArray(b),
  Int8Array: (b) => new Int8Array(b),
  Uint16Array: (b) => new Uint16Array(b),
  Int16Array: (b) => new Int16Array(b),
  Uint32Array: (b) => new Uint32Array(b),
  Int32Array: (b) => new Int32Array(b),
  Float32Array: (b) => new Float32Array(b),
  Float64Array: (b) => new Float64Array(b),
  BigInt64Array: (b) => new BigInt64Array(b),
  BigUint64Array: (b) => new BigUint64Array(b),
  DataView: (b) => new DataView(b),
  ArrayBuffer: (b) => b,
};

function toBase64(bytes: Uint8Array): string {
  let binary = "";
  const step = 0x8000;
  for (let i = 0; i < bytes.length; i += step) {
    binary += String.fromCharCode(...bytes.subarray(i, i + step));
  }
  return btoa(binary);
}

function fromBase64(text: string): Uint8Array {
  const binary = atob(text);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

/** As the structured clone algorithm refuses a value (a function, a symbol). */
export class CloneError extends Error {
  constructor() {
    super("An object could not be cloned.");
  }
}

export function encode(value: unknown): unknown {
  return encodeValue(value, []);
}

const NONE = Symbol("none");

/** `read()`, or NONE where it throws: a wrapper object's value through its own `valueOf`, which only an object of that kind has. */
function slot(read: () => unknown): unknown {
  try {
    return read();
  } catch {
    return NONE;
  }
}

/**
 * The primitive wrappers and RegExp (as a structured clone tells them: by what the object is, not by its prototype)
 * as their tags: `new Boolean(false)` is `{ $ppo: "booleanObject", v: false }`, `/a/g` is
 * `{ $ppo: "regexp", source: "a", flags: "g" }`. Their own properties are not carried, as in a structured clone.
 */
function wrapperOf(object: object, path: object[]): unknown {
  if ((object as { [Symbol.toStringTag]?: unknown })[Symbol.toStringTag] === undefined) {
    // With no tag of its own, Object.prototype.toString names what the object is (its internal slots): a plain
    // object or a list, the most of what is sent, is none of these, without a thrown error per object.
    const builtin = Object.prototype.toString.call(object);
    if (!["[object Boolean]", "[object Number]", "[object String]", "[object RegExp]"].includes(builtin)) {
      return NONE;
    }
  }
  const sourceOf = Object.getOwnPropertyDescriptor(RegExp.prototype, "source")?.get;
  const flagsOf = Object.getOwnPropertyDescriptor(RegExp.prototype, "flags")?.get;
  if (object !== RegExp.prototype && sourceOf && flagsOf) {
    const source = slot(() => sourceOf.call(object));
    if (source !== NONE) {
      return { [TAG]: "regexp", source, flags: flagsOf.call(object) };
    }
  }
  const kinds: [string, (o: object) => unknown][] = [
    ["booleanObject", (o) => Boolean.prototype.valueOf.call(o)],
    ["numberObject", (o) => Number.prototype.valueOf.call(o)],
    ["stringObject", (o) => String.prototype.valueOf.call(o)],
    ["bigintObject", (o) => BigInt.prototype.valueOf.call(o)],
  ];
  for (const [kind, read] of kinds) {
    const primitive = slot(() => read(object));
    if (primitive !== NONE) {
      return { [TAG]: kind, v: encodeValue(primitive, path) };
    }
  }
  return NONE;
}

/**
 * `path` holds the objects the value is inside of, from the outermost: an object met again inside itself (a cycle)
 * is `{ $ppo: "ref", v: <its index in path> }`, as a structured clone keeps the cycle. An object reached twice
 * otherwise (shared, not a cycle) is sent twice: a handler cannot tell the two apart but by `===`.
 */
function encodeValue(value: unknown, path: object[]): unknown {
  switch (typeof value) {
    case "undefined":
      return { [TAG]: "undefined" };
    case "number":
      if (Number.isNaN(value) || value === Infinity || value === -Infinity) {
        return { [TAG]: "number", v: String(value) };
      }
      if (Object.is(value, -0)) {
        return { [TAG]: "number", v: "-0" };
      }
      return value;
    case "bigint":
      return { [TAG]: "bigint", v: value.toString() };
    case "function":
    case "symbol":
      throw new CloneError();
    case "object":
      break;
    default:
      return value;
  }
  if (value === null) {
    return null;
  }
  const object = value as object;
  const at = path.indexOf(object);
  if (at >= 0) {
    return { [TAG]: "ref", v: at };
  }
  const wrapper = wrapperOf(object, path);
  if (wrapper !== NONE) {
    return wrapper;
  }
  if (object instanceof Date) {
    return { [TAG]: "date", v: object.getTime() };
  }
  if (object instanceof Error) {
    return { [TAG]: "error", name: object.name, message: object.message, stack: object.stack };
  }
  if (object instanceof ArrayBuffer) {
    return { [TAG]: "bytes", t: "ArrayBuffer", v: toBase64(new Uint8Array(object)) };
  }
  if (ArrayBuffer.isView(object)) {
    // A Node Buffer arrives in a page as a Uint8Array.
    const name = object.constructor.name in TYPED_ARRAYS ? object.constructor.name : "Uint8Array";
    return {
      [TAG]: "bytes",
      t: name,
      v: toBase64(new Uint8Array(object.buffer, object.byteOffset, object.byteLength)),
    };
  }
  path.push(object);
  try {
    if (Array.isArray(object)) {
      // A hole is sent as undefined (what reading it gives), not as JSON's null.
      return Array.from(object, (item) => encodeValue(item, path));
    }
    if (object instanceof Map) {
      return {
        [TAG]: "map",
        v: [...object.entries()].map(([k, v]) => [encodeValue(k, path), encodeValue(v, path)]),
      };
    }
    if (object instanceof Set) {
      return { [TAG]: "set", v: [...object.values()].map((item) => encodeValue(item, path)) };
    }
    const out: Record<string, unknown> = {};
    for (const key of Object.keys(object)) {
      setOwn(out, key, encodeValue((object as Record<string, unknown>)[key], path));
    }
    // An object of the page's own with the tag's key (none has one) is kept apart from a tag.
    return TAG in out ? { [TAG]: "object", v: out } : out;
  } finally {
    path.pop();
  }
}

const LONE_SURROGATE = /[\ud800-\udbff](?![\udc00-\udfff])|(?<![\ud800-\udbff])[\udc00-\udfff]/g;

function wellFormedText(text: string): string {
  return text.replace(LONE_SURROGATE, "�");
}

/**
 * An encoded value as the Rust side can read it: a lone surrogate in a text or a key is U+FFFD (as
 * `toWellFormed` makes it). A Rust string cannot hold one, and the JSON reader of Tauri's calls
 * refuses its escape, so the whole call would fail.
 */
export function wellFormed(encoded: unknown): unknown {
  if (typeof encoded === "string") {
    return wellFormedText(encoded);
  }
  if (Array.isArray(encoded)) {
    return encoded.map(wellFormed);
  }
  if (encoded === null || typeof encoded !== "object") {
    return encoded;
  }
  const out: Record<string, unknown> = {};
  for (const key of Object.keys(encoded)) {
    setOwn(out, wellFormedText(key), wellFormed((encoded as Record<string, unknown>)[key]));
  }
  return out;
}

export function decode(value: unknown): unknown {
  return decodeValue(value, []);
}

/** `path`: the objects made so far that the value is inside of, from the outermost (a "ref" names one). */
function decodeValue(value: unknown, path: object[]): unknown {
  if (value === null || typeof value !== "object") {
    return value;
  }
  if (Array.isArray(value)) {
    return inside(path, [] as unknown[], (out) => {
      for (const item of value) {
        out.push(decodeValue(item, path));
      }
    });
  }
  const record = value as Record<string, unknown>;
  if (typeof record[TAG] === "string") {
    const tagged = record as Tagged;
    switch (tagged[TAG]) {
      case "undefined":
        return undefined;
      case "number":
        return tagged.v === "-0" ? -0 : Number(tagged.v);
      case "bigint":
        return BigInt(tagged.v as string);
      case "regexp":
        return new RegExp(tagged.source as string, tagged.flags as string);
      case "booleanObject":
        return Object(decodeValue(tagged.v, path) as boolean);
      case "numberObject":
        return Object(decodeValue(tagged.v, path) as number);
      case "stringObject":
        return Object(decodeValue(tagged.v, path) as string);
      case "bigintObject":
        return Object(decodeValue(tagged.v, path) as bigint);
      case "ref": {
        const target = path[tagged.v as number];
        if (target === undefined) {
          throw new Error(`An IPC value refers to an object it is not inside of (${String(tagged.v)})`);
        }
        return target;
      }
      case "date":
        // An invalid Date's time is NaN, which JSON writes as null (and `new Date(null)` is 1970).
        return new Date(tagged.v === null || tagged.v === undefined ? NaN : (tagged.v as number));
      case "error": {
        const error = new Error(tagged.message);
        error.name = tagged.name ?? "Error";
        error.stack = tagged.stack;
        return error;
      }
      case "bytes": {
        const bytes = fromBase64(tagged.v as string);
        const buffer = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
        return (TYPED_ARRAYS[tagged.t ?? "Uint8Array"] ?? TYPED_ARRAYS.Uint8Array)(buffer);
      }
      case "map":
        return inside(path, new Map(), (out) => {
          for (const [k, v] of tagged.v as [unknown, unknown][]) {
            out.set(decodeValue(k, path), decodeValue(v, path));
          }
        });
      case "set":
        return inside(path, new Set(), (out) => {
          for (const item of tagged.v as unknown[]) {
            out.add(decodeValue(item, path));
          }
        });
      case "object":
        return decodeRecord(tagged.v as Record<string, unknown>, path);
      default:
        throw new Error(`Unknown IPC value tag ${tagged[TAG]}`);
    }
  }
  return decodeRecord(record, path);
}

/** `fill(out)` with `out` in `path`, so that a "ref" inside it can name it; then `out`. */
function inside<T extends object>(path: object[], out: T, fill: (out: T) => void): T {
  path.push(out);
  try {
    fill(out);
  } finally {
    path.pop();
  }
  return out;
}

function decodeRecord(record: Record<string, unknown>, path: object[]): Record<string, unknown> {
  return inside(path, {} as Record<string, unknown>, (out) => {
    for (const key of Object.keys(record)) {
      setOwn(out, key, decodeValue(record[key], path));
    }
  });
}

/** An own "__proto__" key stays a key, as in a structured clone: assigning it would set the prototype. */
function setOwn(out: Record<string, unknown>, key: string, value: unknown): void {
  if (key === "__proto__") {
    Object.defineProperty(out, key, { value, enumerable: true, writable: true, configurable: true });
  } else {
    out[key] = value;
  }
}
