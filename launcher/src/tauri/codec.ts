/**
 * What Electron's IPC carries between the page and the main process is a structured clone: `undefined`,
 * Date, Map, Set, typed arrays, NaN and Error objects arrive as themselves. The Tauri launcher's IPC
 * is JSON, so both ends put those values in tagged objects (`{ $ppo: "date", v: 1734048000000 }`) and
 * take them out again: a payload reads the same on the other side as it did under Electron.
 *
 * The Rust side knows the same tags (src-tauri/crates/ipc/src/js.rs).
 */

const TAG = "$ppo";

type Tagged = { [TAG]: string; v?: unknown; t?: string; name?: string; message?: string; stack?: string };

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
  return encodeValue(value, new Set());
}

function encodeValue(value: unknown, seen: Set<object>): unknown {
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
  if (seen.has(object)) {
    // A structured clone keeps cycles and shared references; no payload of the launcher's has one.
    throw new Error("The launcher's IPC does not carry an object that contains itself");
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
  seen.add(object);
  try {
    if (Array.isArray(object)) {
      // A hole is sent as undefined (what reading it gives), not as JSON's null.
      return Array.from(object, (item) => encodeValue(item, seen));
    }
    if (object instanceof Map) {
      return {
        [TAG]: "map",
        v: [...object.entries()].map(([k, v]) => [encodeValue(k, seen), encodeValue(v, seen)]),
      };
    }
    if (object instanceof Set) {
      return { [TAG]: "set", v: [...object.values()].map((item) => encodeValue(item, seen)) };
    }
    const out: Record<string, unknown> = {};
    for (const key of Object.keys(object)) {
      setOwn(out, key, encodeValue((object as Record<string, unknown>)[key], seen));
    }
    // An object of the page's own with the tag's key (none has one) is kept apart from a tag.
    return TAG in out ? { [TAG]: "object", v: out } : out;
  } finally {
    seen.delete(object);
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
  if (value === null || typeof value !== "object") {
    return value;
  }
  if (Array.isArray(value)) {
    return value.map(decode);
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
        return new Map((tagged.v as [unknown, unknown][]).map(([k, v]) => [decode(k), decode(v)]));
      case "set":
        return new Set((tagged.v as unknown[]).map(decode));
      case "object":
        return decodeRecord(tagged.v as Record<string, unknown>);
      default:
        throw new Error(`Unknown IPC value tag ${tagged[TAG]}`);
    }
  }
  return decodeRecord(record);
}

function decodeRecord(record: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const key of Object.keys(record)) {
    setOwn(out, key, decode(record[key]));
  }
  return out;
}

/** An own "__proto__" key stays a key, as in a structured clone: assigning it would set the prototype. */
function setOwn(out: Record<string, unknown>, key: string, value: unknown): void {
  if (key === "__proto__") {
    Object.defineProperty(out, key, { value, enumerable: true, writable: true, configurable: true });
  } else {
    out[key] = value;
  }
}
