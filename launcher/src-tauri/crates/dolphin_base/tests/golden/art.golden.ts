/* eslint-disable */
// A search game's picture kept as a file (src/dolphin/search_game_art.ts): the file's name, the
// size the picture is scaled to, the older pictures removed. Electron's picture and download are
// stand-ins here (a "picture" is the text of its size; its "PNG" says what was asked of it), as
// they are in the Rust test.
import { electronStub, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";
import { pathToFileURL } from "url";

import { keepSearchGameArt } from "../../../../../src/dolphin/search_game_art";

const random = rng(2112);
const int = (from: number, to: number) => from + Math.floor(random() * (to - from + 1));

type Picture = { w: number; h: number; tag: string } | "empty";
type Fake = { isEmpty(): boolean; getSize(): { width: number; height: number }; resize(o: { width: number; height: number; quality: string }): Fake; toPNG(): Buffer };
const fake = (w: number, h: number, tag: string, how: string): Fake => ({
  isEmpty: () => false,
  getSize: () => ({ width: w, height: h }),
  resize: (o) => fake(o.width, o.height, tag, o.quality),
  toPNG: () => Buffer.from(`PNG ${w}x${h} ${how} ${tag}`),
});
const responses = new Map<string, { ok: boolean; status: number; body: string } | { throws: string }>();
electronStub.nativeImage = {
  createFromBuffer: (bytes: Buffer): Fake | { isEmpty(): boolean } => {
    const text = bytes.toString("utf8");
    if (!text.startsWith("{")) {
      return { isEmpty: () => true };
    }
    const p = JSON.parse(text) as { w: number; h: number; tag: string };
    return fake(p.w, p.h, p.tag, "as it is");
  },
};
electronStub.net = {
  fetch: async (url: string) => {
    const r = responses.get(url)!;
    if ("throws" in r) {
      throw new Error(r.throws);
    }
    return { ok: r.ok, status: r.status, arrayBuffer: async () => new Uint8Array(Buffer.from(r.body)).buffer };
  },
};

const hex = (n: number) => Array.from({ length: n }, () => pick(random, [..."0123456789abcdef"])).join("");
const ids = ["pplus", "p+", "combo mode", "a.b_c-d", "名前", "😀x", "", "../x", "x-y", "REX", "a\nb"];
const sizes: [number, number][] = [[960, 480], [1920, 1080], [961, 480], [960, 481], [3840, 2160], [100, 50], [1, 1], [5000, 3], [3, 5000], [1280, 720], [1000, 1000], [1919, 959]];

async function main() {
  const cases: unknown[] = [];
  for (let i = 0; i < 90; i++) {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "art-golden-"));
    const dir = path.join(root, "art");
    const id = pick(random, ids);
    const name = id.replace(/[^A-Za-z0-9._-]/g, "_");
    // What is in the folder already: older pictures of this game and of others, and near misses.
    const before: string[] = [];
    if (i % 9 !== 0) {
      fs.mkdirSync(dir);
      for (let k = int(0, 6); k > 0; k--) {
        before.push(
          pick(random, [
            `${name}-${hex(12)}.png`,
            `${name}-${hex(12)}.png`,
            `other-${hex(12)}.png`,
            `${name}-${hex(11)}.png`,
            `${name}-${hex(12).toUpperCase()}.png`,
            `${name}-${hex(12)}.png.tmp`,
            `${name}-x-${hex(12)}.png`,
            `${name}${hex(12)}.png`,
            `x${name}-${hex(12)}.png`,
            `${name}-${hex(12)}.PNG`,
          ]),
        );
      }
      before.forEach((f) => fs.writeFileSync(path.join(dir, f), "old"));
      if (i % 7 === 0) {
        before.push(`${name}-${hex(12)}.png/`);
        fs.mkdirSync(path.join(dir, before[before.length - 1]));
      }
    }
    const calls: unknown[] = [];
    for (let k = int(1, 3); k > 0; k--) {
      const [w, h] = pick(random, sizes);
      const picture: Picture = random() < 0.1 ? "empty" : { w, h, tag: pick(random, ["a", "a", "b"]) };
      const body = picture === "empty" ? "not a picture" : JSON.stringify(picture);
      const from = pick(random, ["http", "http", "file", "file", "404", "down", "missing file"]);
      let url = `https://art.example/${i}/${k}.jpg`;
      let fileName: string | null = null;
      if (from === "file" || from === "missing file") {
        fileName = pick(random, ["pic.jpg", "pic 1%.jpg", "Bild ä.webp", "a#b.png"]);
        if (from === "file") {
          fs.writeFileSync(path.join(root, fileName), body);
        }
        url = pathToFileURL(path.join(root, from === "file" ? fileName : `no ${fileName}`)).href;
      } else {
        responses.set(url, from === "http" ? { ok: true, status: 200, body } : from === "404" ? { ok: false, status: 404, body: "gone" } : { throws: "net::ERR_INTERNET_DISCONNECTED" });
      }
      let result: unknown;
      try {
        const file = await keepSearchGameArt(url, dir, id);
        result = { file: file && path.basename(file), inDir: file != null && path.dirname(file) === dir };
      } catch (err) {
        // (A file's error is Node's text there and Rust's here, and names this machine's folders: only that it failed.)
        const message = (err as Error).message;
        result = { error: /^(HTTP |net::)/.test(message) ? message : "io" };
      }
      const files = fs.existsSync(dir)
        ? fs.readdirSync(dir).sort().map((f) => (fs.statSync(path.join(dir, f)).isDirectory() ? `${f}/` : `${f}: ${fs.readFileSync(path.join(dir, f), "utf8")}`))
        : null;
      calls.push({ from, fileName, body, response: fileName ? null : responses.get(url), result, files });
    }
    cases.push({ id, before, made: i % 9 !== 0, calls });
    fs.rmSync(root, { recursive: true, force: true });
  }
  process.stdout.write(`{\n"cases": [\n${cases.map((c) => JSON.stringify(c)).join(",\n")}\n]\n}\n`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
