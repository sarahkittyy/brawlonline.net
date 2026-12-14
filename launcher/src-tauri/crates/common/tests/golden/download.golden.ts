/**
 * utils/download.ts with a scripted `fetch` in place of Node's, for src/download.rs:
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/download.golden.ts <scratch folder> > src-tauri/crates/common/tests/golden/download.json
 *
 * Each scenario: the file that is there before, the call, the answers `fetch` gives in turn (a status with its
 * headers and a body in pieces, which may fail part way; or what it throws), and from the TypeScript: what it asked,
 * how the call ended, every progress report and the file afterwards. The scenario's folder is written `<dir>`.
 * The body is BODY_SIZE bytes, byte i being (i * 7 + (i >> 8)) mod 256; a piece is [from, to] of it. Errors are
 * described as in fetch_error.golden.ts. The Rust test gives its own transport the same answers and compares.
 */
import fs from "fs";
import path from "path";
import { download } from "utils/download";

import { printGolden } from "./_lines";

const BODY_SIZE = 100_000;
const BODY = Buffer.from(Array.from({ length: BODY_SIZE }, (_, i) => (i * 7 + (i >> 8)) & 0xff));
const HAVE = 40_000;
const LINK = "https://downloads.example/files/Project%2B.zip?x=1";

type ErrorDescription = { class: string; message: string; code?: string; cause?: ErrorDescription };
type Answer =
  | { throws: ErrorDescription }
  | {
      status: number;
      statusText: string;
      headers: Array<[string, string]>;
      body: null | { pieces: Array<[number, number]>; fails?: ErrorDescription };
    };

function buildError(d: ErrorDescription): Error {
  const err = d.class === "TypeError" ? new TypeError(d.message) : new Error(d.message);
  if (d.code !== undefined) {
    (err as { code?: string }).code = d.code;
  }
  if (d.cause !== undefined) {
    (err as { cause?: unknown }).cause = buildError(d.cause);
  }
  return err;
}

const refused: ErrorDescription = {
  class: "TypeError",
  message: "fetch failed",
  cause: { class: "Error", message: "connect ECONNREFUSED 127.0.0.1:9", code: "ECONNREFUSED" },
};
const terminated: ErrorDescription = {
  class: "TypeError",
  message: "terminated",
  cause: { class: "Error", message: "other side closed", code: "UND_ERR_SOCKET" },
};

const whole = (
  pieces: Array<[number, number]> = [
    [0, 30_000],
    [30_000, 65_536],
    [65_536, BODY_SIZE],
  ],
): Answer => ({
  status: 200,
  statusText: "OK",
  headers: [
    ["content-length", String(BODY_SIZE)],
    ["content-type", "application/octet-stream"],
  ],
  body: { pieces },
});
const partial = (
  from: number,
  contentRange: string | null = `bytes ${from}-${BODY_SIZE - 1}/${BODY_SIZE}`,
): Answer => ({
  status: 206,
  statusText: "Partial Content",
  headers: [
    ["content-length", String(BODY_SIZE - from)],
    ...(contentRange === null ? [] : [["content-range", contentRange] as [string, string]]),
  ],
  body: {
    pieces: [
      [from, 70_000],
      [70_000, BODY_SIZE],
    ],
  },
});
const status = (
  code: number,
  statusText: string,
  body: { pieces: Array<[number, number]> } | null = { pieces: [[0, 12]] },
): Answer => ({
  status: code,
  statusText,
  headers: [["content-type", "text/plain"]],
  body,
});
const unsatisfiable: Answer = {
  status: 416,
  statusText: "Range Not Satisfiable",
  headers: [["content-range", `bytes */${BODY_SIZE}`]],
  body: { pieces: [] },
};

type Scenario = {
  name: string;
  answers: Answer[];
  /** How many of the body's bytes the file has before ("x": ten bytes that are not the body's). */
  before?: number | "x";
  overwrite?: boolean;
  resume?: boolean;
  /** The file's place in the scenario's folder. */
  file?: string;
};

const tenths: Array<[number, number]> = Array.from({ length: 10 }, (_, i) => [i * 10_000, (i + 1) * 10_000]);

