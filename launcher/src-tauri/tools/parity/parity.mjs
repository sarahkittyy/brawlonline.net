// Compares the Tauri launcher with the Electron launcher, both running (see ../../PORTING.md).
//
//   node parity.mjs probe <probe.js>...     the same script in both pages, the answers compared
//   node parity.mjs shot <name> [w h]       a screenshot of each page, how many pixels differ (and by
//                                           more than 8 of 255), and <name>-diff.png showing where
//   node parity.mjs eval <tauri|electron> "<expression>"
//   node parity.mjs console <tauri|electron> [seconds]
//
// Ports: PARITY_TAURI_PORT (9333) and PARITY_ELECTRON_PORT (9334). Screenshots go to PARITY_OUT
// (default: the folder this is run from). PARITY_SCRATCH: the probes' scratch folder's name, in
// place of `switch22b`.
//
// A probe is a file holding one JavaScript expression (usually an async function called at once)
// whose value is JSON. Keys named in its `__ignore` array are left out of the comparison, for what
// cannot be the same in two processes (a time, a pid).
import fs from "node:fs";
import path from "node:path";

import { connect } from "./cdp.mjs";

const ports = {
  tauri: Number(process.env.PARITY_TAURI_PORT || 9333),
  electron: Number(process.env.PARITY_ELECTRON_PORT || 9334),
};
const outDir = process.env.PARITY_OUT || process.cwd();
const [command, ...args] = process.argv.slice(2);

function differences(a, b, at, ignore, out) {
  if (ignore.has(at)) {
    return;
  }
  const kind = (v) => (v === null ? "null" : Array.isArray(v) ? "array" : typeof v);
  if (kind(a) !== kind(b)) {
    out.push(`${at || "(value)"}: electron ${JSON.stringify(a)} | tauri ${JSON.stringify(b)}`);
    return;
  }
  if (kind(a) === "array") {
    if (a.length !== b.length) {
      out.push(`${at}: electron has ${a.length} items | tauri has ${b.length}`);
    }
    for (let i = 0; i < Math.min(a.length, b.length); i++) {
      differences(a[i], b[i], `${at}[${i}]`, ignore, out);
    }
    return;
  }
  if (kind(a) === "object") {
    const ka = Object.keys(a).filter((k) => !ignore.has(at ? `${at}.${k}` : k));
    const kb = Object.keys(b).filter((k) => !ignore.has(at ? `${at}.${k}` : k));
    // The order of an object's keys counts: the page lists things in it.
    if (ka.join("\n") !== kb.join("\n")) {
      out.push(`${at || "(value)"} keys: electron [${ka.join(", ")}] | tauri [${kb.join(", ")}]`);
    }
    for (const k of ka) {
      if (k in b) {
        differences(a[k], b[k], at ? `${at}.${k}` : k, ignore, out);
      }
    }
    return;
  }
  if (a !== b) {
    out.push(`${at || "(value)"}: electron ${JSON.stringify(a)} | tauri ${JSON.stringify(b)}`);
  }
}

async function evaluateJson(page, expression) {
  // Stringified in the page: `undefined` fields and key order survive only that way.
  const text = await page.evaluate(
    `Promise.resolve(${expression}).then(v => JSON.stringify(v, (k, x) => x === undefined ? "__undefined__" : x))`,
  );
  return text === undefined ? undefined : JSON.parse(text);
}

async function probe(files) {
  const [electron, tauri] = await Promise.all([connect(ports.electron), connect(ports.tauri)]);
  let failed = 0;
  for (const file of files) {
    // The probes name their scratch folder `switch22b` (package 22b's); PARITY_SCRATCH puts another
    // folder of E:\brawl-online-testing\tauri-launcher in its place.
    const scratch = process.env.PARITY_SCRATCH;
    const text = fs.readFileSync(file, "utf8");
    const expression = scratch ? text.replaceAll("switch22b", scratch) : text;
    const results = [];
    // One after the other: a probe may use the same server or files in both.
    for (const page of [electron, tauri]) {
      try {
        results.push(await evaluateJson(page, expression));
      } catch (err) {
        results.push({ __threw: String(err.message ?? err) });
      }
    }
    const [a, b] = results;
    const ignore = new Set(["__ignore", ...((a && a.__ignore) || [])]);
    const out = [];
    differences(a, b, "", ignore, out);
    if (out.length === 0) {
      console.log(`same      ${path.basename(file)}`);
    } else {
      failed++;
      console.log(`DIFFERENT ${path.basename(file)}`);
      for (const line of out.slice(0, 60)) {
        console.log(`   ${line}`);
      }
      if (out.length > 60) {
        console.log(`   ... and ${out.length - 60} more`);
      }
    }
  }
  electron.close();
  tauri.close();
  process.exitCode = failed ? 1 : 0;
}

