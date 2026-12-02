// Tests and staging read Brawlback's and Project+'s release zips from this computer instead of
// GitHub: a `fetch` that answers `file:` addresses, byte ranges included, as a web server would.

import fs from "fs";
import { Readable } from "stream";
import { fileURLToPath } from "url";

/** `inner` for everything but `file:` addresses. */
export function withLocalFiles(inner: typeof fetch): typeof fetch {
  return (async (input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
    const address = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
    if (!address.startsWith("file:")) {
      return inner(input, init);
    }
    const file = fileURLToPath(address);
    const { size } = await fs.promises.stat(file);
    const headers = new Headers(init?.headers);
    const range = /^bytes=(\d*)-(\d*)$/.exec(headers.get("range") ?? "");
    if (!range) {
      return new Response(Readable.toWeb(fs.createReadStream(file)) as ReadableStream, {
        status: 200,
        headers: { "content-length": String(size) },
      });
    }
    if (range[1] === "") {
      // "The last N bytes": refused, as GitHub's release downloads refuse it.
      return new Response("Unsupported client range", { status: 501 });
    }
    const start = Number(range[1]);
    const end = range[2] === "" ? size - 1 : Math.min(size - 1, Number(range[2]));
    if (start >= size || start > end) {
      return new Response(null, { status: 416, headers: { "content-range": `bytes */${size}` } });
    }
    const stream = fs.createReadStream(file, { start, end });
    init?.signal?.addEventListener("abort", () => stream.destroy(), { once: true });
    return new Response(Readable.toWeb(stream) as ReadableStream, {
      status: 206,
      headers: { "content-range": `bytes ${start}-${end}/${size}`, "content-length": String(end - start + 1) },
    });
  }) as typeof fetch;
}
