/* eslint-disable */
// The render queue (src/dolphin/render_queue.ts): file names made safe, a job's progress from its
// Dolphin's status, and whole queues run against a Dolphin that follows a script (it renders, fails,
// closes, stalls, says nothing), with jobs cancelled and added on the way: every state the queue
// reports, in order, the requests it wrote and the files it left.
import { pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import type { RenderDolphin, RenderJob, RenderKey } from "../../../../../src/dolphin/render_queue";
import { renderProgress, RenderQueue, safeFileName } from "../../../../../src/dolphin/render_queue";
import type { RenderJobInfo, ReplayCommunication, ReplayPlaybackStatus } from "../../../../../src/dolphin/types";

const random = rng(7707);
const int = (from: number, to: number) => from + Math.floor(random() * (to - from + 1));
const chance = (p: number) => random() < p;

// Names.
const bits = ["a", "B", "7", " ", "  ", ".", "..", "/", "\\", ":", "*", "?", '"', "<", ">", "|", "\t", "\n", "\u0000", "\u001f", "\u007f", "\u00a0", "\u2003", "\u2028", "\ufeff", "é", "名", "😀", "-", "_", "(", ")", "&", "'"];
const names: string[] = [
  "",
  " ",
  "...",
  ". . .",
  "???",
  "  name...  ",
  '2026-10-20 1635 a/b (Mr. Game & Watch) vs c:d "e"',
  "x".repeat(300),
  "x".repeat(149) + ". y",
  "x".repeat(148) + "  . z",
  "x".repeat(149) + "😀",
  "x".repeat(148) + "😀😀",
  " " + "y".repeat(150) + "z",
  "CON",
  "a\r\nb",
  "tab\there",
  "a \u00a0\u2003 b",
];
for (let i = 0; i < 180; i++) {
  let name = "";
  for (let k = int(1, 24); k > 0; k--) {
    name += pick(random, bits);
  }
  names.push(chance(0.1) ? name.repeat(12) : name);
}
// (A name cut inside a pair of UTF-16 units is not text JSON can carry: its units instead.)
const safeNames = names.map((name) => {
  const safe = safeFileName(name);
  return (safe as unknown as { isWellFormed(): boolean }).isWellFormed()
    ? { name, safe }
    : { name, units: [...safe].flatMap((c) => (c.length === 2 ? [c.charCodeAt(0), c.charCodeAt(1)] : [c.charCodeAt(0)])) };
});

// Progress.
const double = (x: number) => {
  const b = Buffer.alloc(8);
  b.writeDoubleLE(x);
  return b.toString("hex");
};
const states = ["idle", "loading", "waiting", "seeking", "playing", "between", "ended", "close", "next", "error"] as const;
const progress: { status: ReplayPlaybackStatus | null; clips: number; value: number; bits: string }[] = [];
for (let i = 0; i < 400; i++) {
  const status: ReplayPlaybackStatus = {};
  const start = pick(random, [0, 20, 1000, 5000]);
  const end = start + pick(random, [0, 1, 60, 300, -50]);
  if (chance(0.9)) status.state = chance(0.7) ? pick(random, ["seeking", "playing"] as const) : pick(random, states);
  if (chance(0.7)) status.index = pick(random, [0, 0, 1, 2, 5, -1]);
  if (chance(0.5)) status.rendered = chance(0.7) ? Math.max(0, status.index ?? 0) : pick(random, [0, 1, 2, 3, 9]);
  if (chance(0.8)) status.frame = chance(0.4) ? pick(random, [-1, 0, start - 400, start - 10, start, start + 30, end, end + 100]) : int(start - 900, end + 100);
  if (chance(0.8)) status.clipStart = start;
  if (chance(0.7)) status.clipEnd = end;
  if (chance(0.7)) status.seekFrom = chance(0.5) ? pick(random, [-1, 0, start - 900, start, start + 50]) : int(start - 900, start);
  const clips = pick(random, [1, 2, 2, 3, 6, 0, -1]);
  const value = renderProgress(chance(0.03) ? null : status, clips);
  progress.push({ status: value === 0 && chance(0.02) ? null : status, clips, value, bits: double(value) });
}
for (const p of progress) {
  p.value = renderProgress(p.status, p.clips);
  p.bits = double(p.value);
}

// Queues.

/** What a render Dolphin does with every request (the queue's own test has the first). */
type Kind =
  | "ok"
  | "error"
  | "error-empty"
  | "no-file"
  | "empty-file"
  | "closes"
  | "stall"
  | "other-id"
  | "launch-fails"
  | "play-fails"
  | "status-null"
  | "read-fails"
  | "close-fails"
  | "odd";

type JobSpec = { name: string; music: boolean; playAnyway: boolean; resolution: 480 | 720 | 1080; wholeMatch?: boolean; pieces: [string | null, number][] };
type Action = { at: number; cancel?: number; add?: JobSpec[] };
type Scenario = { jobs: JobSpec[]; kinds: Kind[]; actions: Action[]; concat: "write" | "fail" };

class FakeDolphin implements RenderDolphin {
  open = false;
  closed = 0;
  polls = 0;
  requests: ReplayCommunication[] = [];
  private status: ReplayPlaybackStatus | null = null;
  private steps: ReplayPlaybackStatus[] = [];
  constructor(readonly key: RenderKey, readonly kind: Kind) {}
  async play(comm: ReplayCommunication) {
    if (this.kind === "play-fails") {
      throw new Error("could not write the request");
    }
    this.open = true;
    this.requests.push(comm);
    const id = comm.commandId;
    const n = comm.queue?.length ?? 0;
    this.steps = this.kind === "other-id" ? [{ commandId: "other", state: "playing", index: 0 }, { commandId: "other", state: "ended" }] : [];
    this.steps.push({ commandId: id, state: "loading" });
    if (this.kind === "stall") {
      return;
    }
    for (let i = 0; i < n; i++) {
      if (this.kind === "odd") {
        // Fields of other types, as a hand-made or damaged status file has them.
        const odd = (x: unknown) => x as number;
        this.steps.push({ commandId: id, state: "seeking", index: odd(String(i)), frame: odd("10"), seekFrom: odd(["0"]), clipStart: odd(" 20 "), rendered: odd([i]) });
        this.steps.push({ commandId: id, state: "playing", index: odd(i === 0 ? true : "x"), frame: odd([25]), clipStart: 20, clipEnd: odd("30"), rendered: odd(null) });
        this.steps.push({ commandId: id, state: "playing", index: odd({}), frame: 25, clipStart: odd(false), clipEnd: odd(""), rendered: odd(`${i}`) });
        continue;
      }
      this.steps.push({ commandId: id, state: "seeking", index: i, frame: 10, seekFrom: 0, clipStart: 20, rendered: i });
      this.steps.push({ commandId: id, state: "playing", index: i, frame: 25, clipStart: 20, clipEnd: 30, rendered: i });
    }
    if (this.kind === "error") {
      this.steps.push({ commandId: id, state: "error", error: "setup differs" });
    } else if (this.kind === "error-empty") {
      this.steps.push({ commandId: id, state: "error", error: "" });
    } else {
      this.steps.push({ commandId: id, state: "ended", rendered: n });
    }
  }
  async readStatus() {
    this.polls++;
    if (this.kind === "read-fails" && this.polls === 2) {
      throw new Error("status unreadable");
    }
    if (this.kind === "status-null" && this.polls <= 2) {
      return null;
    }
    if (this.kind === "closes" && this.polls === 3) {
      this.open = false;
    }
    const next = this.steps.shift();
    if (next) {
      if (next.state === "ended" && next.commandId !== "other" && this.kind !== "no-file") {
        fs.writeFileSync(this.requests[this.requests.length - 1].output!, this.kind === "empty-file" ? "" : "mp4");
      }
      this.status = next;
    }
    return this.status;
  }
  isOpen() {
    return this.open;
  }
  async close() {
    this.open = false;
    this.closed++;
    if (this.kind === "close-fails") {
      throw new Error("would not close");
    }
  }
}

const toJob = (spec: JobSpec): RenderJob => {
  let frame = 0;
  return {
    name: spec.name,
    music: spec.music,
    playAnyway: spec.playAnyway,
    resolution: spec.resolution,
    wholeMatch: spec.wholeMatch,
    pieces: spec.pieces.map(([release, n], p) => ({
      release,
      items: Array.from({ length: n }, () => ({ path: `C:/r/replay ${(p % 2) + 1}.brep`, startFrame: (frame += 100), endFrame: frame + 60 })),
    })),
  };
};

const finished = (j: RenderJobInfo) => ["done", "error", "cancelled"].includes(j.state);
const tick = () => new Promise<void>((resolve) => setImmediate(resolve));

async function run(sc: Scenario) {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "render-golden-"));
  const id = (s: string) => s.replace(/render-[0-9a-z]+-/g, "render-T-");
  const info = (j: RenderJobInfo) => ({ ...j, jobId: id(j.jobId), output: j.output && path.basename(j.output) });
  // An emitted state, short: the job's number, then what changes.
  const event = (j: RenderJobInfo) => [Number(j.jobId.split("-")[2]), j.state, j.progress, j.clip, j.output && path.basename(j.output), j.error ?? null];
  const dolphins: FakeDolphin[] = [];
  const events: unknown[] = [];
  const added: unknown[] = [];
  let launches = 0;
  let clock = 0;
  let idle!: () => void;
  const done = new Promise<void>((resolve) => (idle = resolve));
  const queue: RenderQueue = new RenderQueue({
    launch: async (key) => {
      const kind = sc.kinds[launches++] ?? "ok";
      if (kind === "launch-fails") {
        throw new Error("no Dolphin here");
      }
      const d = new FakeDolphin(key, kind);
      dolphins.push(d);
      return d;
    },
    folder: () => folder,
    emit: (job) => {
      events.push(event(job));
      const n = events.length;
      for (const a of sc.actions) {
        if (a.at === n && a.cancel != null) {
          void queue.cancel(queue.jobs()[a.cancel]?.jobId ?? "none");
        }
        if (a.at === n && a.add) {
          added.push(queue.add(a.add.map(toJob)).map(info));
        }
      }
      if (queue.jobs().every(finished)) {
        idle();
      }
    },
    now: () => (clock += 100_000),
    sleep: async () => undefined,
    concat: async (pieces, output) => {
      if (sc.concat === "fail") {
        throw new Error("the pieces differ");
      }
      fs.writeFileSync(output, `joined ${pieces.map((p) => path.basename(p)).join(", ")}`);
    },
  });
  added.push(queue.add(sc.jobs.map(toJob)).map(info));
  const busyAfterAdd = queue.busy;
  if (sc.jobs.length) {
    await done;
  }
  for (let i = 0; i < 20; i++) {
    await tick();
  }
  const result = {
    scenario: sc,
    added,
    busyAfterAdd,
    busy: queue.busy,
    events,
    jobs: queue.jobs().map(info),
    dolphins: dolphins.map((d) => ({
      key: d.key,
      kind: d.kind,
      open: d.open,
      closed: d.closed,
      requests: d.requests.map((r) => ({ ...r, commandId: id(r.commandId ?? ""), output: path.basename(r.output ?? "") })),
    })),
    files: fs.readdirSync(folder).sort().map((name) => `${name}: ${fs.readFileSync(path.join(folder, name), "latin1")}`),
  };
  fs.rmSync(folder, { recursive: true, force: true });
  return result;
}