async function shot(name, width = 1264, height = 711) {
  const [electron, tauri] = await Promise.all([connect(ports.electron), connect(ports.tauri)]);
  const files = {};
  for (const [shell, page] of [
    ["electron", electron],
    ["tauri", tauri],
  ]) {
    files[shell] = path.join(outDir, `${name}-${shell}.png`);
    fs.writeFileSync(files[shell], await page.screenshot(Number(width), Number(height)));
  }
  // The pages' own engine decodes and compares the two pictures: nothing to install.
  const a = fs.readFileSync(files.electron).toString("base64");
  const b = fs.readFileSync(files.tauri).toString("base64");
  const result = await electron.evaluate(`(async () => {
    const load = async (b64) => {
      const image = await createImageBitmap(await (await fetch("data:image/png;base64," + b64)).blob());
      const canvas = new OffscreenCanvas(image.width, image.height);
      const context = canvas.getContext("2d");
      context.drawImage(image, 0, 0);
      return context.getImageData(0, 0, image.width, image.height);
    };
    const [a, b] = await Promise.all([load(${JSON.stringify(a)}), load(${JSON.stringify(b)})]);
    if (a.width !== b.width || a.height !== b.height) {
      return { sizes: [a.width, a.height, b.width, b.height] };
    }
    let different = 0, worst = 0, over8 = 0, top = a.height, left = a.width, bottom = -1, right = -1;
    // The diff picture: Electron's page in grey, a differing pixel red (brighter the more it differs).
    const diff = new ImageData(a.width, a.height);
    for (let i = 0; i < a.data.length; i += 4) {
      const d = Math.max(Math.abs(a.data[i] - b.data[i]), Math.abs(a.data[i + 1] - b.data[i + 1]), Math.abs(a.data[i + 2] - b.data[i + 2]));
      const grey = (a.data[i] + a.data[i + 1] + a.data[i + 2]) / 12;
      diff.data[i] = d > 0 ? 128 + Math.min(127, d * 8) : grey;
      diff.data[i + 1] = d > 0 ? 0 : grey;
      diff.data[i + 2] = d > 0 ? 0 : grey;
      diff.data[i + 3] = 255;
      if (d > 0) {
        different++;
        worst = Math.max(worst, d);
        if (d > 8) over8++;
        const x = (i / 4) % a.width, y = Math.floor(i / 4 / a.width);
        top = Math.min(top, y); bottom = Math.max(bottom, y); left = Math.min(left, x); right = Math.max(right, x);
      }
    }
    const canvas = new OffscreenCanvas(a.width, a.height);
    canvas.getContext("2d").putImageData(diff, 0, 0);
    const bytes = new Uint8Array(await (await canvas.convertToBlob({ type: "image/png" })).arrayBuffer());
    let png = "";
    for (let i = 0; i < bytes.length; i += 0x8000) png += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return { pixels: a.width * a.height, different, worst, over8, box: different ? [left, top, right, bottom] : null, png: btoa(png) };
  })()`);
  if (result.png) {
    files.diff = path.join(outDir, `${name}-diff.png`);
    fs.writeFileSync(files.diff, Buffer.from(result.png, "base64"));
    delete result.png;
  }
  console.log(JSON.stringify({ name, ...result, files }, null, 1));
  electron.close();
  tauri.close();
  process.exitCode = result.different === 0 ? 0 : 1;
}

if (command === "probe") {
  await probe(args);
} else if (command === "shot") {
  await shot(...args);
} else if (command === "eval") {
  const page = await connect(ports[args[0]]);
  console.log(JSON.stringify(await evaluateJson(page, args[1]), null, 1));
  page.close();
} else if (command === "console") {
  const page = await connect(ports[args[0]]);
  await page.send("Runtime.enable");
  await page.send("Log.enable");
  await new Promise((r) => setTimeout(r, Number(args[1] || 3) * 1000));
  for (const e of page.events) {
    if (e.method === "Runtime.consoleAPICalled") {
      console.log(e.params.type, e.params.args.map((a) => a.value ?? a.description ?? a.type).join(" "));
    } else if (e.method === "Runtime.exceptionThrown") {
      console.log("EXCEPTION", e.params.exceptionDetails.exception?.description ?? e.params.exceptionDetails.text);
    } else if (e.method === "Log.entryAdded") {
      console.log("LOG", e.params.entry.level, e.params.entry.text, e.params.entry.url ?? "");
    }
  }
  page.close();
} else {
  console.log("node parity.mjs probe <probe.js>... | shot <name> [w h] | eval <tauri|electron> <expr> | console <tauri|electron> [s]");
}