const SCENARIOS: Scenario[] = [
  { name: "a new file, in folders that are not there yet", answers: [whole()], file: "a/b/new.bin" },
  { name: "a file that is there", answers: [], before: "x" },
  {
    name: "a file that is there, overwrite false and resume false",
    answers: [],
    before: "x",
    overwrite: false,
    resume: false,
  },
  { name: "a file that is there, overwrite", answers: [whole()], before: "x", overwrite: true },
  {
    name: "a part that is there, overwrite and resume",
    answers: [partial(HAVE)],
    before: HAVE,
    overwrite: true,
    resume: true,
  },
  { name: "resume with nothing there", answers: [whole()], resume: true },
  { name: "resume an empty file", answers: [whole()], before: 0, resume: true },
  { name: "resume a part", answers: [partial(HAVE)], before: HAVE, resume: true },
  { name: "resume a part of one byte", answers: [partial(1)], before: 1, resume: true },
  { name: "resume, the server sends the whole file", answers: [whole()], before: HAVE, resume: true },
  {
    name: "resume a whole file: 416, then from the start",
    answers: [unsatisfiable, whole()],
    before: BODY_SIZE,
    resume: true,
  },
  {
    name: "resume: 416, then 404",
    answers: [unsatisfiable, status(404, "Not Found")],
    before: BODY_SIZE,
    resume: true,
  },
  {
    name: "resume: 416, then no answer",
    answers: [unsatisfiable, { throws: refused }],
    before: BODY_SIZE,
    resume: true,
  },
  { name: "416 without a part", answers: [unsatisfiable] },
  { name: "resume, the range starts elsewhere", answers: [partial(5)], before: HAVE, resume: true },
  { name: "resume, 206 without a range", answers: [partial(HAVE, null)], before: HAVE, resume: true },
  {
    name: "resume, a range without a total",
    answers: [partial(HAVE, `bytes ${HAVE}-${BODY_SIZE - 1}/*`)],
    before: HAVE,
    resume: true,
  },
  {
    name: "resume, a range in other words",
    answers: [partial(HAVE, `Bytes ${HAVE}-${BODY_SIZE - 1}/${BODY_SIZE}`)],
    before: HAVE,
    resume: true,
  },
  {
    name: "resume, a range with zeros in front",
    answers: [partial(HAVE, `bytes 0${HAVE}-${BODY_SIZE - 1}/0${BODY_SIZE}`)],
    before: HAVE,
    resume: true,
  },
  { name: "206 from the start without asking", answers: [{ ...partial(0), body: { pieces: [[0, BODY_SIZE]] } }] },
  { name: "206 from elsewhere without asking", answers: [partial(5)] },
  { name: "404", answers: [status(404, "Not Found")] },
  { name: "404, resume keeps the part", answers: [status(404, "Not Found")], before: HAVE, resume: true },
  { name: "404, overwrite", answers: [status(404, "Not Found")], before: "x", overwrite: true },
  { name: "a status with its own words", answers: [status(418, "Odd Reason")] },
  { name: "a status without words", answers: [status(500, "")] },
  { name: "a redirect that was not followed", answers: [status(302, "Found", null)] },
  { name: "299", answers: [{ ...whole(), status: 299, statusText: "Odd" }] },
  { name: "204", answers: [{ status: 204, statusText: "No Content", headers: [], body: null }] },
  { name: "200 without a body", answers: [{ status: 200, statusText: "OK", headers: [], body: null }] },
  {
    name: "an empty body",
    answers: [{ status: 200, statusText: "OK", headers: [["content-length", "0"]], body: { pieces: [] } }],
  },
  {
    name: "no length",
    answers: [
      {
        status: 200,
        statusText: "OK",
        headers: [],
        body: {
          pieces: [
            [0, 50_000],
            [50_000, BODY_SIZE],
          ],
        },
      },
    ],
  },
  { name: "ten pieces", answers: [whole(tenths)] },
  {
    name: "an empty piece in the middle",
    answers: [
      whole([
        [0, 10],
        [10, 10],
        [10, BODY_SIZE],
      ]),
    ],
  },
  { name: "a length that is not the body's", answers: [{ ...whole(), headers: [["content-length", "5"]] }] },
  { name: "a length of letters", answers: [{ ...whole(), headers: [["content-length", "abc"]] }] },
  { name: "a length of a fraction", answers: [{ ...whole(), headers: [["content-length", "1.5"]] }] },
  { name: "a length of hex digits", answers: [{ ...whole(), headers: [["content-length", "0x10"]] }] },
  {
    name: "a length of more than 2^64",
    answers: [{ ...whole(), headers: [["content-length", "99999999999999999999"]] }],
  },
  { name: "a length of a minus", answers: [{ ...whole(), headers: [["content-length", "-5"]] }] },
  { name: "a length of an exponent", answers: [{ ...whole(), headers: [["content-length", "1e3"]] }] },
  { name: "a length of Infinity", answers: [{ ...whole(), headers: [["content-length", "Infinity"]] }] },
  { name: "the connection drops", answers: [{ ...whole(), body: { pieces: [[0, 30_000]], fails: terminated } }] },
  {
    name: "the connection drops, resume keeps what came",
    answers: [{ ...whole(), body: { pieces: [[0, 30_000]], fails: terminated } }],
    resume: true,
  },
  {
    name: "the connection drops on a resumed part",
    answers: [{ ...partial(HAVE), body: { pieces: [[HAVE, 70_000]], fails: terminated } }],
    before: HAVE,
    resume: true,
  },
  {
    name: "the connection drops, overwrite",
    answers: [{ ...whole(), body: { pieces: [[0, 30_000]], fails: terminated } }],
    before: "x",
    overwrite: true,
  },
  { name: "no answer", answers: [{ throws: refused }] },
  { name: "no answer, resume keeps the part", answers: [{ throws: refused }], before: HAVE, resume: true },
  { name: "no answer, overwrite", answers: [{ throws: refused }], before: "x", overwrite: true },
];