const job = (name: string, music: boolean, ...pieces: [string | null, number][]): JobSpec => ({ name, music, playAnyway: false, resolution: 720, pieces });

const scenarios: Scenario[] = [
  // The queue's own tests.
  { jobs: [job("a vs b", true, [null, 1]), job("a vs b", true, [null, 1]), job("combo", false, [null, 2])], kinds: [], actions: [], concat: "write" },
  { jobs: [job("combo", true, [null, 2])], kinds: ["error"], actions: [], concat: "write" },
  { jobs: [job("one", true, [null, 1]), job("two", true, [null, 1])], kinds: [], actions: [{ at: 3, cancel: 1 }], concat: "write" },
  { jobs: [job("combo", true, ["v3.2.0", 2], [null, 1], ["v3.2.0", 1])], kinds: [], actions: [], concat: "write" },
  // Nothing, and jobs of nothing.
  { jobs: [], kinds: [], actions: [], concat: "write" },
  { jobs: [job("empty", true)], kinds: [], actions: [], concat: "write" },
  { jobs: [job("no clips", true, [null, 0])], kinds: [], actions: [], concat: "write" },
  { jobs: [job("???", false, ["v3.1.5", 1]), job("  a/b:c.  ", false, ["v3.1.5", 1]), { ...job("whole", false, ["v3.1.5", 1]), wholeMatch: true, playAnyway: true, resolution: 1080 }], kinds: [], actions: [], concat: "write" },
  // Joining fails; a piece fails.
  { jobs: [job("combo", true, ["v3.2.0", 2], [null, 1]), job("after", true, [null, 1])], kinds: [], actions: [], concat: "fail" },
  { jobs: [job("combo", true, ["v3.2.0", 2], [null, 1]), job("after", true, [null, 1])], kinds: ["ok", "error"], actions: [], concat: "write" },
];
// Each thing a Dolphin can do, first or second, with a job before and after it.
const kinds: Kind[] = ["error", "error-empty", "no-file", "empty-file", "closes", "stall", "other-id", "launch-fails", "play-fails", "status-null", "read-fails", "close-fails"];
for (const kind of kinds) {
  scenarios.push({ jobs: [job("first", true, [null, 2]), job("second", true, [null, 1])], kinds: [kind], actions: [], concat: "write" });
  scenarios.push({ jobs: [job("first", true, [null, 1]), job("second", false, ["v3.2.0", 2], [null, 2]), job("third", false, [null, 1])], kinds: ["ok", kind], actions: [], concat: "write" });
}
// Cancelled at every moment of a queue of three, and of a file in pieces; jobs added on the way.
for (let at = 1; at <= 16; at++) {
  for (const cancel of [0, 1]) {
    scenarios.push({ jobs: [job("one", true, [null, 2]), job("two", true, [null, 1]), job("three", false, [null, 1])], kinds: [], actions: [{ at, cancel }], concat: "write" });
  }
  scenarios.push({ jobs: [job("pieces", true, ["v3.2.0", 1], [null, 2], ["v3.2.1", 1])], kinds: [], actions: [{ at, cancel: 0 }], concat: "write" });
  scenarios.push({ jobs: [job("one", true, [null, 1])], kinds: [], actions: [{ at, add: [job("one", true, [null, 1]), job("later", false, [null, 1])] }], concat: "write" });
}
for (let i = 0; i < 60; i++) {
  const some = (n: number) => Array.from({ length: n }, () => {
    const pieces = Array.from({ length: pick(random, [1, 1, 1, 2, 3]) }, (): [string | null, number] => [pick(random, [null, null, "v3.2.0", "v3.2.1"]), int(1, 3)]);
    return { name: pick(random, ["a vs b", "a vs b", "combo", "x: y?", "..."]), music: chance(0.7), playAnyway: chance(0.2), resolution: pick(random, [480, 720, 720, 1080] as const), wholeMatch: chance(0.2) ? true : undefined, pieces };
  });
  const actions: Action[] = [];
  for (let k = int(0, 3); k > 0; k--) {
    actions.push(chance(0.7) ? { at: int(1, 30), cancel: int(0, 4) } : { at: int(1, 30), add: some(int(1, 2)) });
  }
  scenarios.push({
    jobs: some(int(1, 4)),
    kinds: Array.from({ length: int(0, 6) }, () => (chance(0.6) ? "ok" : pick(random, kinds))),
    actions,
    concat: chance(0.85) ? "write" : "fail",
  });
}

