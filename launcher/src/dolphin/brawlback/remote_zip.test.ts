import { randomBytes } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";
import { pathToFileURL } from "url";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import zlib from "zlib";

import { withLocalFiles } from "./local_fetch";
import { downloadBytes, extractLargeEntry, extractRemoteEntries, openRemoteZip } from "./remote_zip";
import type { ZipSource } from "./testing";
import { makeZip } from "./testing";

describe("reading files out of a zip on a server", () => {
  let dir: string;
  let url: string;
  let requests: string[];
  let fetchFn: typeof fetch;
  // Sizes chosen so the big file in the middle is far more than the gap entries are joined over.
  const files: ZipSource[] = [
    { name: "Top/Dolphin/Dolphin.exe", data: randomBytes(300_000) },
    { name: "Top/Dolphin/Sys/a.txt", data: Buffer.from("aaaa".repeat(5000)) },
    { name: "Top/Dolphin/Dolphin.pdb", data: randomBytes(3_000_000), store: true },
    { name: "Top/Dolphin/User/Launcher/x.dol", data: randomBytes(40_000), store: true },
    { name: "Top/Dolphin/empty.txt", data: Buffer.alloc(0), store: true },
    { name: "Top/GameConfigs/project-plus/game.json", data: Buffer.from('{"key":"project-plus"}') },
  ];

  beforeEach(async () => {
    dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "brawlback-zip-"));
    const zipFile = path.join(dir, "release.zip");
    await fs.promises.writeFile(zipFile, makeZip(files));
    url = pathToFileURL(zipFile).toString();
    requests = [];
    const local = withLocalFiles(fetch);
    fetchFn = ((input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
      requests.push(new Headers(init?.headers).get("range") ?? "");
      return local(input, init);
    }) as typeof fetch;
  });

  afterEach(async () => {
    await fs.promises.rm(dir, { recursive: true, force: true });
  });

  const wanted = (zip: Awaited<ReturnType<typeof openRemoteZip>>) =>
    zip.entries
      .filter((entry) => !entry.name.endsWith(".pdb"))
      .map((entry) => ({ entry, file: path.join(dir, "out", ...entry.name.split("/").slice(1)) }));

  it("lists the archive from its end alone", async () => {
    const zip = await openRemoteZip(url, { fetch: fetchFn });
    expect(zip.entries.map((entry) => entry.name)).toEqual(files.map((file) => file.name));
    expect(zip.entries[2]).toMatchObject({ method: 0, size: 3_000_000, compressedSize: 3_000_000 });
    // Its length from the first byte, then its end by offsets: never "the last N bytes", which
    // GitHub's release downloads refuse (HTTP 501 "Unsupported client range"; the server here does too).
    expect(requests).toHaveLength(2);
    expect(requests[0]).toBe("bytes=0-0");
    expect(requests[1]).toMatch(/^bytes=\d+-\d+$/);
    expect((await fetchFn(url, { headers: { Range: "bytes=-22" } })).status).toBe(501);
  });

  it("downloads the wanted entries only, whole and in few requests", async () => {
    const zip = await openRemoteZip(url, { fetch: fetchFn });
    const items = wanted(zip);
    requests = [];
    const progress: number[] = [];
    await extractRemoteEntries(zip, items, { fetch: fetchFn, onProgress: (current) => progress.push(current) });
    for (const file of files.filter((source) => !source.name.endsWith(".pdb"))) {
      const got = await fs.promises.readFile(path.join(dir, "out", ...file.name.split("/").slice(1)));
      expect(got.equals(file.data)).toBe(true);
    }
    expect(fs.existsSync(path.join(dir, "out", "Dolphin", "Dolphin.pdb"))).toBe(false);
    // One request up to the skipped 3 MB file, one after it.
    expect(requests).toHaveLength(2);
    expect(progress[progress.length - 1]).toBe(downloadBytes(items));
    const fetched = requests
      .map((range) => /^bytes=(\d+)-(\d+)$/.exec(range)!)
      .reduce((sum, match) => sum + Number(match[2]) - Number(match[1]) + 1, 0);
    expect(fetched).toBeLessThan(1_000_000);
  });

  it("keeps what is already there and whole, and fetches again what is not", async () => {
    const zip = await openRemoteZip(url, { fetch: fetchFn });
    const items = wanted(zip);
    await extractRemoteEntries(zip, items, { fetch: fetchFn });
    const damaged = path.join(dir, "out", "Dolphin", "Sys", "a.txt");
    await fs.promises.writeFile(damaged, "bbbb".repeat(5000));
    requests = [];
    await extractRemoteEntries(zip, items, { fetch: fetchFn });
    expect(requests).toHaveLength(1);
    expect(await fs.promises.readFile(damaged, "utf8")).toBe("aaaa".repeat(5000));
    requests = [];
    await extractRemoteEntries(zip, items, { fetch: fetchFn });
    expect(requests).toHaveLength(0);
  });

  it("refuses an entry whose data is not what the archive's list says", async () => {
    const broken = makeZip(files);
    // One byte of the first entry's packed data.
    broken[30 + files[0].name.length + 6 + 100] ^= 0xff;
    const zipFile = path.join(dir, "broken.zip");
    await fs.promises.writeFile(zipFile, broken);
    const zip = await openRemoteZip(pathToFileURL(zipFile).toString(), { fetch: fetchFn });
    await expect(extractRemoteEntries(zip, wanted(zip).slice(0, 1), { fetch: fetchFn })).rejects.toThrow();
    expect(fs.existsSync(path.join(dir, "out", "Dolphin", "Dolphin.exe"))).toBe(false);
    expect(fs.existsSync(path.join(dir, "out", "Dolphin", "Dolphin.exe.part"))).toBe(false);
  });

  it("stops when cancelled", async () => {
    const zip = await openRemoteZip(url, { fetch: fetchFn });
    const abort = new AbortController();
    abort.abort();
    await expect(extractRemoteEntries(zip, wanted(zip), { fetch: fetchFn, signal: abort.signal })).rejects.toThrow();
  });

  it("gets one large entry in two steps, continuing a download that broke off", async () => {
    const zip = await openRemoteZip(url, { fetch: fetchFn });
    const entry = zip.entries[0];
    const out = path.join(dir, "big.bin");
    const packed = path.join(dir, "big.bin.packed");
    // What an earlier, interrupted download left: the first 1000 packed bytes.
    const whole = zlib.deflateRawSync(files[0].data);
    await fs.promises.writeFile(packed, whole.subarray(0, 1000));
    requests = [];
    const phases = new Set<string>();
    await extractLargeEntry(zip, entry, out, packed, {
      fetch: fetchFn,
      onProgress: (phase) => phases.add(phase),
    });
    expect((await fs.promises.readFile(out)).equals(files[0].data)).toBe(true);
    expect(fs.existsSync(packed)).toBe(false);
    expect([...phases]).toEqual(["download", "unpack"]);
    // The local header, then the packed data from byte 1000 on.
    const data = /^bytes=(\d+)-(\d+)$/.exec(requests[1])!;
    expect(Number(data[2]) - Number(data[1]) + 1).toBe(entry.compressedSize - 1000);
  });

  it("drops packed bytes that do not unpack", async () => {
    const zip = await openRemoteZip(url, { fetch: fetchFn });
    const entry = zip.entries[0];
    const packed = path.join(dir, "big.bin.packed");
    await fs.promises.writeFile(packed, randomBytes(entry.compressedSize));
    await expect(
      extractLargeEntry(zip, entry, path.join(dir, "big.bin"), packed, { fetch: fetchFn }),
    ).rejects.toThrow();
    expect(fs.existsSync(packed)).toBe(false);
    expect(fs.existsSync(path.join(dir, "big.bin"))).toBe(false);
  });
});