async function main(): Promise<void> {
  const scratch = fs.mkdtempSync(path.join(process.argv[2], "dl-"));
  const cases: unknown[] = [];
  for (const [i, s] of SCENARIOS.entries()) {
    const dir = path.join(scratch, String(i));
    const relative = s.file ?? "file.bin";
    const file = path.join(dir, relative);
    if (s.before !== undefined) {
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, s.before === "x" ? Buffer.from("not a body") : BODY.subarray(0, s.before));
    }
    const requests: unknown[] = [];
    const answers = [...s.answers];
    globalThis.fetch = (async (url: string, init?: { headers?: Record<string, string> }) => {
      requests.push({ url, headers: Object.entries(init?.headers ?? {}) });
      const answer = answers.shift();
      if (!answer) {
        throw new Error("the scenario has no more answers");
      }
      if ("throws" in answer) {
        throw buildError(answer.throws);
      }
      const script = answer.body;
      const pieces = script ? [...script.pieces] : [];
      const stream = script
        ? new ReadableStream<Uint8Array>({
            pull(controller) {
              const piece = pieces.shift();
              if (piece) {
                controller.enqueue(new Uint8Array(BODY.subarray(piece[0], piece[1])));
              } else if (script.fails) {
                controller.error(buildError(script.fails));
              } else {
                controller.close();
              }
            },
          })
        : null;
      return new Response(stream, { status: answer.status, statusText: answer.statusText, headers: answer.headers });
    }) as unknown as typeof fetch;

    const progress: unknown[] = [];
    let error: unknown = null;
    try {
      await download({
        url: LINK,
        destinationFile: file,
        onProgress: (p) => progress.push({ ...p }),
        ...(s.overwrite === undefined ? {} : { overwrite: s.overwrite }),
        ...(s.resume === undefined ? {} : { resume: s.resume }),
      });
    } catch (err) {
      const e = err as Error;
      error = { name: e.name, message: e.message.split(dir).join("<dir>") };
    }
    const after = fs.existsSync(file) ? fs.readFileSync(file) : null;
    cases.push({
      name: s.name,
      url: LINK,
      file: relative,
      before: s.before ?? null,
      ...(s.overwrite === undefined ? {} : { overwrite: s.overwrite }),
      ...(s.resume === undefined ? {} : { resume: s.resume }),
      answers: s.answers,
      unusedAnswers: answers.length,
      requests,
      error,
      progress,
      after:
        after === null
          ? null
          : {
              size: after.length,
              isBody: after.equals(BODY),
              isBodyStart: after.equals(BODY.subarray(0, after.length)),
            },
    });
  }
  fs.rmSync(scratch, { recursive: true, force: true });
  printGolden({ constants: [{ BODY_SIZE, HAVE }], scenarios: cases });
}

void main();
