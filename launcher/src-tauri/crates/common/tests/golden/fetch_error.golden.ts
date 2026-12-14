/**
 * utils/fetch_error.ts, for src/fetch_error.rs:
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/fetch_error.golden.ts > src-tauri/crates/common/tests/golden/fetch_error.json
 *
 * Each error is written as a description (`class`, `message`, `code`, `errors`, `cause`) and built here from it, as
 * the Rust test builds its own from the same description.
 */
import { fetchErrorMessage, isNoAnswer, NO_ANSWER_RETRY_MS } from "utils/fetch_error";

import { printGolden, seededRandom } from "./_lines";

const random = seededRandom(0xfe7c4);
const pick = <T>(items: readonly T[]): T => items[Math.floor(random() * items.length)];

type Described =
  | null
  | string
  | number
  | boolean
  | { class: string; message?: unknown; code?: unknown; errors?: unknown; cause?: Described };

function build(d: Described): unknown {
  if (d === null || typeof d !== "object") {
    return d;
  }
  const errors = Array.isArray(d.errors) ? d.errors.map((e) => build(e as Described)) : d.errors;
  let value: Record<string, unknown>;
  if (d.class === "object") {
    value = {};
    if ("message" in d) {
      value.message = d.message;
    }
  } else if (d.class === "AggregateError") {
    value = new AggregateError([], d.message as string) as unknown as Record<string, unknown>;
  } else if (d.class === "TypeError") {
    value = new TypeError(d.message as string) as unknown as Record<string, unknown>;
  } else if (d.class === "RangeError") {
    value = new RangeError(d.message as string) as unknown as Record<string, unknown>;
  } else {
    value = new Error(d.message as string) as unknown as Record<string, unknown>;
  }
  if ("code" in d) {
    value.code = d.code;
  }
  if ("errors" in d) {
    value.errors = errors;
  } else if (d.class === "AggregateError") {
    delete value.errors;
  }
  if ("cause" in d) {
    value.cause = build(d.cause ?? null);
  }
  return value;
}

const MESSAGES = [
  "fetch failed",
  "getaddrinfo ENOTFOUND api.github.com",
  "connect ETIMEDOUT 140.82.112.6:443",
  "connect ENETUNREACH 2606:50c0::1:443",
  "connect ECONNREFUSED 127.0.0.1:9",
  "read ECONNRESET",
  "unable to get local issuer certificate",
  "other side closed",
  "Connect Timeout Error",
  "GitHub answered HTTP 403",
  "",
  "é😀",
];
const CODES = [
  "ENOTFOUND",
  "ETIMEDOUT",
  "ENETUNREACH",
  "ECONNREFUSED",
  "ECONNRESET",
  "UNABLE_TO_GET_ISSUER_CERT_LOCALLY",
  "UND_ERR_SOCKET",
  "UND_ERR_CONNECT_TIMEOUT",
  "",
];
const CLASSES = ["Error", "Error", "Error", "TypeError", "AggregateError", "RangeError", "object"];
const PRIMITIVES: Described[] = ["a text", "", 0, 5, -1.5, 1e21, true, false, "fetch failed", "read ECONNRESET"];

function randomCause(depth: number): Described {
  const roll = random();
  if (roll < 0.12 || depth > 5) {
    return null;
  }
  if (roll < 0.22) {
    return pick(PRIMITIVES);
  }
  const d: { class: string; message?: unknown; code?: unknown; errors?: unknown; cause?: Described } = {
    class: pick(CLASSES),
  };
  if (d.class !== "object" || random() < 0.7) {
    d.message = random() < 0.75 ? pick(MESSAGES) : "";
  }
  if (d.class === "object" && random() < 0.15) {
    d.message = pick<unknown>([5, null, true, ["x"]]);
  }
  if (random() < 0.55) {
    d.code = random() < 0.9 ? pick(CODES) : pick<unknown>([404, null, false]);
  }
  if (d.class === "AggregateError" || random() < 0.08) {
    d.errors =
      random() < 0.9
        ? Array.from({ length: Math.floor(random() * 4) }, () => randomCause(depth + 1))
        : pick<unknown>(["not a list", 3, null, { 0: "x" }]);
  }
  if (random() < 0.5) {
    d.cause = randomCause(depth + 1);
  }
  return d;
}

