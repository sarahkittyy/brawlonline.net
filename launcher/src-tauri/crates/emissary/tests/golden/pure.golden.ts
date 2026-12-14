/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any */
/**
 * emissary.ts' functions of plain values over many inputs: parseRelease (every field of a GitHub
 * release made wrong in turn, on every platform), releaseFromManifest, parseManifest, compareTags
 * and parseExtractProgress. A thrown error is `{ error: <message> }`.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/emissary/tests/golden/pure.golden.ts > src-tauri/crates/emissary/tests/golden/pure.json
 */
import "../../../replays/tests/golden/_mocks";

import {
  compareTags,
  parseExtractProgress,
  parseManifest,
  parseRelease,
  releaseFromManifest,
} from "../../../../../src/dolphin/emissary/emissary";

const DL = "https://github.com/kalomaze/EmissaryRecomp/releases/download/";
const sha = "ab".repeat(32);

const run = (f: () => unknown) => {
  try {
    const out = f();
    return out === undefined ? { undefined: true } : { ok: out };
  } catch (err) {
    return { error: (err as Error).message };
  }
};

const asset = (name: string, extra: Record<string, unknown> = {}) => ({
  name,
  size: 1000,
  browser_download_url: `${DL}v0.7.13/${name}`,
  digest: `sha256:${sha}`,
  ...extra,
});
const base = () => ({
  tag_name: "v0.7.13",
  assets: [
    asset("manifest.json", { digest: undefined }),
    asset("EmissaryRecomp-v0.7.13-Windows-OldCPU.zip"),
    asset("EmissaryRecomp-v0.7.13-Windows.zip"),
    asset("EmissaryRecomp-v0.7.13-Linux.tar.gz"),
    asset("EmissaryRecomp-v0.7.13-macOS.tar.gz"),
  ],
});

const releases: unknown[] = [base(), null, 5, "x", [], {}, { tag_name: "v1" }, { assets: [] }];
for (const tag of ["", "v".repeat(40), "v".repeat(41), "v 1", "v1/2", "ü1", 7, null, "v1+b.2_x-y"]) {
  releases.push({ ...base(), tag_name: tag });
}
for (const assets of [null, {}, "a", [null], [5]]) {
  releases.push({ ...base(), assets });
}
const fieldValues: Record<string, unknown[]> = {
  name: [undefined, null, 5, "EmissaryRecomp-v0.7.13-windows.ZIP", "x-Windows.zip.bak"],
  size: [undefined, null, 0, -1, 1, 1.5, 1024 * 1024 * 1024, 1024 * 1024 * 1024 + 1, "1000"],
  browser_download_url: [undefined, null, "https://example.com/x.zip", `${DL}`, `${DL.toUpperCase()}x`, 5],
  digest: [undefined, null, "", `sha256:${"AB".repeat(32)}`, `sha256:${sha}0`, `SHA256:${sha}`, `sha512:${sha}`, 5],
};
for (const at of [0, 1, 2, 3, 4]) {
  for (const [field, values] of Object.entries(fieldValues)) {
    for (const value of values) {
      const r: any = base();
      r.assets[at] = { ...r.assets[at], [field]: value };
      if (value === undefined) {
        delete r.assets[at][field];
      }
      releases.push(r);
    }
  }
}
{
  // Two of a kind: the first counts.
  const r: any = base();
  r.assets.unshift(asset("first-Windows.zip", { size: 7 }));
  releases.push(r);
  const m: any = base();
  m.assets.push({ name: "manifest.json", browser_download_url: "https://example.com/manifest.json" });
  m.assets.splice(0, 1);
  releases.push(m);
}
const platforms: [string, string][] = [
  ["win32", "x64"],
  ["linux", "x64"],
  ["linux", "arm64"],
  ["darwin", "arm64"],
  ["darwin", "x64"],
  ["freebsd", "x64"],
];
const parsed = releases.map((r) => ({
  release: r,
  out: platforms.map(([p, a]) => run(() => parseRelease(r as any, p as any, a))),
}));

const manifests: unknown[] = [
  { platforms: { windows: { asset: "a-Windows.zip", size: 5, sha256: sha } } },
  { platforms: [{ asset: "a-Windows.zip", size: 5 }, { asset: "b-Linux.tar.gz" }, null, 5, { asset: 7 }] },
  {
    platforms: {
      10: { asset: "ten-Windows.zip" },
      2: { asset: "two-Windows.zip" },
      b: { asset: "b-Windows.zip" },
      a: { asset: "a-Windows.zip" },
    },
  },
  { platforms: { w: { asset: "../x-Windows.zip" }, l: { asset: "x".repeat(121) }, m: { asset: "x".repeat(120) } } },
  { platforms: { w: { asset: "a-Windows.zip", size: "5", sha256: 5 } } },
  { platforms: { w: { asset: "a-Windows.zip", sha256: "" } } },
  { platforms: null },
  { platforms: "x" },
  { platforms: 5 },
  {},
  null,
];
const fromManifest = manifests.flatMap((m) =>
  ["v0.7.13", "v1"].map((tag) => ({ tag, manifest: m, out: run(() => releaseFromManifest(tag, m as any)) })),
);

const manifestValues: unknown[] = [
  { version: "v0.7.0", brawlOnline: "0.2.6", protocol: 1 },
  { version: "v".repeat(50), brawlOnline: "b".repeat(70), protocol: 2 },
  { version: "v0.7.0", brawlOnline: "x", protocol: 1.5 },
  { version: "v0.7.0", brawlOnline: "x", protocol: -0 },
  { version: "v0.7.0", brawlOnline: "x", protocol: 1e21 },
  { version: "v0.7.0", brawlOnline: "x", protocol: "1" },
  { version: 5, brawlOnline: "x", protocol: 1 },
  { version: "v", brawlOnline: null, protocol: 1 },
  { version: "v", brawlOnline: "x" },
  { version: "v😀".repeat(30), brawlOnline: "x", protocol: 1 },
  [],
  null,
  "x",
];
const manifestsParsed = manifestValues.map((v) => ({ value: v, out: run(() => parseManifest(v)) }));

const tags = [
  "v0.7.10",
  "v0.7.9",
  "v0.6.0",
  "v0.7",
  "v0.7.0",
  "0.7.0",
  "v1a",
  "v1B",
  "v1b",
  "x",
  "",
  "v01.2",
  "v1.2",
  "v9007199254740993",
  "v9007199254740992",
];
const compared = tags.flatMap((a) => tags.map((b) => ({ a, b, out: compareTags(a, b) })));

const lines = [
  "Extracting: /files/menu2/sc_title.pac | 42%",
  "Extracting: x | 100%",
  "Extracting: x | 250%",
  "Extracting: x | 1000%",
  "  Extracting: a b | 7%  \r",
  "Extracting: | 5%",
  "Extracting:  | 5%",
  "Extracting: a\u2028b | 5%",
  "Extracting: a | 5% done",
  "Extracting: a | 05%",
  "Warning: something",
  "",
  "Extracting: a | %",
  "\uFEFFExtracting: a | 9%\u00A0",
];
const progress = lines.map((line) => ({ line, out: run(() => parseExtractProgress(line)) }));

console.log(JSON.stringify({ parsed, fromManifest, manifestsParsed, compared, progress }));
