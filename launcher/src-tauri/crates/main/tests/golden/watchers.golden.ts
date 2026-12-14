/**
 * Reference answers of main/gpu_driver_events.ts, main/drawing_info.ts and main/hang_watch.ts for
 * tests/watchers.rs.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/main/tests/golden/watchers.golden.ts > src-tauri/crates/main/tests/golden/watchers.json
 */
import { EventEmitter } from "events";

import { describeDisplays, describeDisplaySession, describeGpuStatus } from "../../../../../src/main/drawing_info";
import { driverEventLines, driverEventsQuery, kernelGpuEventLines } from "../../../../../src/main/gpu_driver_events";
import type { WatchedWindow } from "../../../../../src/main/hang_watch";
import { watchChildProcesses, watchMainLoop, watchWindow } from "../../../../../src/main/hang_watch";

// A fixed sequence of numbers (mulberry32).
function random(seed: number) {
  let a = seed;
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function eventCases() {
  const rand = random(41);
  const pick = <T>(list: T[]) => list[Math.floor(rand() * list.length)];
  const times = [
    "2026-11-26T13:25:11.8396241Z",
    "2026-11-26T13:24:39.6223384Z",
    "2026-01-01T00:00:00.000000000Z",
    "2026-06-30T23:59:59Z",
    "2026-11-26T13:25:11.5+02:00",
    "2026-03-29T00:59:59.9999999Z",
    "2026-03-29T01:00:00.0000000Z",
    "2026-10-25T00:30:00.0000000Z",
    "not a time",
    "",
    "2026-13-45T00:00:00Z",
    "2026-11-26",
  ];
  const sources = ["nvlddmkm", "amdkmdag", "Display", "igfx", "a &amp; b", "", "x&#39;y"];
  const ids = [
    "<EventID Qualifiers='0'>153</EventID>",
    "<EventID>4101</EventID>",
    "<EventID>x</EventID>",
    "",
    "<EventID\n>13</EventID>",
  ];
  const levels = ["<Level>2</Level>", "<Level>3</Level>", "", "<Level>x</Level>"];
  const datas = [
    "<Data>\\Device\\00000430</Data><Data>Error occurred on GPUID: 100</Data>",
    "<Data>nvlddmkm</Data><Data></Data>",
    "<Data Name='a'>one\r\n  two</Data><Data> </Data><Data Name=\"b\">three &lt;x&gt; &amp;amp; &#38;lt; &#128512; &#55357;&#56832; &#65; &#0065;&#x41;</Data>",
    "",
    "<Data/>",
    "<Database>no</Database><Data>yes &quot;q&quot; &apos;a&apos;</Data>",
  ];
  const rendered = [
    "<RenderingInfo Culture='en-US'><Level>Error</Level><Opcode>Info</Opcode></RenderingInfo>",
    "<RenderingInfo Culture='en-US'><Message>Display driver nvlddmkm stopped responding and has successfully recovered.</Message><Level>Warning</Level></RenderingInfo>",
    "<RenderingInfo><Message>  two\r\n\tlines\u00a0here &amp; there  </Message><Level></Level></RenderingInfo>",
    "<RenderingInfo><Message></Message><Level>Information</Level></RenderingInfo>",
    "<RenderingInfo><Message>   </Message></RenderingInfo>",
    "",
  ];
  const event = () =>
    `<Event${pick([
      " xmlns='http://schemas.microsoft.com/win/2004/08/events/event'",
      "",
      "\n",
    ])}><System><Provider Name='${pick(sources)}'/>` +
    `${pick(ids)}${pick(levels)}<TimeCreated SystemTime='${pick(times)}'/></System><EventData>${pick(
      datas,
    )}</EventData>${pick(rendered)}</Event>`;
  const texts = [
    "",
    "no events here",
    "<Events></Events>",
    "<Event></Event>",
    "<EventX>a</Event>",
    "<Event>one</Event><Event>two</Event>",
    "<Event><Event></Event></Event>",
  ];
  for (let i = 0; i < 150; i++) {
    let text = "";
    const n = 1 + Math.floor(rand() * 4);
    for (let k = 0; k < n; k++) {
      text += event() + pick(["", "\r\n", "\n", " "]);
    }
    texts.push(text);
  }
  const local: [number, number[]][] = [];
  for (const time of times) {
    const d = new Date(time);
    if (!Number.isNaN(d.getTime())) {
      local.push([
        d.getTime(),
        [d.getFullYear(), d.getMonth() + 1, d.getDate(), d.getHours(), d.getMinutes(), d.getSeconds()],
      ]);
    }
  }
  return { local, cases: texts.map((text) => [text, driverEventLines(text)]) };
}

function kernelCases() {
  const rand = random(43);
  const pick = <T>(list: T[]) => list[Math.floor(rand() * list.length)];
  const journal = [
    "2026-11-30T21:39:50+0200 kernel: amdgpu 0000:04:00.0: amdgpu: SMU is initialized successfully!",
    "2026-11-30T21:39:51+0200 kernel: usb 1-1.4: new full-speed USB device number 5 using xhci_hcd",
    "2026-11-30T21:40:01+0200 kernel: [drm] PSR support 0, DC PSR ver -1, sink PSR ver 0 DPCD caps 0x0 su_y_granularity 0",
    "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: ring gfx_0.0.0 timeout, signaled seq=1, emitted seq=3",
    "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: Process information: process dolphin pid 4321 thread dolphin:cs0 pid 4330",
    "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: GPU reset begin!",
    "2026-11-30T21:40:31+0200 kernel: [drm] VRAM is lost due to GPU reset!",
    "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu:  Process project-plus-do pid 4321 thread project-p:cs0 pid 4330",
    "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu:   in page starting at address 0x0000800102345000 from client 0x1b (UTCL2)",
    "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: GCVM_L2_PROTECTION_FAULT_STATUS:0x00301430",
    "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t RW: 0x0",
    "2026-12-04T00:39:54+02:00 kernel: NVRM: Xid (PCI:0000:01:00): 79, GPU has fallen off the bus.",
    "2026-12-04T00:39:54+02:00 kernel: i915 0000:00:02.0: [drm] GPU HANG: ecode 9:1:85dffffb, in dolphin-emu [4321]",
    "2026-12-04T00:39:54+02:00 kernel: xe 0000:00:02.0: [drm] Timedout job: seqno=4294967169",
  ];
  const drivers = [
    "amdgpu",
    "AMDGPU",
    "radeon",
    "i915",
    "xe",
    "xen",
    "axe",
    "nouveau",
    "NVRM",
    "nvrm",
    "drm",
    "drm_kms",
    "[drm]",
    "usb",
    "amdgpu\u017f",
    "aédrm",
    "xe-1",
    "_xe",
    "\u212anvrm",
  ];
  const events = [
    "timeout",
    "Timed Out",
    "reset",
    "preset",
    "fault",
    "default",
    "hang",
    "change",
    "guilty",
    "lost",
    "lostness",
    "is lost!",
    "Process information",
    "Process x pid 5",
    "Process  pid 5",
    "process\u00a0x pid 9",
    "Process x\u2028 pid 9",
    "process x pid none",
    "in page starting at address",
    "PROTECTION_FAULT_STATUS",
    "MORE_FAULTS:",
    "MORE_FAULTS :",
    "RW:",
    "BRW:",
    "recover",
    "error",
    "terror",
    "fail",
    "Xid",
    "Xids",
    "re\u017fet",
    "ok",
    "started",
    "\u212a",
  ];
  const lines = [...journal];
  for (let i = 0; i < 500; i++) {
    lines.push(
      `${pick(["t ", "", "  "])}${pick(drivers)}${pick([": ", " ", ":", ""])}${pick(events)}${pick([
        "",
        " ",
        "\t",
        "\r",
        " \u00a0",
        " x",
      ])}`,
    );
  }
  const texts = [
    journal.join("\n"),
    journal.join("\r\n") + "\r\n",
    "",
    "\n\n",
    Array.from({ length: 250 }, (_, i) => `t${i} kernel: amdgpu: GPU reset begin!`).join("\n"),
  ];
  for (let i = 0; i < 40; i++) {
    const chosen = [];
    for (let k = 0; k < 15; k++) {
      chosen.push(pick(lines));
    }
    texts.push(chosen.join(pick(["\n", "\r\n", "\n\n"])));
  }
  return texts.map((text) => [text, kernelGpuEventLines(text)]);
}

function drawingCases() {
  const rand = random(47);
  const pick = <T>(list: T[]) => list[Math.floor(rand() * list.length)];
  const features = [
    "2d_canvas",
    "canvas_oop_rasterization",
    "direct_rendering_display_compositor",
    "gpu_compositing",
    "multiple_raster_threads",
    "opengl",
    "rasterization",
    "raw_draw",
    "skia_graphite",
    "video_decode",
    "video_encode",
    "vulkan",
    "webgl",
    "webgl2",
    "webgpu",
    "webnn",
  ];
  const values = ["enabled", "enabled_on", "disabled_software", "disabled_off", "unavailable_off", "enabled_readback"];
  const statuses: unknown[] = [
    null,
    {},
    { rasterization: "enabled", gpu_compositing: "disabled_software" },
    { a: 1, b: true, c: null, d: [1, null, "x"], e: { f: 1 }, f: 1.5 },
  ];
  for (let i = 0; i < 30; i++) {
    const status: Record<string, string> = {};
    const shuffled = [...features].sort(() => rand() - 0.5);
    for (const feature of shuffled.slice(0, 1 + Math.floor(rand() * features.length))) {
      status[feature] = pick(values);
    }
    statuses.push(status);
  }
  const ascii = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789aAbBcCdDeEfFgGhHiIjJkKlLmMnNoOpPqQrRsStTuUvVwWxXyYzZ";
  // Every printable ASCII character as a name, then names made of a few of them.
  statuses.push(Object.fromEntries([...ascii].map((c) => [`x${c}`, 1])));
  statuses.push(Object.fromEntries([...ascii].map((c) => [c, 1])));
  for (let i = 0; i < 60; i++) {
    const status: Record<string, number> = {};
    for (let k = 0; k < 12; k++) {
      let key = "";
      const n = 1 + Math.floor(rand() * 4);
      for (let j = 0; j < n; j++) {
        key += pick([...(rand() < 0.7 ? "abcABC012_" : ascii)]);
      }
      status[key] = k;
    }
    statuses.push(status);
  }
  const gpu = statuses.map((status) => [status, describeGpuStatus(status as Record<string, unknown> | null)]);

  const names = [
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "ELECTRON_OZONE_PLATFORM_HINT",
  ];
  const session = [];
  for (let i = 0; i < 60; i++) {
    const env: Record<string, string> = {};
    for (const name of names) {
      const value = pick([undefined, undefined, "", "wayland", "x11", ":0", "KDE", "auto"]);
      if (value !== undefined) {
        env[name] = value;
      }
    }
    const switches: Record<string, string> = {
      "ozone-platform": pick(["", "wayland", "x11"]),
      "ozone-platform-hint": pick(["", "auto"]),
    };
    session.push({ env, switches, text: describeDisplaySession(env, (name) => switches[name] ?? "") });
  }

  const displays = [];
  const display = (id: number) => ({
    id,
    size: { width: pick([1920, 2560, 3840, 1280.5, 1707]), height: pick([1080, 1440, 2160, 720.25, 960]) },
    scaleFactor: pick([1, 1.25, 1.5, 2, 1.100000023841858, 0.5]),
    displayFrequency: pick([undefined, 0, 60, 59.94, 143.9, 144.5, 239.76, 0.4, 164.99999]),
  });
  for (let i = 0; i < 80; i++) {
    const list = Array.from({ length: Math.floor(rand() * 4) }, (_, k) => display(k + 1));
    const own = pick([null, null, undefined, ...list.map((d) => ({ ...d })), display(9), display(1)]);
    displays.push({ list, own: own ?? null, text: describeDisplays(list, own) });
  }
  return { gpu, session, displays };
}

type Step =
  | { op: "state"; visible: boolean; minimized: boolean; focused: boolean }
  | {
      op: "frame";
      kind: "none" | "resolve" | "empty" | "undefined" | "reject" | "never" | "slow";
      text?: string;
      afterMs?: number;
    }
  | { op: "unresponsive" }
  | { op: "responsive" }
  | { op: "gone"; reason: string; exitCode: number }
  | { op: "now"; add: number }
  | { op: "wait"; ms: number };

const WAIT_MS = 300;

async function hangCases() {
  const rand = random(53);
  const pick = <T>(list: T[]) => list[Math.floor(rand() * list.length)];
  const stacks = [
    "Error\n    at loop (app://launcher/renderer.js:1:200)\n    at x",
    "  \n one \r\n\t two\u00a0\n\u2028three\n\n four  \n",
    "single line",
    "x".repeat(3990) + "\n" + "y".repeat(40),
    "😀".repeat(1999) + "ab😀cd",
    " ",
  ];
  const scenarios: Step[][] = [];
  for (let i = 0; i < 40; i++) {
    const steps: Step[] = [];
    const n = 3 + Math.floor(rand() * 8);
    for (let k = 0; k < n; k++) {
      const r = rand();
      if (r < 0.1) {
        steps.push({ op: "state", visible: rand() < 0.5, minimized: rand() < 0.5, focused: rand() < 0.5 });
      } else if (r < 0.3) {
        const kind = pick([
          "none",
          "resolve",
          "resolve",
          "empty",
          "undefined",
          "reject",
          "never",
          "slow",
          "slow",
        ] as const);
        steps.push({ op: "frame", kind, text: pick(stacks), afterMs: pick([100, 700]) });
      } else if (r < 0.55) {
        steps.push({ op: "unresponsive" });
      } else if (r < 0.7) {
        steps.push({ op: "responsive" });
      } else if (r < 0.78) {
        steps.push({
          op: "gone",
          reason: pick(["crashed", "killed", "oom", "clean-exit"]),
          exitCode: pick([0, 1, -1073741819, 34]),
        });
      } else if (r < 0.9) {
        steps.push({ op: "now", add: pick([0, 50, 42_500, 999, 1234567, 149, 151]) });
      } else {
        steps.push({ op: "wait", ms: pick([500, 1000]) });
      }
    }
    steps.push({ op: "wait", ms: 1000 });
    scenarios.push(steps);
  }
  const flush = () => new Promise((resolve) => setImmediate(resolve));
  const run = async (steps: Step[]) => {
    const contents = new EventEmitter() as EventEmitter & { mainFrame: unknown };
    contents.mainFrame = null;
    const state = { visible: true, minimized: false, focused: true };
    const win = {
      webContents: contents,
      isVisible: () => state.visible,
      isMinimized: () => state.minimized,
      isFocused: () => state.focused,
    } as unknown as WatchedWindow;
    const lines: string[] = [];
    let now = 1000;
    watchWindow(
      win,
      (m) => lines.push(m),
      () => now,
      WAIT_MS,
    );
    for (const step of steps) {
      switch (step.op) {
        case "state":
          Object.assign(state, { visible: step.visible, minimized: step.minimized, focused: step.focused });
          break;
        case "frame": {
          const { kind, text, afterMs } = step;
          contents.mainFrame =
            kind === "none"
              ? null
              : {
                  collectJavaScriptCallStack: () =>
                    kind === "resolve"
                      ? Promise.resolve(text)
                      : kind === "empty"
                      ? Promise.resolve("")
                      : kind === "undefined"
                      ? Promise.resolve(undefined)
                      : kind === "reject"
                      ? Promise.reject(new Error("no"))
                      : kind === "never"
                      ? new Promise(() => undefined)
                      : new Promise((resolve) => setTimeout(() => resolve(text), afterMs)),
                };
          break;
        }
        case "unresponsive":
        case "responsive":
          contents.emit(step.op);
          break;
        case "gone":
          contents.emit("render-process-gone", {}, { reason: step.reason, exitCode: step.exitCode });
          break;
        case "now":
          now += step.add;
          break;
        case "wait":
          await new Promise((resolve) => setTimeout(resolve, step.ms));
          break;
      }
      await flush();
    }
    return { steps, lines };
  };
  const window = await Promise.all(scenarios.map(run));

  const gone = [];
  for (let i = 0; i < 40; i++) {
    const details = {
      type: pick(["GPU", "Utility", "Zygote", undefined]),
      name: pick([undefined, undefined, "", "Network Service", "Audio Service"]),
      reason: pick(["crashed", "clean-exit", "killed", "oom", "launch-failed", "abnormal-exit"]),
      exitCode: pick([0, 1, 34, -1073741819, 3221225477]),
    };
    const lines: string[] = [];
    const app = new EventEmitter();
    watchChildProcesses(app, (m) => lines.push(m));
    app.emit("child-process-gone", {}, details);
    gone.push({ details, lines });
  }

  const loops = [];
  // (The watch's own timer does not keep the process running.)
  const keepRunning = setInterval(() => undefined, 1000);
  for (let i = 0; i < 30; i++) {
    const everyMs = 5;
    const logOverMs = pick([3000, 100, 0]);
    const times = [pick([0, 1000])];
    for (let k = 0; k < 8; k++) {
      times.push(
        times[times.length - 1] + everyMs + pick([0, 0, 1, 99, 100, 101, 1500, 2999, 3000, 3001, 7000, 123456, -50]),
      );
    }
    const lines: string[] = [];
    let at = 0;
    await new Promise<void>((resolve) => {
      const stop = watchMainLoop((m) => lines.push(m), {
        everyMs,
        logOverMs,
        now: () => {
          const value = times[at++];
          if (at === times.length) {
            setImmediate(() => {
              stop();
              resolve();
            });
          }
          return value;
        },
      });
    });
    loops.push({ everyMs, logOverMs, times, lines });
  }
  clearInterval(keepRunning);
  return { waitMs: WAIT_MS, window, gone, loops };
}

async function main() {
  const result = {
    events: eventCases(),
    kernel: kernelCases(),
    query: driverEventsQuery(),
    drawing: drawingCases(),
    hang: await hangCases(),
  };
  process.stdout.write(JSON.stringify(result, null, 1));
}

void main();
