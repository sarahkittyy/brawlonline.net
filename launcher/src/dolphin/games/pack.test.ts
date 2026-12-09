import http from "http";
import type { AddressInfo } from "net";
import { afterEach, describe, expect, it } from "vitest";

import { httpRangeFetch } from "./pack";

const FILE = Buffer.from(Array.from({ length: 64 * 1024 }, (_, i) => (i * 7) & 0xff));

/** A server of FILE by byte ranges; `hang(n)` says how its n-th request (from 0) goes silent. */
async function serve(hang: (n: number) => "headers" | "body" | null): Promise<{ url: string; requests: () => number }> {
  let count = 0;
  const server = http.createServer((req, res) => {
    const how = hang(count++);
    if (how === "headers") {
      return; // nothing at all, the connection left open
    }
    const [first, last] = /bytes=(\d+)-(\d+)/
      .exec(req.headers.range ?? "")!
      .slice(1)
      .map(Number);
    const data = FILE.subarray(first, last + 1);
    res.writeHead(206, {
      "Content-Length": data.length,
      "Content-Range": `bytes ${first}-${last}/${FILE.length}`,
    });
    if (how === "body") {
      res.write(data.subarray(0, 1000)); // then nothing, the connection left open
      return;
    }
    res.end(data);
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  servers.push(server);
  return {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/card.pack.000`,
    requests: () => count,
  };
}

const servers: http.Server[] = [];
afterEach(() => {
  for (const server of servers.splice(0)) {
    server.closeAllConnections();
    server.close();
  }
});

// Real sockets on 127.0.0.1: a loaded PC can take seconds to answer one.
describe("httpRangeFetch", { timeout: 15_000 }, () => {
  it("asks again when the answer stops on the way (a connection that died under it)", async () => {
    const { url, requests } = await serve((n) => (n === 0 ? "body" : null));
    const data = await httpRangeFetch(fetch, undefined, 200)(url, 100, 40_099);
    expect(data.equals(FILE.subarray(100, 40_100))).toBe(true);
    expect(requests()).toBe(2);
  });

  it("asks again when no answer comes", async () => {
    const { url, requests } = await serve((n) => (n === 0 ? "headers" : null));
    const data = await httpRangeFetch(fetch, undefined, 200)(url, 0, 999);
    expect(data.equals(FILE.subarray(0, 1000))).toBe(true);
    expect(requests()).toBe(2);
  });

  it("keeps an answer that is slow but coming", async () => {
    const server = http.createServer((req, res) => {
      res.writeHead(206, { "Content-Length": 4000 });
      let sent = 0;
      const tick = setInterval(() => {
        res.write(FILE.subarray(sent, sent + 1000));
        sent += 1000;
        if (sent >= 4000) {
          clearInterval(tick);
          res.end();
        }
      }, 120);
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    servers.push(server);
    const url = `http://127.0.0.1:${(server.address() as AddressInfo).port}/x`;
    // 480 ms in all, never 200 ms without a byte.
    const data = await httpRangeFetch(fetch, undefined, 200)(url, 0, 3999);
    expect(data.equals(FILE.subarray(0, 4000))).toBe(true);
  });

  it("stops at once on a cancel, a stalled request too", async () => {
    const { url } = await serve(() => "body");
    const abort = new AbortController();
    const run = httpRangeFetch(fetch, undefined, 60_000)(url, 0, 9999, abort.signal);
    setTimeout(() => abort.abort(new Error("cancelled")), 100);
    await expect(run).rejects.toThrow("cancelled");
  });
});