// A Dolphin whose statuses have fields of other types (after the random ones, so those stay as they were).
scenarios.push({ jobs: [job("odd", true, [null, 2]), job("odd 3", false, [null, 3])], kinds: ["odd"], actions: [], concat: "write" });
scenarios.push({ jobs: [job("first", true, [null, 1]), job("odd", false, ["v3.2.0", 2], [null, 1])], kinds: ["ok", "odd"], actions: [], concat: "write" });

// Progress from statuses whose numbers are of other types: what the arithmetic makes of them
// (NaN is written as "NaN": its bits are the machine's).
const oddRandom = rng(7708);
const oddValues: unknown[] = ["1", " 2 ", "", "abc", "0x1", "-1", "1e3", "Infinity", "-0", true, false, null, [], [1], [2, 3], [[1]], [null], ["7"], {}, 1.5];
const oddFields = ["index", "rendered", "frame", "clipStart", "clipEnd", "seekFrom"] as const;
const oddBase = (): Record<string, unknown> => ({ state: "seeking", index: 0, rendered: 0, frame: 600, clipStart: 1000, clipEnd: 1300, seekFrom: 100 });
const oddProgress: { status: unknown; clips: number; value: string }[] = [];
const valueOf = (x: number) => (Number.isNaN(x) ? "NaN" : double(x));
for (const field of oddFields) {
  for (const value of oddValues) {
    for (const state of ["seeking", "playing"]) {
      for (const clips of [1, 3]) {
        const status = { ...oddBase(), state, [field]: value };
        oddProgress.push({ status, clips, value: valueOf(renderProgress(status as ReplayPlaybackStatus, clips)) });
      }
    }
  }
}
for (let i = 0; i < 300; i++) {
  const status: Record<string, unknown> = {};
  if (oddRandom() < 0.9) status.state = pick(oddRandom, ["seeking", "playing", "playing", "ended", "error", 5]);
  for (const field of oddFields) {
    const r = oddRandom();
    if (r < 0.35) status[field] = pick(oddRandom, oddValues);
    else if (r < 0.75) status[field] = pick(oddRandom, [0, 1, 2, -1, 20, 100, 1000, 1300, 5000]);
  }
  const clips = pick(oddRandom, [1, 2, 3, 6]);
  oddProgress.push({ status, clips, value: valueOf(renderProgress(status as ReplayPlaybackStatus, clips)) });
}

async function main() {
  const runs: unknown[] = [];
  for (const sc of scenarios) {
    runs.push(await run(sc));
  }
  // (One line a case: the shared `emit` writes a line a value.)
  const list = (name: string, items: unknown[]) => `"${name}": [\n${items.map((item) => JSON.stringify(item)).join(",\n")}\n]`;
  process.stdout.write(`{\n${[list("names", safeNames), list("progress", progress), list("runs", runs), list("oddProgress", oddProgress)].join(",\n")}\n}\n`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