const lookup: Described = { class: "Error", message: "getaddrinfo ENOTFOUND api.github.com", code: "ENOTFOUND" };
const ERRORS: Described[] = [
  { class: "TypeError", message: "fetch failed", cause: lookup },
  {
    class: "TypeError",
    message: "fetch failed",
    cause: {
      class: "Error",
      message: "unable to get local issuer certificate",
      code: "UNABLE_TO_GET_ISSUER_CERT_LOCALLY",
    },
  },
  {
    class: "TypeError",
    message: "fetch failed",
    cause: {
      class: "AggregateError",
      message: "",
      code: "ETIMEDOUT",
      errors: [
        { class: "Error", message: "connect ETIMEDOUT 140.82.112.6:443", code: "ETIMEDOUT" },
        { class: "Error", message: "connect ENETUNREACH 2606:50c0::1:443", code: "ENETUNREACH" },
      ],
    },
  },
  { class: "Error", message: "GitHub answered HTTP 403" },
  { class: "TypeError", message: "fetch failed" },
  { class: "TypeError", message: "fetch failed", cause: null },
  { class: "TypeError", message: "fetch failed", cause: "a text" },
  { class: "TypeError", message: "fetch failed", cause: 5 },
  { class: "TypeError", message: "fetch failed", cause: "fetch failed" },
  { class: "TypeError", message: "fetch failed ", cause: lookup },
  { class: "TypeError", message: "Fetch failed", cause: lookup },
  { class: "Error", message: "fetch failed", cause: lookup },
  { class: "RangeError", message: "fetch failed", cause: lookup },
  { class: "object", message: "fetch failed", cause: lookup },
  { class: "object" },
  { class: "Error", message: "it said getaddrinfo ENOTFOUND api.github.com already", cause: lookup },
  { class: "Error", message: "", cause: lookup },
  { class: "TypeError", message: "fetch failed", cause: { class: "Error", message: "", code: "ECONNRESET" } },
  { class: "TypeError", message: "fetch failed", cause: { class: "Error", message: "", code: "" } },
  // Five causes deep: the fifth is not read.
  {
    class: "TypeError",
    message: "fetch failed",
    cause: {
      class: "Error",
      message: "",
      cause: {
        class: "Error",
        message: "",
        cause: { class: "Error", message: "", cause: { class: "Error", message: "four deep", cause: null } },
      },
    },
  },
  {
    class: "TypeError",
    message: "fetch failed",
    cause: {
      class: "Error",
      message: "",
      cause: {
        class: "Error",
        message: "",
        cause: {
          class: "Error",
          message: "",
          cause: { class: "Error", message: "", cause: { class: "Error", message: "five deep" } },
        },
      },
    },
  },
  {
    class: "TypeError",
    message: "fetch failed",
    cause: {
      class: "AggregateError",
      message: "All failed",
      errors: [lookup, lookup, null, "", { class: "Error", message: "" }, "a text", "a text"],
    },
  },
  {
    class: "TypeError",
    message: "fetch failed",
    cause: { class: "AggregateError", message: "All failed", code: "EALL", errors: [] },
  },
  {
    class: "TypeError",
    message: "fetch failed",
    cause: { class: "AggregateError", message: "All failed", code: "EALL", errors: [null, ""] },
  },
];
while (ERRORS.length < 800) {
  const d = randomCause(0);
  if (d !== null && typeof d === "object") {
    if (random() < 0.5) {
      d.class = "TypeError";
      d.message = "fetch failed";
    }
    ERRORS.push(d);
  }
}

printGolden({
  constants: [{ NO_ANSWER_RETRY_MS }],
  errors: ERRORS.map((err) => {
    const built = build(err);
    return { err, fetchErrorMessage: fetchErrorMessage(built), isNoAnswer: isNoAnswer(built) };
  }),
});
