import { execFile } from "child_process";
import { createHash } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { ZipFile } from "yazl";

import { BRAWL_BANNER_SIZE, brawlSaveDir } from "../install/brawl_save";
import {
  type ProbeFn,
  backgroundApp,
  compareTags,
  EMISSARY_API,
  EMISSARY_LATEST_PAGE,
  EmissaryCancelled,
  EmissaryRecomp,
  engineRelativePath,
  findProgramRoot,
  localReleasesFetch,
  parseExtractProgress,
  parseManifest,
  parseRelease,
  releaseFeatures,
  releaseFromManifest,
  systemTar,
  unpackArchive,
} from "./emissary";
import {
  configIniOverrides,
  emissaryConfig,
  linkBrawlSave,
  seedPlaybackUserData,
  setTomlValue,
  unlinkBrawlSave,
  unlinkShared,
} from "./launch";
import type { EmissaryJob, EmissaryManifest, EmissaryState } from "./types";
import { EMISSARY_PROTOCOL } from "./types";

const sha256 = (b: Buffer) => createHash("sha256").update(b).digest("hex");
const DL = "https://github.com/kalomaze/EmissaryRecomp/releases/download/";

async function zipOf(files: Record<string, Buffer | string>): Promise<Buffer> {
  const zip = new ZipFile();
  for (const [name, data] of Object.entries(files)) {
    zip.addBuffer(Buffer.from(data), name);
  }
  zip.end();
  const chunks: Buffer[] = [];
  for await (const c of zip.outputStream as AsyncIterable<Buffer>) {
    chunks.push(c);
  }
  return Buffer.concat(chunks);
}

// A Windows release laid out as upstream's: BrawlRecompiled/{Brawl Recompiled.exe, engine/...}.
const releaseZip = (marker: string, online = true) =>
  zipOf({
    "BrawlRecompiled/Brawl Recompiled.exe": "upstream launcher",
    "BrawlRecompiled/README.txt": "readme",
    "BrawlRecompiled/engine/brawl-engine.exe": `engine ${marker}`,
    "BrawlRecompiled/engine/engine_usa.dll": online ? "dll BRAWL_SD_VOLATILE_WRITES BRAWL_ONLINE_CORE" : "dll",
    "BrawlRecompiled/engine/portable.txt": "upstream portable",
    "BrawlRecompiled/engine/UserData/SD/.keep": "",
  });

// A release from EmissaryRecomp's CI: WiiCompiled.exe with Brawl Online's core, its DLLs, Sys/,
// wii_bootstrap/ and a portable.txt + UserData of its own, in one top folder. `split`: a release
// since the older CPUs' engine has a download of its own (its loader answers --engine).
const ciZip = (
  marker: string,
  { core = true, playback = true, split = false, images = false, plusFamily = false } = {},
) =>
  zipOf({
    "EmissaryRecomp/WiiCompiled.exe": `exe ${marker} BRAWL_SD_VOLATILE_WRITES${core ? " BRAWL_ONLINE_CORE" : ""}${
      core && playback ? " BRAWL_ONLINE_REPLAY_COMM" : ""
    }${core && plusFamily ? " BRAWL_ONLINE_BOOT_FILE" : ""}${split ? " --engine" : ""}${images ? " --probe-disc" : ""}`,
    ...(split ? { "EmissaryRecomp/engine_usa.dll": `v3 ${marker}` } : {}),
    "EmissaryRecomp/SDL3.dll": "sdl",
    "EmissaryRecomp/Sys/files.txt": "sys",
    "EmissaryRecomp/wii_bootstrap/shared2/x": "x",
    "EmissaryRecomp/portable.txt": "theirs",
    "EmissaryRecomp/UserData/Config.toml": "theirs",
  });

// A release's -Windows-OldCPU.zip: engine_usa_v2.dll alone, in the top folder.
const oldCpuZip = (marker: string) => zipOf({ "EmissaryRecomp/engine_usa_v2.dll": `v2 ${marker}` });

function githubRelease(tag: string, zip: Buffer, digest = true, manifest = false, oldCpu?: Buffer) {
  return {
    tag_name: tag,
    assets: [
      ...(manifest ? [{ name: "manifest.json", size: 80, browser_download_url: `${DL}${tag}/manifest.json` }] : []),
      ...(oldCpu
        ? [
            {
              name: `BrawlRecompiled-${tag}-Windows-OldCPU.zip`,
              size: oldCpu.length,
              browser_download_url: `${DL}${tag}/BrawlRecompiled-${tag}-Windows-OldCPU.zip`,
              digest: `sha256:${sha256(oldCpu)}`,
            },
          ]
        : []),
      { name: `BrawlRecompiled-${tag}-Linux.tar.gz`, size: 10, browser_download_url: `${DL}${tag}/l.tar.gz` },
      {
        name: `BrawlRecompiled-${tag}-Windows.zip`,
        size: zip.length,
        browser_download_url: `${DL}${tag}/BrawlRecompiled-${tag}-Windows.zip`,
        digest: digest ? `sha256:${sha256(zip)}` : undefined,
      },
      { name: `BrawlRecompiled-${tag}-macOS.tar.gz`, size: 12, browser_download_url: `${DL}${tag}/m.tar.gz` },
    ],
  };
}

describe("parseRelease", () => {
  const zip = Buffer.from("zip");
  it("picks this platform's archive", () => {
    expect(parseRelease(githubRelease("v0.6.0", zip), "win32")).toMatchObject({
      version: "v0.6.0",
      assetName: "BrawlRecompiled-v0.6.0-Windows.zip",
      size: 3,
      sha256: sha256(zip),
    });
    expect(parseRelease(githubRelease("v0.6.0", zip), "linux").assetName).toBe("BrawlRecompiled-v0.6.0-Linux.tar.gz");
  });

  it("takes the macOS archive on Apple silicon only", () => {
    expect(parseRelease(githubRelease("v0.6.0", zip), "darwin", "arm64").assetName).toBe(
      "BrawlRecompiled-v0.6.0-macOS.tar.gz",
    );
    expect(() => parseRelease(githubRelease("v0.6.0", zip), "darwin", "x64")).toThrow(/no release for this computer/);
  });

  it("finds the older CPUs' engine download, on Windows only", () => {
    const v2 = Buffer.from("v2 zip");
    const r = githubRelease("v0.7.6", zip, true, false, v2);
    expect(parseRelease(r, "win32")).toMatchObject({
      assetName: "BrawlRecompiled-v0.7.6-Windows.zip",
      oldCpu: { assetName: "BrawlRecompiled-v0.7.6-Windows-OldCPU.zip", size: v2.length, sha256: sha256(v2) },
    });
    expect(parseRelease(r, "linux").oldCpu).toBeNull();
    expect(parseRelease(githubRelease("v0.7.5", zip), "win32").oldCpu).toBeNull();
  });

  it("refuses a computer with no release and downloads from elsewhere", () => {
    expect(() => parseRelease(githubRelease("v0.6.0", zip), "freebsd")).toThrow(/no release for this computer/);
    const r = githubRelease("v0.6.0", zip);
    r.assets[1].browser_download_url = "https://example.com/evil.zip";
    expect(() => parseRelease(r, "win32")).toThrow(/no download for this computer/);
  });
});

// A release's manifest.json as EmissaryRecomp's tools/release.py writes it (v0.7.13's, shortened).
function ciManifest(tag: string, win: Buffer, oldCpu?: Buffer, brawlOnline = "0.2.34") {
  return {
    version: tag,
    commit: "760aeb10da1257aa21de57dec6811f8ccf7de9a1",
    brawlOnline,
    protocol: EMISSARY_PROTOCOL,
    platforms: {
      windows: {
        asset: `EmissaryRecomp-${tag}-Windows.zip`,
        size: win.length,
        sha256: sha256(win),
        program: "EmissaryRecomp/WiiCompiled.exe",
      },
      ...(oldCpu
        ? {
            "windows-oldcpu": {
              asset: `EmissaryRecomp-${tag}-Windows-OldCPU.zip`,
              size: oldCpu.length,
              sha256: sha256(oldCpu),
              file: "EmissaryRecomp/engine_usa_v2.dll",
            },
          }
        : {}),
      linux: { asset: `EmissaryRecomp-${tag}-Linux.tar.gz`, size: 70680350, sha256: "5f".repeat(32) },
      macos: { asset: `EmissaryRecomp-${tag}-macOS.tar.gz`, size: 64500330, sha256: "3a".repeat(32) },
    },
  };
}

describe("releaseFromManifest", () => {
  const zip = Buffer.from("zip");
  const v2 = Buffer.from("v2 zip");

  it("lists the downloads manifest.json names, as GitHub's API would", () => {
    const m = ciManifest("v0.7.13", zip, v2);
    expect(parseRelease(releaseFromManifest("v0.7.13", m), "win32")).toMatchObject({
      version: "v0.7.13",
      assetName: "EmissaryRecomp-v0.7.13-Windows.zip",
      url: `${DL}v0.7.13/EmissaryRecomp-v0.7.13-Windows.zip`,
      size: zip.length,
      sha256: sha256(zip),
      oldCpu: {
        assetName: "EmissaryRecomp-v0.7.13-Windows-OldCPU.zip",
        url: `${DL}v0.7.13/EmissaryRecomp-v0.7.13-Windows-OldCPU.zip`,
        size: v2.length,
        sha256: sha256(v2),
      },
      manifestUrl: `${DL}v0.7.13/manifest.json`,
    });
    expect(parseRelease(releaseFromManifest("v0.7.13", m), "linux")).toMatchObject({
      assetName: "EmissaryRecomp-v0.7.13-Linux.tar.gz",
      size: 70680350,
      oldCpu: null,
    });
    expect(parseRelease(releaseFromManifest("v0.7.13", m), "darwin", "arm64").assetName).toBe(
      "EmissaryRecomp-v0.7.13-macOS.tar.gz",
    );
  });

  it("downloads only from the release itself", () => {
    const m = ciManifest("v0.7.13", zip);
    m.platforms.windows.asset = "../../evil/x-Windows.zip";
    expect(() => parseRelease(releaseFromManifest("v0.7.13", m), "win32")).toThrow(/no download for this computer/);
    expect(() => releaseFromManifest("v0.7.13", { version: "v0.7.13" })).toThrow(/lists no downloads/);
  });
});

describe("parseExtractProgress", () => {
  it("reads DolphinTool's percent", () => {
    expect(parseExtractProgress("Extracting: /files/menu2/sc_title.pac | 42%")).toBe(42);
    expect(parseExtractProgress("Warning: something")).toBeNull();
  });
});

describe("launch config", () => {
  it("sets keys in their sections and keeps the rest", () => {
    const text = "[video]\nresolution_multiplier = 2.25\naspect_mode = 0\n\n[audio]\nvolume = 0.5\n";
    const out = emissaryConfig(text, "C:\\x\\game\\DATA");
    expect(out).toContain('[paths]\ndvd_root = "C:/x/game/DATA"');
    expect(out).toContain("resolution_multiplier = 2.25");
    expect(out).toContain("widescreen = true");
    expect(out).toContain("aspect_mode = 1");
    expect(out).toContain("[audio]\nvolume = 0.5");
  });

  it("replaces a key already there", () => {
    expect(setTomlValue('[paths]\ndvd_root = "old"\n', "paths", "dvd_root", '"new"')).toBe(
      '[paths]\ndvd_root = "new"\n',
    );
  });

  it("leaves out NUL bytes a cut-short write left, and keeps the settings after them", () => {
    // Bug report #592's file: 548 NULs, then what the recomp wrote (CRLF).
    const text =
      "\0".repeat(548) +
      '\r\n\r\n[paths]\r\ndvd_root = "E:\\\\Roms\\\\Brawl.iso"\r\n\r\n[video]\r\n' +
      "resolution_multiplier = 3\r\n\r\n[audio]\r\nvolume = 0.34\r\n";
    const out = emissaryConfig(text, "E:\\Roms\\Brawl.iso");
    expect(out).not.toContain("\0");
    expect(out.startsWith("[paths]\n")).toBe(true);
    expect(out).toContain('dvd_root = "E:/Roms/Brawl.iso"');
    expect(out).toContain("resolution_multiplier = 3");
    expect(out).toContain("[audio]\nvolume = 0.34");
  });

  it("keeps a wide aspect the player chose", () => {
    expect(emissaryConfig("[video]\naspect_mode = 2\n", "/g")).toContain("aspect_mode = 2");
  });
});

describe("the Brawl save", () => {
  let tmp: string;
  beforeEach(async () => {
    tmp = await fs.promises.mkdtemp(path.join(os.tmpdir(), "emissary-save-"));
  });
  afterEach(async () => {
    await fs.promises.rm(tmp, { recursive: true, force: true });
  });

  /** A NAND root with a Brawl save of `files` (banner.bin of the game's size unless given). */
  async function nandWith(name: string, files: Record<string, string | Buffer>): Promise<string> {
    const root = path.join(tmp, name);
    const dir = brawlSaveDir(root);
    await fs.promises.mkdir(dir, { recursive: true });
    for (const [file, data] of Object.entries(files)) {
      await fs.promises.writeFile(path.join(dir, file), data);
    }
    return root;
  }
  const banner = Buffer.alloc(BRAWL_BANNER_SIZE);

  it("is the netplay Dolphin's: what either game writes is the other's", async () => {
    const netplay = await nandWith("netplay", { "banner.bin": banner, "autosv0.bin": "dolphin's tags" });
    const nand = await nandWith("recomp", { "banner.bin": banner, "autosv0.bin": "template" });
    expect(await linkBrawlSave(nand, netplay)).toBe(true);
    const save = brawlSaveDir(nand);
    expect((await fs.promises.lstat(save)).isSymbolicLink()).toBe(true);
    expect(await fs.promises.readFile(path.join(save, "autosv0.bin"), "utf8")).toBe("dolphin's tags");
    await fs.promises.writeFile(path.join(save, "autosv1.bin"), "the recomp's new tag");
    expect(await fs.promises.readFile(path.join(brawlSaveDir(netplay), "autosv1.bin"), "utf8")).toBe(
      "the recomp's new tag",
    );
    // Linked again at the next start
    expect(await linkBrawlSave(nand, netplay)).toBe(true);
    expect(await fs.promises.readFile(path.join(save, "autosv1.bin"), "utf8")).toBe("the recomp's new tag");
  });

  it("stays when the recomp's NAND or its whole folder is deleted", async () => {
    const netplay = await nandWith("netplay", { "banner.bin": banner, "autosv0.bin": "tags" });
    const nand = await nandWith("recomp", {});
    expect(await linkBrawlSave(nand, netplay)).toBe(true);
    await fs.promises.rm(nand, { recursive: true, force: true });
    expect((await fs.promises.readdir(brawlSaveDir(netplay))).sort()).toEqual(["autosv0.bin", "banner.bin"]);

    const nand2 = await nandWith("recomp2", {});
    expect(await linkBrawlSave(nand2, netplay)).toBe(true);
    await unlinkBrawlSave(nand2);
    expect(fs.existsSync(brawlSaveDir(nand2))).toBe(false);
    expect((await fs.promises.readdir(brawlSaveDir(netplay))).sort()).toEqual(["autosv0.bin", "banner.bin"]);
  });

  it("is the template's when the netplay NAND has no save P+ boots with", async () => {
    const nand = await nandWith("recomp", { "banner.bin": banner, "autosv0.bin": "template" });
    expect(await linkBrawlSave(nand, path.join(tmp, "none"))).toBe(false);
    const broken = await nandWith("broken", { "banner.bin": "short", "autosv0.bin": "x" });
    expect(await linkBrawlSave(nand, broken)).toBe(false);
    const save = brawlSaveDir(nand);
    expect((await fs.promises.lstat(save)).isSymbolicLink()).toBe(false);
    expect(await fs.promises.readFile(path.join(save, "autosv0.bin"), "utf8")).toBe("template");
  });
});

describe("EmissaryRecomp", () => {
  let dir: string;
  let iso: string;
  type Published = { tag: string; zip: Buffer; manifest?: EmissaryManifest; oldCpu?: Buffer };
  let latest: Published;
  /** Releases before the latest, by tag (`/releases/tags/<tag>`). */
  let older: Record<string, Published>;
  let downloads: number;
  let failDownloads: boolean;
  /** The loader's answer to --engine (askEngine's double), and how often it was asked. */
  let engineAnswer: string | null;
  let asked: number;
  let engineDownloads: number;
  let failEngineDownloads: boolean;
  let damageEngineDownloads: boolean;
  let extracts: number;
  let isoValid: boolean;
  /** --probe-disc's double: its exit code, and the images it was asked about. */
  let probeCode: number;
  let probed: string[];
  /** GitHub's API answers 403 (its hourly limit for the address), its pages still answer. */
  let rateLimited: boolean;
  let pageReads: number;

  const published = (tag: string) => (tag === latest.tag ? latest : older[tag]);
  const fetchImpl = async (url: string, init?: { method?: string; redirect?: RequestRedirect }) => {
    if (url.startsWith(EMISSARY_API) && rateLimited) {
      return new Response('{"message":"API rate limit exceeded"}', { status: 403 });
    }
    if (url === EMISSARY_LATEST_PAGE) {
      pageReads++;
      expect(init).toMatchObject({ method: "HEAD", redirect: "manual" });
      return new Response(null, {
        status: 302,
        headers: { location: `https://github.com/kalomaze/EmissaryRecomp/releases/tag/${latest.tag}` },
      });
    }
    if (rateLimited && url.endsWith("/manifest.json")) {
      const r = published(url.slice(DL.length).split("/")[0]);
      return r
        ? new Response(JSON.stringify(ciManifest(r.tag, r.zip, r.oldCpu)), { status: 200 })
        : new Response("Not Found", { status: 404 });
    }
    if (url === `${EMISSARY_API}/latest`) {
      return new Response(
        JSON.stringify(githubRelease(latest.tag, latest.zip, true, latest.manifest != null, latest.oldCpu)),
        { status: 200 },
      );
    }
    if (url.startsWith(`${EMISSARY_API}/tags/`)) {
      const r = published(decodeURIComponent(url.slice(`${EMISSARY_API}/tags/`.length)));
      return r
        ? new Response(JSON.stringify(githubRelease(r.tag, r.zip, true, r.manifest != null, r.oldCpu)), { status: 200 })
        : new Response("", { status: 404 });
    }
    if (url.endsWith("-Windows-OldCPU.zip")) {
      engineDownloads++;
      const data = published(url.slice(DL.length).split("/")[0])?.oldCpu;
      if (failEngineDownloads || !data) {
        return new Response("", { status: 503 });
      }
      const body = Buffer.from(data);
      if (damageEngineDownloads) {
        body[body.length - 1] ^= 0xff;
      }
      return new Response(new Uint8Array(body), { status: 200 });
    }
    if (url.endsWith("/manifest.json") && latest.manifest) {
      return new Response(JSON.stringify(latest.manifest), { status: 200 });
    }
    if (url.endsWith("-Windows.zip")) {
      downloads++;
      if (failDownloads) {
        return new Response("", { status: 503 });
      }
      return new Response(new Uint8Array(latest.zip), { status: 200 });
    }
    return new Response("", { status: 404 });
  };

  const make = (states: EmissaryState[] = []) =>
    new EmissaryRecomp({
      root: path.join(dir, "emissary-recomp"),
      platform: "win32",
      isoPath: () => iso,
      isoValid: () => isoValid,
      dolphinTool: () => "DolphinTool.exe",
      fetch: fetchImpl,
      unpack: unpackArchive,
      askEngine: async () => {
        asked++;
        return engineAnswer;
      },
      extract: async (_tool, _iso, out, onPercent) => {
        extracts++;
        await fs.promises.mkdir(path.join(out, "DATA", "sys"), { recursive: true });
        await fs.promises.writeFile(path.join(out, "DATA", "sys", "main.dol"), "dol");
        onPercent(100);
      },
      probe: async (_program, image) => {
        probed.push(image);
        return { code: probeCode, line: probeCode === 0 ? "disc-probe: ok format=iso id=RSBE01 revision=1" : "" };
      },
      onChange: (s) => states.push(s),
    });

  beforeEach(async () => {
    dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "emissary-"));
    iso = path.join(dir, "brawl.iso");
    await fs.promises.writeFile(iso, "disc");
    latest = { tag: "v0.6.0", zip: await releaseZip("0.6.0") };
    older = {};
    extracts = 0;
    downloads = 0;
    failDownloads = false;
    engineAnswer = "engine_usa.dll";
    asked = 0;
    engineDownloads = 0;
    failEngineDownloads = false;
    damageEngineDownloads = false;
    isoValid = true;
    probeCode = 0;
    probed = [];
    rateLimited = false;
    pageReads = 0;
  });

  afterEach(async () => {
    await fs.promises.rm(dir, { recursive: true, force: true });
  });

  it("needs the disc, then installs the program and the game files", async () => {
    isoValid = false;
    const em = make();
    expect((await em.state({ refresh: true })).status).toBe("needsDisc");
    isoValid = true;
    const before = await em.state({ refresh: true });
    expect(before.status).toBe("notInstalled");
    expect(before.downloadBytes).toBe(latest.zip.length);

    const after = await em.install();
    expect(after.status).toBe("ready");
    expect(after.installed?.version).toBe("v0.6.0");
    expect(extracts).toBe(1);

    const exe = await em.engineForPlay();
    expect(exe).toBe(path.join(em.root, "versions", "v0.6.0", engineRelativePath("win32")));
    // Only the game: no upstream launcher, its portable.txt and UserData are ours, one level up.
    const version = path.join(em.root, "versions", "v0.6.0");
    expect(fs.existsSync(path.join(version, "Brawl Recompiled.exe"))).toBe(false);
    expect(fs.existsSync(path.join(version, "engine", "portable.txt"))).toBe(false);
    expect(fs.existsSync(path.join(version, "engine", "UserData"))).toBe(false);
    expect(fs.existsSync(path.join(em.root, "portable.txt"))).toBe(true);
    expect(fs.existsSync(path.join(em.gameFolder, "sys", "main.dol"))).toBe(true);
  });

  it("updates in place when closed, stages the update while the game runs", async () => {
    const em = make();
    await em.install();
    latest = { tag: "v0.6.1", zip: await releaseZip("0.6.1") };
    expect((await em.state({ refresh: true })).status).toBe("updateAvailable");

    em.setRunning(true);
    const staged = await em.install();
    expect(staged.staged).toBe("v0.6.1");
    expect(staged.installed?.version).toBe("v0.6.0");
    expect(extracts).toBe(1);

    em.setRunning(false);
    // The switch runs in the background: wait for it (a busy disk makes it slow).
    const old = path.join(em.root, "versions", "v0.6.0");
    for (let i = 0; i < 200 && ((await em.stagedVersion()) != null || fs.existsSync(old)); i++) {
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    const after = await em.state();
    expect(after.installed?.version).toBe("v0.6.1");
    expect(after.staged).toBeNull();
    expect(after.status).toBe("ready");
    expect(fs.existsSync(path.join(em.root, "versions", "v0.6.0"))).toBe(false);
  });

  // Windows refuses to rename onto a file that is open; elsewhere the rename never fails.
  it.runIf(process.platform === "win32")(
    "switches to the staged version once current.json is no longer held open (bug report #540)",
    async () => {
      const em = make();
      await em.install();
      latest = { tag: "v0.6.1", zip: await releaseZip("0.6.1") };
      em.setRunning(true);
      expect((await em.install()).staged).toBe("v0.6.1");

      // An antivirus (or a read of it) has current.json open as the game closes.
      const held = await fs.promises.open(path.join(em.root, "current.json"), "r");
      em.setRunning(false);
      await new Promise((resolve) => setTimeout(resolve, 400));
      expect((await em.state()).installed?.version).toBe("v0.6.0");
      await held.close();

      for (let i = 0; i < 200 && (await em.stagedVersion()) != null; i++) {
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
      const after = await em.state();
      expect(after.installed?.version).toBe("v0.6.1");
      expect(after.staged).toBeNull();
    },
  );

  it("extracts the game files again for another disc image", async () => {
    const em = make();
    await em.install();
    iso = path.join(dir, "other.iso");
    await fs.promises.writeFile(iso, "another disc");
    expect((await em.state()).status).toBe("needsFiles");
    await em.install();
    expect(extracts).toBe(2);
    expect((await em.state()).status).toBe("ready");
  });

  describe("the disc image read in place (--probe-disc)", () => {
    const extracted = (em: EmissaryRecomp) => fs.existsSync(path.join(em.root, "game"));

    it("plays the Settings disc itself: nothing extracted, no room asked for it", async () => {
      latest = { tag: "v0.7.8", zip: await ciZip("0.7.8", { images: true }) };
      const em = make();
      const s = await em.install();
      expect(s.status).toBe("ready");
      expect(extracts).toBe(0);
      expect(probed).toEqual([iso]);
      expect(await em.gameRoot()).toBe(iso);
      expect(extracted(em)).toBe(false);
      expect(s.diskBytes).toBe(0);
      expect(s.gameFiles).toEqual({ bytes: 0 });
      expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.8" });
    });

    it("extracts an image the program can't read in place (NKit, LZMA)", async () => {
      latest = { tag: "v0.7.8", zip: await ciZip("0.7.8", { images: true }) };
      probeCode = 2;
      const em = make();
      expect((await em.install()).status).toBe("ready");
      expect(extracts).toBe(1);
      expect(await em.gameRoot()).toBe(em.gameFolder);
      // Not asked again about the same image (the launcher tidies the game files every so often).
      expect(await em.useImageForGame()).toBe(false);
      expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.8" });
      expect(probed).toEqual([iso]);
      expect(await em.gameRoot()).toBe(em.gameFolder);
    });

    it("asks again after a probe that got no answer (the program didn't start in time)", async () => {
      latest = { tag: "v0.7.8", zip: await ciZip("0.7.8", { images: true }) };
      probeCode = -1;
      const em = make();
      (em as unknown as { opts: { probe: ProbeFn } }).opts.probe = async (_program, image) => {
        probed.push(image);
        return probeCode < 0 ? { code: null, line: "" } : { code: 0, line: "disc-probe: ok" };
      };
      await em.install();
      expect(extracts).toBe(1);
      probeCode = 0;
      expect(await em.useImageForGame()).toBe(true);
      expect(probed).toEqual([iso, iso]);
      expect(await em.gameRoot()).toBe(iso);
      expect(extracted(em)).toBe(false);
    });

    it("removes the extracted copy when the launcher tidies up, not while the game plays from it", async () => {
      latest = { tag: "v0.7.7", zip: await ciZip("0.7.7") };
      const em = make();
      await em.install();
      // The new release came while the launcher was closed (its auto-update installs it).
      latest = { tag: "v0.7.8", zip: await ciZip("0.7.8", { images: true }) };
      em.setRunning(true);
      await em.install();
      (em as unknown as { running: boolean }).running = false;
      await (em as unknown as { applyStaged: () => Promise<void> }).applyStaged();
      em.setPlaybackRunning(true);
      expect(await em.useImageForGame()).toBe(true);
      expect(await em.gameRoot()).toBe(iso);
      expect(extracted(em)).toBe(true);
      em.setPlaybackRunning(false);
      expect(await em.useImageForGame()).toBe(true);
      expect(extracted(em)).toBe(false);
      expect(probed).toEqual([iso]);
    });

    it("removes the files an earlier release extracted, once the new one reads the image", async () => {
      latest = { tag: "v0.7.7", zip: await ciZip("0.7.7") };
      const em = make();
      await em.install();
      expect(extracts).toBe(1);
      expect(probed).toEqual([]);
      expect(await em.gameRoot()).toBe(em.gameFolder);

      latest = { tag: "v0.7.8", zip: await ciZip("0.7.8", { images: true }) };
      await em.install();
      expect(extracts).toBe(1);
      expect(await em.gameRoot()).toBe(iso);
      expect(extracted(em)).toBe(false);
    });

    it("keeps the extracted files while the game plays from them, and removes them at the next Play", async () => {
      latest = { tag: "v0.7.7", zip: await ciZip("0.7.7") };
      const em = make();
      await em.install();
      latest = { tag: "v0.7.8", zip: await ciZip("0.7.8", { images: true }) };
      em.setRunning(true);
      await em.install();
      expect(await em.stagedVersion()).toBe("v0.7.8");
      expect(extracted(em)).toBe(true);
      // Closed without setRunning(false) having switched yet: Play switches, then plays the image.
      (em as unknown as { running: boolean }).running = false;
      expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.8" });
      expect(await em.gameRoot()).toBe(iso);
      expect(extracted(em)).toBe(false);
    });

    it("plays another disc image chosen in Settings without extracting it", async () => {
      latest = { tag: "v0.7.8", zip: await ciZip("0.7.8", { images: true }) };
      const em = make();
      await em.install();
      iso = path.join(dir, "rev2.rvz");
      await fs.promises.writeFile(iso, "another disc");
      expect((await em.state()).status).toBe("needsFiles");
      expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.8" });
      expect(await em.gameRoot()).toBe(iso);
      expect(extracts).toBe(0);
    });
  });

  it("refuses a damaged download and leaves nothing installed", async () => {
    const em = make();
    const good = latest.zip;
    latest = { tag: "v0.6.0", zip: good };
    const realFetch = fetchImpl;
    const broken = new EmissaryRecomp({
      root: em.root,
      platform: "win32",
      isoPath: () => iso,
      isoValid: () => true,
      dolphinTool: () => "x",
      fetch: async (url) => {
        const res = await realFetch(url);
        if (url.endsWith(".zip")) {
          const b = Buffer.from(await res.arrayBuffer());
          b[b.length - 1] ^= 0xff;
          return new Response(new Uint8Array(b), { status: 200 });
        }
        return res;
      },
    });
    await expect(broken.install()).rejects.toThrow(/damaged/);
    const s = await broken.state();
    expect(s.installed).toBeNull();
    expect(s.error).toMatch(/damaged/);
    expect(fs.existsSync(path.join(em.root, "download"))).toBe(false);
  });

  it("cancels the game files and removes everything", async () => {
    let em: EmissaryRecomp | null = null;
    em = new EmissaryRecomp({
      root: path.join(dir, "emissary-recomp"),
      platform: "win32",
      isoPath: () => iso,
      isoValid: () => true,
      dolphinTool: () => "x",
      fetch: fetchImpl,
      extract: async (_t, _i, _o, _p, signal) => {
        em!.cancel();
        if (signal.aborted) {
          throw new EmissaryCancelled();
        }
      },
    });
    await expect(em.install()).rejects.toBeInstanceOf(EmissaryCancelled);
    const s = await em.state();
    expect(s.status).toBe("needsFiles");
    expect(s.error).toBeNull();

    await em.remove();
    expect(fs.existsSync(em.root)).toBe(false);
    expect((await em.state()).status).toBe("notInstalled");
  });

  it("doesn't play a release without online play (v0.6.0)", async () => {
    latest = { tag: "v0.6.0", zip: await releaseZip("0.6.0", false) };
    const em = make();
    const s = await em.install();
    expect(s.status).toBe("ready");
    expect(s.installed?.playsOnline).toBe(false);
    await expect(em.engineForPlay()).rejects.toThrow(/can't play online yet/);

    latest = { tag: "v0.7.0", zip: await releaseZip("0.7.0") };
    expect((await em.install()).installed?.playsOnline).toBe(true);
    expect(await em.engineForPlay()).toContain("v0.7.0");
  });

  it("installs a CI release (WiiCompiled with the core, its manifest) and plays it", async () => {
    const manifest = { version: "v0.7.0", brawlOnline: "0.2.6", protocol: EMISSARY_PROTOCOL };
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0"), manifest };
    const em = make();
    const s = await em.install();
    expect(s.installed).toMatchObject({
      version: "v0.7.0",
      playsOnline: true,
      brawlOnline: "0.2.6",
      switchesGames: false,
    });
    const version = path.join(em.root, "versions", "v0.7.0");
    expect(await em.engineForPlay()).toBe(path.join(version, "WiiCompiled.exe"));
    expect(fs.existsSync(path.join(version, "Sys", "files.txt"))).toBe(true);
    expect(fs.existsSync(path.join(version, "wii_bootstrap", "shared2", "x"))).toBe(true);
    // The release's own portable root would hide ours: only <emissary-recomp>/portable.txt stays.
    expect(fs.existsSync(path.join(version, "portable.txt"))).toBe(false);
    expect(fs.existsSync(path.join(version, "UserData"))).toBe(false);
    expect(fs.existsSync(path.join(em.root, "portable.txt"))).toBe(true);
  });

  it("doesn't play a release without the core, or one for another launcher protocol", async () => {
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0", { core: false }) };
    const em = make();
    expect((await em.install()).installed?.playsOnline).toBe(false);
    expect(await em.prepareForPlay()).toEqual({ fallback: { reason: "noOnline" } });

    const other = { version: "v0.8.0", brawlOnline: "0.3.0", protocol: EMISSARY_PROTOCOL + 1 };
    latest = { tag: "v0.8.0", zip: await ciZip("0.8.0"), manifest: other };
    await em.remove();
    const s = await em.install();
    expect(s.installed).toMatchObject({ version: "v0.8.0", playsOnline: false });
    await expect(em.engineForPlay()).rejects.toThrow(/can't play online yet/);
  });

  it("plays a mod of Project+ only on a release whose core names its build", async () => {
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0") };
    const em = make();
    await em.install();
    expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.0" });
    expect(await em.prepareForPlay(undefined, { plusFamily: true })).toEqual({ fallback: { reason: "noMods" } });

    latest = { tag: "v0.7.1", zip: await ciZip("0.7.1", { plusFamily: true }) };
    await em.remove();
    await em.install();
    expect(await em.prepareForPlay(undefined, { plusFamily: true })).toMatchObject({ version: "v0.7.1" });
  });

  it("keeps the release that plays when the latest is for another launcher protocol", async () => {
    const fits = { version: "v0.7.0", brawlOnline: "x", protocol: EMISSARY_PROTOCOL };
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0"), manifest: fits };
    const em = make();
    await em.install();
    const other = { version: "v0.8.0", brawlOnline: "y", protocol: 99 };
    latest = { tag: "v0.8.0", zip: await ciZip("0.8.0"), manifest: other };
    const s = await em.state({ refresh: true });
    expect(s.upToDate).toBe(true);
    expect(s.status).toBe("ready");
    expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.0" });
    expect(downloads).toBe(1);
  });

  it("downloads a newer release before Play starts the game, with its progress", async () => {
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0") };
    const em = make();
    await em.install();
    latest = { tag: "v0.7.1", zip: await ciZip("0.7.1") };
    const jobs: EmissaryJob[] = [];
    // The last answer is older than a minute: Play asks again and finds v0.7.1.
    (em as unknown as { releaseAt: number }).releaseAt = 0;
    const played = await em.prepareForPlay((job) => jobs.push(job));
    expect(played).toMatchObject({ version: "v0.7.1" });
    expect("exe" in played && played.exe).toBe(path.join(em.root, "program", "WiiCompiled.exe"));
    expect(jobs.some((j) => j.kind === "update" && j.phase === "download")).toBe(true);
    expect(fs.existsSync(path.join(em.root, "versions", "v0.7.0"))).toBe(false);
  });

  it("falls back to Dolphin when the update can't be downloaded", async () => {
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0") };
    const em = make();
    await em.install();
    latest = { tag: "v0.7.1", zip: await ciZip("0.7.1") };
    failDownloads = true;
    (em as unknown as { releaseAt: number }).releaseAt = 0;
    expect(await em.prepareForPlay()).toEqual({
      fallback: { reason: "updateFailed", message: expect.stringMatching(/HTTP 503/) },
    });
    // Nothing half-installed: the old one is still there.
    expect((await em.state()).installed?.version).toBe("v0.7.0");
  });

  it("plays the installed release when GitHub can't be reached", async () => {
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0") };
    let offline = false;
    const em = new EmissaryRecomp({
      root: path.join(dir, "emissary-recomp"),
      platform: "win32",
      isoPath: () => iso,
      isoValid: () => true,
      dolphinTool: () => "x",
      fetch: async (url) => (offline ? Promise.reject(new Error("offline")) : fetchImpl(url)),
      extract: async (_t, _i, out) => {
        await fs.promises.mkdir(path.join(out, "DATA", "sys"), { recursive: true });
        await fs.promises.writeFile(path.join(out, "DATA", "sys", "main.dol"), "dol");
      },
    });
    await em.install();
    offline = true;
    (em as unknown as { releaseAt: number }).releaseAt = 0;
    expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.0" });
  });

  it("updates from the release's manifest.json when GitHub's API refuses (bug report #500)", async () => {
    engineAnswer = "engine_usa_v2.dll";
    latest = { tag: "v0.7.12", zip: await ciZip("v0.7.12", { split: true }), oldCpu: await oldCpuZip("v0.7.12") };
    const em = make();
    await em.install();
    rateLimited = true;
    latest = { tag: "v0.7.13", zip: await ciZip("v0.7.13", { split: true }), oldCpu: await oldCpuZip("v0.7.13") };
    (em as unknown as { releaseAt: number }).releaseAt = 0;
    expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.13" });
    expect(pageReads).toBeGreaterThan(0);
    const s = await em.state();
    expect(s.installed).toMatchObject({ version: "v0.7.13", brawlOnline: "0.2.34" });
    expect(s.latestError).toBeNull();
    expect(await fs.promises.readFile(path.join(em.root, "versions", "v0.7.13", "engine_usa_v2.dll"), "utf8")).toBe(
      "v2 v0.7.13",
    );

    // A damaged download is still refused: the manifest's sha256 is checked as the API's digest.
    latest = { tag: "v0.7.14", zip: await ciZip("v0.7.14", { split: true }), oldCpu: await oldCpuZip("v0.7.14") };
    damageEngineDownloads = true;
    (em as unknown as { releaseAt: number }).releaseAt = 0;
    expect(await em.prepareForPlay()).toMatchObject({ fallback: { reason: "updateFailed" } });
    expect((await em.state()).installed?.version).toBe("v0.7.13");
  });

  it("says why both refused when GitHub's pages don't answer either", async () => {
    latest = { tag: "v0.7.0", zip: await ciZip("v0.7.0") };
    rateLimited = true;
    const em = make();
    const fetchOf = em as unknown as { fetchImpl: (url: string, init?: object) => Promise<Response> };
    const real = fetchOf.fetchImpl;
    fetchOf.fetchImpl = (url, init) =>
      url === EMISSARY_LATEST_PAGE ? Promise.resolve(new Response("", { status: 429 })) : real(url, init);
    const s = await em.state({ refresh: true });
    expect(s.latest).toBeNull();
    expect(s.latestError).toBe("GitHub answered HTTP 403; the release page: HTTP 429, to no release");
  });

  it("says why Dolphin plays when it is not ready", async () => {
    const em = make();
    expect(await em.prepareForPlay()).toEqual({ fallback: { reason: "status", status: "notInstalled" } });
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0") };
    await em.install();
    iso = path.join(dir, "other.iso");
    await fs.promises.writeFile(iso, "another disc");
    expect(await em.prepareForPlay()).toEqual({ fallback: { reason: "status", status: "needsFiles" } });
  });

  it("waits for the disc check instead of falling back when the disc wasn't checked yet", async () => {
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0") };
    await make().install();
    // Another disc image chosen: its files aren't extracted, and its check hasn't come back yet.
    iso = path.join(dir, "other.iso");
    await fs.promises.writeFile(iso, "another disc");
    isoValid = false;
    let checks = 0;
    const em = new EmissaryRecomp({
      root: path.join(dir, "emissary-recomp"),
      platform: "win32",
      isoPath: () => iso,
      isoValid: () => isoValid,
      checkDisc: async () => {
        checks++;
        isoValid = true;
      },
      dolphinTool: () => "x",
      fetch: fetchImpl,
    });
    expect((await em.state()).status).toBe("needsDisc");
    // Checked: the disc is fine, its files are another disc's, which Play doesn't extract.
    expect(await em.prepareForPlay()).toEqual({ fallback: { reason: "status", status: "needsFiles" } });
    expect(checks).toBe(1);
  });

  it("plays a release staged while the game ran", async () => {
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0") };
    const em = make();
    await em.install();
    latest = { tag: "v0.7.1", zip: await ciZip("0.7.1") };
    em.setRunning(true);
    await em.install();
    expect(await em.stagedVersion()).toBe("v0.7.1");
    // Closed without setRunning(false) having switched yet: Play switches.
    (em as unknown as { running: boolean }).running = false;
    expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.1" });
    expect(await em.stagedVersion()).toBeNull();
    expect(downloads).toBe(2);
  });

  it("plays replays from a program of its own: hard links, its own portable root", async () => {
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0") };
    const em = make();
    await em.install();
    const got = await em.prepareForPlayback();
    const linked = path.join(em.root, "playback", "program");
    expect(got).toEqual({ exe: path.join(linked, "WiiCompiled.exe"), version: "v0.7.0" });
    const play = path.join(em.root, "versions", "v0.7.0");
    for (const file of ["WiiCompiled.exe", "SDL3.dll", path.join("Sys", "files.txt")]) {
      expect((await fs.promises.stat(path.join(linked, file))).ino).toBe(
        (await fs.promises.stat(path.join(play, file))).ino,
      );
    }
    expect(fs.existsSync(path.join(em.root, "playback", "portable.txt"))).toBe(true);
    expect(em.playbackUserData).toBe(path.join(em.root, "playback", "UserData"));
    expect(fs.existsSync(em.playbackUserData)).toBe(true);
    // Again: the same links (nothing linked twice), and a version's own folder of before goes.
    await fs.promises.mkdir(path.join(em.root, "playback", "versions", "v0.6.9"), { recursive: true });
    expect(await em.prepareForPlayback()).toEqual(got);
    expect(await fs.promises.readdir(path.join(em.root, "playback", "versions"))).toEqual([]);
    // Not removed while a replay plays in it.
    em.setPlaybackRunning(true);
    await expect(em.remove()).rejects.toThrow(/Close EmissaryRecomp/);
    em.setPlaybackRunning(false);
    await em.remove();
    expect(fs.existsSync(em.root)).toBe(false);
  });

  it("starts the game from the same folder whatever its version (Windows keeps its volume by the path)", async () => {
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0") };
    const em = make();
    await em.install();
    const program = path.join(em.root, "program");
    const exe = path.join(program, "WiiCompiled.exe");
    expect(await em.prepareForPlay()).toEqual({ exe, version: "v0.7.0" });
    expect((await fs.promises.stat(exe)).ino).toBe(
      (await fs.promises.stat(path.join(em.root, "versions", "v0.7.0", "WiiCompiled.exe"))).ino,
    );
    expect(await fs.promises.readFile(path.join(program, "Sys", "files.txt"), "utf8")).toBe(
      await fs.promises.readFile(path.join(em.root, "versions", "v0.7.0", "Sys", "files.txt"), "utf8"),
    );

    // Updated: the same path, the new version's files, no folder left over.
    latest = { tag: "v0.7.1", zip: await ciZip("0.7.1") };
    (em as unknown as { releaseAt: number }).releaseAt = 0;
    expect(await em.prepareForPlay()).toEqual({ exe, version: "v0.7.1" });
    expect((await fs.promises.stat(exe)).ino).toBe(
      (await fs.promises.stat(path.join(em.root, "versions", "v0.7.1", "WiiCompiled.exe"))).ino,
    );
    expect((await fs.promises.readdir(em.root)).filter((n) => n.startsWith("program"))).toEqual(["program"]);

    // A replay of v0.7.1 plays from playback/program/ while v0.7.2 comes: the next replay plays
    // from v0.7.2's own folder, and program/ is v0.7.2 again once no replay plays.
    expect(await em.prepareForPlayback()).toMatchObject({ version: "v0.7.1" });
    em.setPlaybackRunning(true);
    latest = { tag: "v0.7.2", zip: await ciZip("0.7.2") };
    await em.install();
    const during = await em.prepareForPlayback();
    expect(during).toEqual({
      exe: path.join(em.playbackRoot, "versions", "v0.7.2", "WiiCompiled.exe"),
      version: "v0.7.2",
    });
    em.setPlaybackRunning(false);
    expect(await em.prepareForPlayback()).toEqual({
      exe: path.join(em.playbackRoot, "program", "WiiCompiled.exe"),
      version: "v0.7.2",
    });
    expect(await fs.promises.readdir(path.join(em.playbackRoot, "versions"))).toEqual([]);
  });

  it("leaves replays to Dolphin when it can't play them", async () => {
    const em = make();
    expect(await em.prepareForPlayback()).toEqual({ why: "it isn't installed" });
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0", { playback: false }) };
    await em.install();
    expect(await em.prepareForPlayback()).toEqual({ why: "v0.7.0 can't play replays" });
    latest = { tag: "v0.7.1", zip: await ciZip("0.7.1", { core: false }) };
    await em.install();
    expect(await em.prepareForPlayback()).toEqual({ why: "v0.7.1 can't play online" });
    latest = { tag: "v0.7.2", zip: await ciZip("0.7.2") };
    await em.install();
    expect(await em.prepareForPlayback({ plusFamily: true })).toEqual({ why: "v0.7.2 can't play mods of Project+" });
    latest = { tag: "v0.7.3", zip: await ciZip("0.7.3", { plusFamily: true }) };
    await em.install();
    expect(await em.prepareForPlayback({ plusFamily: true })).toMatchObject({ version: "v0.7.3" });
  });

  it("reads whether a release plays replays when its record is from before", async () => {
    latest = { tag: "v0.7.0", zip: await ciZip("0.7.0") };
    const em = make();
    await em.install();
    const file = path.join(em.root, "current.json");
    const record = JSON.parse(await fs.promises.readFile(file, "utf8"));
    delete record.features.playback;
    await fs.promises.writeFile(file, JSON.stringify(record));
    expect(await em.prepareForPlayback()).toMatchObject({ version: "v0.7.0" });
  });

  describe("the older CPUs' engine (-Windows-OldCPU.zip)", () => {
    const split = async (tag: string): Promise<Published> => ({
      tag,
      zip: await ciZip(tag, { split: true }),
      oldCpu: await oldCpuZip(tag),
    });
    const v2Of = (em: EmissaryRecomp, tag: string) => path.join(em.root, "versions", tag, "engine_usa_v2.dll");
    const until = async (done: () => Promise<boolean>) => {
      for (let i = 0; i < 200 && !(await done()); i++) {
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
    };

    it("isn't downloaded for a processor that doesn't need it", async () => {
      latest = await split("v0.7.6");
      const em = make();
      expect((await em.install()).status).toBe("ready");
      expect(engineDownloads).toBe(0);
      expect(fs.existsSync(v2Of(em, "v0.7.6"))).toBe(false);
      expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.6" });
      expect(engineDownloads).toBe(0);
      // Asked once while the launcher runs.
      expect(asked).toBe(1);
    });

    it("comes with the install on a processor without AVX2", async () => {
      engineAnswer = "engine_usa_v2.dll";
      latest = await split("v0.7.6");
      const em = make();
      expect((await em.install()).status).toBe("ready");
      expect(engineDownloads).toBe(1);
      expect(await fs.promises.readFile(v2Of(em, "v0.7.6"), "utf8")).toBe("v2 v0.7.6");
      expect(fs.existsSync(path.join(em.root, "download"))).toBe(false);
      expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.6" });
      expect(engineDownloads).toBe(1);
    });

    it("is downloaded before Play when the install moved to a processor that needs it", async () => {
      latest = await split("v0.7.6");
      await make().install();
      // Another computer: another launcher session, whose loader names the older CPUs' engine.
      engineAnswer = "engine_usa_v2.dll";
      const jobs: EmissaryJob[] = [];
      const em = make();
      expect(await em.prepareForPlay((j) => jobs.push(j))).toMatchObject({ version: "v0.7.6" });
      expect(engineDownloads).toBe(1);
      expect(await fs.promises.readFile(v2Of(em, "v0.7.6"), "utf8")).toBe("v2 v0.7.6");
      expect(jobs.some((j) => j.phase === "download" && j.total === latest.oldCpu?.length)).toBe(true);
      expect((await em.state()).job).toBeNull();
    });

    it("leaves Play to Dolphin when it can't be downloaded, and is tried again at the next Play", async () => {
      latest = await split("v0.7.6");
      await make().install();
      engineAnswer = "engine_usa_v2.dll";
      failEngineDownloads = true;
      const em = make();
      expect(await em.prepareForPlay()).toMatchObject({ fallback: { reason: "updateFailed" } });
      expect(fs.existsSync(v2Of(em, "v0.7.6"))).toBe(false);
      failEngineDownloads = false;
      expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.6" });
      expect(fs.existsSync(v2Of(em, "v0.7.6"))).toBe(true);
    });

    it("is downloaded when the loader gives no answer", async () => {
      engineAnswer = null;
      latest = await split("v0.7.6");
      const em = make();
      await em.install();
      expect(engineDownloads).toBe(1);
      expect(fs.existsSync(v2Of(em, "v0.7.6"))).toBe(true);
    });

    it("isn't asked of a loader that doesn't answer --engine (its release has both engines)", async () => {
      latest = { tag: "v0.7.5", zip: await ciZip("0.7.5") };
      const em = make();
      await em.install();
      expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.5" });
      expect(await em.prepareForPlayback()).toHaveProperty("exe");
      expect(asked).toBe(0);
      expect(engineDownloads).toBe(0);
    });

    it("comes from the installed version's own release when the latest is another", async () => {
      latest = await split("v0.7.6");
      await make().install();
      older["v0.7.6"] = latest;
      // The latest is for another launcher protocol: v0.7.6 stays the one that plays.
      latest = {
        ...(await split("v0.8.0")),
        manifest: { version: "v0.8.0", brawlOnline: "0.9.0", protocol: EMISSARY_PROTOCOL + 1 },
      };
      engineAnswer = "engine_usa_v2.dll";
      const em = make();
      expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.6" });
      expect(await fs.promises.readFile(v2Of(em, "v0.7.6"), "utf8")).toBe("v2 v0.7.6");
    });

    it("isn't waited for by a replay: Dolphin plays it, the engine comes meanwhile and is linked in next time", async () => {
      latest = await split("v0.7.6");
      const first = make();
      await first.install();
      expect(await first.prepareForPlayback()).toHaveProperty("exe");
      engineAnswer = "engine_usa_v2.dll";
      const em = make();
      expect(await em.prepareForPlayback()).toHaveProperty("why");
      await until(async () => fs.existsSync(v2Of(em, "v0.7.6")) && (await em.state()).job == null);
      expect(engineDownloads).toBe(1);
      const played = await em.prepareForPlayback();
      expect(played).toHaveProperty("exe");
      expect(fs.existsSync(path.join(em.playbackRoot, "program", "engine_usa_v2.dll"))).toBe(true);
    });

    it("installs the version again when its main engine is gone", async () => {
      latest = await split("v0.7.6");
      const em = make();
      await em.install();
      await fs.promises.rm(path.join(em.root, "versions", "v0.7.6", "engine_usa.dll"));
      const before = downloads;
      expect(await em.prepareForPlay()).toMatchObject({ version: "v0.7.6" });
      expect(downloads).toBe(before + 1);
      expect(fs.existsSync(path.join(em.root, "versions", "v0.7.6", "engine_usa.dll"))).toBe(true);
    });

    it("refuses a damaged download of it and installs nothing", async () => {
      engineAnswer = "engine_usa_v2.dll";
      damageEngineDownloads = true;
      latest = await split("v0.7.6");
      const em = make();
      await expect(em.install()).rejects.toThrow(/damaged/);
      expect(fs.existsSync(path.join(em.root, "versions", "v0.7.6"))).toBe(false);
      expect((await em.state()).installed).toBeNull();
    });
  });

  it("can't be removed while the game runs", async () => {
    const em = make();
    await em.install();
    em.setRunning(true);
    await expect(em.remove()).rejects.toThrow(/Close EmissaryRecomp/);
    expect((await em.state()).status).toBe("running");
  });

  it("is unavailable on an Intel Mac", async () => {
    const em = new EmissaryRecomp({
      root: path.join(dir, "emissary-recomp"),
      platform: "darwin",
      arch: "x64",
      isoPath: () => iso,
      isoValid: () => true,
      dolphinTool: () => "x",
      fetch: fetchImpl,
    });
    const s = await em.state({ refresh: true });
    expect(s.status).toBe("unavailable");
    expect(s.supported).toBe(false);
    await expect(em.install()).rejects.toThrow(/no release for this computer/);
  });

  it("needs a newer processor on Linux without AVX2: Play and replays use Dolphin (bug report #489)", async () => {
    const em = new EmissaryRecomp({
      root: path.join(dir, "emissary-recomp"),
      platform: "linux",
      arch: "x64",
      missingCpu: ["FMA", "AVX", "AVX2"],
      isoPath: () => iso,
      isoValid: () => true,
      dolphinTool: () => "x",
      fetch: fetchImpl,
    });
    const s = await em.state({ refresh: true });
    expect(s.status).toBe("needsNewerCpu");
    expect(s.supported).toBe(false);
    expect(s.latest).toBeNull();
    expect(await em.prepareForPlay()).toEqual({ fallback: { reason: "status", status: "needsNewerCpu" } });
    expect(await em.prepareForPlayback()).toEqual({ why: "this computer's processor lacks FMA, AVX, AVX2" });
    await expect(em.install()).rejects.toThrow(/processor \(it lacks FMA, AVX, AVX2\)/);
  });
});

describe("the program in a release", () => {
  it("is Emissary.app's on macOS, or a plain WiiCompiled", async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "emissary-program-"));
    try {
      const top = path.join(dir, "EmissaryRecomp");
      const bundled = path.join(top, "Emissary.app", "Contents", "MacOS");
      fs.mkdirSync(bundled, { recursive: true });
      fs.writeFileSync(path.join(bundled, "Emissary"), "");
      fs.writeFileSync(path.join(top, "WiiCompiled"), "");
      expect(await findProgramRoot(dir, "darwin")).toEqual({
        top,
        program: path.join("Emissary.app", "Contents", "MacOS", "Emissary"),
      });
      expect(await findProgramRoot(dir, "linux")).toEqual({ top, program: "WiiCompiled" });
      fs.rmSync(path.join(top, "Emissary.app"), { recursive: true });
      expect(await findProgramRoot(dir, "darwin")).toEqual({ top, program: "WiiCompiled" });
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});

describe("release manifest and features", () => {
  it("reads manifest.json", () => {
    expect(parseManifest({ version: "v0.7.0", brawlOnline: "0.2.6", protocol: 1 })).toEqual({
      version: "v0.7.0",
      brawlOnline: "0.2.6",
      protocol: 1,
    });
    expect(parseManifest({ version: "v0.7.0", protocol: 1 })).toBeNull();
    expect(parseManifest({ version: "v0.7.0", brawlOnline: "x", protocol: "1" })).toBeNull();
    expect(parseManifest(null)).toBeNull();
  });

  it("finds the manifest asset", () => {
    const r = parseRelease(githubRelease("v0.7.0", Buffer.from("z"), true, true), "win32");
    expect(r.manifestUrl).toBe(`${DL}v0.7.0/manifest.json`);
    expect(parseRelease(githubRelease("v0.6.0", Buffer.from("z")), "win32").manifestUrl).toBeNull();
  });

  it("finds the switches across read chunks", async () => {
    const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "emissary-f-"));
    try {
      const big = Buffer.alloc(4 * 1024 * 1024 - 5, 0x41);
      await fs.promises.writeFile(
        path.join(dir, "WiiCompiled.exe"),
        Buffer.concat([big, Buffer.from("BRAWL_ONLINE_CORE..BRAWL_SD_VOLATILE_WRITES")]),
      );
      expect(await releaseFeatures(dir)).toEqual({
        readOnlyCard: true,
        core: true,
        playback: false,
        discImages: false,
        plusFamily: false,
        gameSwitch: false,
        snapshotMaker: false,
        saveContent: false,
        switchSnapshots: false,
      });
      await fs.promises.writeFile(path.join(dir, "WiiCompiled.exe"), "BRAWL_ONLINE_IPC BRAWL_SD_VOLATILE_WRITES");
      expect(await releaseFeatures(dir)).toEqual({
        readOnlyCard: true,
        core: false,
        playback: false,
        discImages: false,
        plusFamily: false,
        gameSwitch: false,
        snapshotMaker: false,
        saveContent: false,
        switchSnapshots: false,
      });
      // The switch may be in a DLL (CI's engine_usa.dll has the core).
      await fs.promises.writeFile(
        path.join(dir, "engine_usa.dll"),
        "BRAWL_ONLINE_CORE BRAWL_ONLINE_REPLAY_COMM --probe-disc",
      );
      expect(await releaseFeatures(dir)).toEqual({
        readOnlyCard: true,
        core: true,
        playback: true,
        discImages: true,
        plusFamily: false,
        gameSwitch: false,
        snapshotMaker: false,
        saveContent: false,
        switchSnapshots: false,
      });
      // A core that names a mod's build (BRAWL_ONLINE_BOOT_FILE) plays mods of Project+.
      await fs.promises.writeFile(path.join(dir, "engine_usa.dll"), "BRAWL_ONLINE_CORE BRAWL_ONLINE_BOOT_FILE");
      expect(await releaseFeatures(dir)).toEqual({
        readOnlyCard: true,
        core: true,
        playback: false,
        discImages: false,
        plusFamily: true,
        gameSwitch: false,
        snapshotMaker: false,
        saveContent: false,
        switchSnapshots: false,
      });
      // A recomp whose engine keeps game switch snapshots (its log line) plays a search of several games itself.
      await fs.promises.writeFile(
        path.join(dir, "engine_usa.dll"),
        "BRAWL_ONLINE_CORE game switch: kept a snapshot of {} at its menus ({})",
      );
      expect((await releaseFeatures(dir)).gameSwitch).toBe(true);
      // One whose window can be kept hidden (AURORA_HIDDEN_WINDOW) makes the snapshots unseen, ahead.
      await fs.promises.writeFile(path.join(dir, "WiiCompiled.exe"), "BRAWL_SD_VOLATILE_WRITES AURORA_HIDDEN_WINDOW");
      expect((await releaseFeatures(dir)).snapshotMaker).toBe(true);
      // One whose core reckons the Brawl save by its bytes (GameSwitchKept SaveStamp's format).
      await fs.promises.writeFile(path.join(dir, "engine_usa.dll"), "BRAWL_ONLINE_CORE save content {:016x}");
      expect((await releaseFeatures(dir)).saveContent).toBe(true);
      // One that keeps game switch snapshots on its own platform (off Windows, makers run only with it).
      await fs.promises.writeFile(path.join(dir, "WiiCompiled"), "BRAWL_ONLINE_CORE BRAWL_ONLINE_SWITCH_SNAPSHOTS");
      expect((await releaseFeatures(dir)).switchSnapshots).toBe(true);
      // macOS: Emissary.app/Contents/MacOS/Emissary.
      const macos = path.join(dir, "MacOS");
      await fs.promises.mkdir(macos);
      await fs.promises.writeFile(path.join(macos, "Emissary"), "BRAWL_ONLINE_CORE BRAWL_SD_VOLATILE_WRITES");
      expect(await releaseFeatures(macos)).toEqual({
        readOnlyCard: true,
        core: true,
        playback: false,
        discImages: false,
        plusFamily: false,
        gameSwitch: false,
        snapshotMaker: false,
        saveContent: false,
        switchSnapshots: false,
      });
    } finally {
      await fs.promises.rm(dir, { recursive: true, force: true });
    }
  });

  it("orders tags by their numbers", () => {
    expect(["v0.7.10", "v0.7.9", "v0.6.0"].sort(compareTags)).toEqual(["v0.6.0", "v0.7.9", "v0.7.10"]);
  });
});

describe("local releases (PPO_EMISSARY_RELEASES)", () => {
  it("serves the highest tag's assets as GitHub would", async () => {
    const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "emissary-l-"));
    try {
      for (const tag of ["v0.7.0", "v0.7.10"]) {
        await fs.promises.mkdir(path.join(dir, tag));
        await fs.promises.writeFile(path.join(dir, tag, `EmissaryRecomp-${tag}-Windows.zip`), `zip ${tag}`);
        await fs.promises.writeFile(
          path.join(dir, tag, "manifest.json"),
          JSON.stringify({ version: tag, brawlOnline: "dev", protocol: 1 }),
        );
      }
      const f = localReleasesFetch(dir);
      const release = parseRelease(await (await f(`${EMISSARY_API}/latest`)).json(), "win32");
      expect(release).toMatchObject({ version: "v0.7.10", size: "zip v0.7.10".length });
      expect(await (await f(release.url)).text()).toBe("zip v0.7.10");
      expect(await (await f(release.manifestUrl!)).json()).toMatchObject({ version: "v0.7.10" });
      expect(parseRelease(await (await f(`${EMISSARY_API}/tags/v0.7.0`)).json(), "win32").version).toBe("v0.7.0");
      expect((await f(`${EMISSARY_API}/tags/v9`)).status).toBe(404);
    } finally {
      await fs.promises.rm(dir, { recursive: true, force: true });
    }
  });
});

describe("a Linux release", () => {
  // EmissaryRecomp's Linux download as its tools/release.py makes it (EmissaryRecomp-<tag>-Linux.tar.gz:
  // one top folder EmissaryRecomp/ with WiiCompiled, Sys/, wii_bootstrap/), unpacked by the system's tar.
  let dir: string;
  beforeEach(async () => {
    dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "emissary-linux-"));
  });
  afterEach(async () => {
    await fs.promises.rm(dir, { recursive: true, force: true });
  });

  /** EmissaryRecomp `tag` for Linux, its WiiCompiled holding `program`, installed. */
  const installLinux = async (tag: string, program: string) => {
    await fs.promises.writeFile(path.join(dir, "brawl.iso"), "disc");
    const top = path.join(dir, "src", "EmissaryRecomp");
    const files: Record<string, string> = {
      WiiCompiled: program,
      "cacert.pem": "roots",
      "dsp_coef.bin": "dsp",
      "Sys/Rollback/gp-v1.json": "{}",
      "Sys/Resources/OSD_Font.ttf": "font",
      "wii_bootstrap/shared2/x": "x",
      "release.json": "{}",
    };
    for (const [name, data] of Object.entries(files)) {
      await fs.promises.mkdir(path.dirname(path.join(top, name)), { recursive: true });
      await fs.promises.writeFile(path.join(top, name), data);
    }
    const releases = path.join(dir, "releases", tag);
    await fs.promises.mkdir(releases, { recursive: true });
    const archive = path.join(releases, `EmissaryRecomp-${tag}-Linux.tar.gz`);
    await new Promise<void>((resolve, reject) =>
      execFile(systemTar(), ["-czf", archive, "-C", path.join(dir, "src"), "EmissaryRecomp"], (err) =>
        err ? reject(err) : resolve(),
      ),
    );
    await fs.promises.writeFile(
      path.join(releases, "manifest.json"),
      JSON.stringify({ version: tag, brawlOnline: "0.2.8", protocol: EMISSARY_PROTOCOL }),
    );
    const em = new EmissaryRecomp({
      root: path.join(dir, "emissary-recomp"),
      platform: "linux",
      isoPath: () => path.join(dir, "brawl.iso"),
      isoValid: () => true,
      dolphinTool: () => "dolphin-tool",
      fetch: localReleasesFetch(path.join(dir, "releases")),
      unpack: unpackArchive,
      extract: async (_tool, _iso, out, onPercent) => {
        await fs.promises.mkdir(path.join(out, "DATA", "sys"), { recursive: true });
        await fs.promises.writeFile(path.join(out, "DATA", "sys", "main.dol"), "dol");
        onPercent(100);
      },
    });
    const s = await em.install();
    return { em, s };
  };

  it("installs and plays EmissaryRecomp/WiiCompiled", async () => {
    const tag = "v0.7.0";
    const { em, s } = await installLinux(tag, "elf BRAWL_SD_VOLATILE_WRITES BRAWL_ONLINE_CORE");
    expect(s.installed).toMatchObject({ version: tag, playsOnline: true, brawlOnline: "0.2.8" });
    const version = path.join(em.root, "versions", tag);
    const exe = path.join(version, "WiiCompiled");
    expect(await em.engineForPlay()).toBe(exe);
    expect(fs.existsSync(path.join(version, "Sys", "Rollback", "gp-v1.json"))).toBe(true);
    expect(fs.existsSync(path.join(version, "wii_bootstrap", "shared2", "x"))).toBe(true);
    if (process.platform !== "win32") {
      expect(fs.statSync(exe).mode & 0o111).toBe(0o111);
    }
    // The program's portable root (portable.txt up to 4 folders above it) is ours.
    expect(fs.existsSync(path.join(em.root, "portable.txt"))).toBe(true);
  });

  // Off Windows a snapshot maker runs only where the program keeps game switch snapshots on its platform: before,
  // one booted the game hidden, kept nothing and was ended 2 minutes later, every hour (a Dock icon on macOS).
  it("makes no game switch snapshots unless the program keeps them on its platform", async () => {
    const program = "elf BRAWL_SD_VOLATILE_WRITES BRAWL_ONLINE_CORE AURORA_HIDDEN_WINDOW";
    const { em } = await installLinux("v0.7.18", program);
    expect(await em.prepareForSnapshotMaker()).toEqual({
      why: "v0.7.18 keeps no game switch snapshots on this computer",
    });
  });

  it("makes game switch snapshots with a program that keeps them on its platform", async () => {
    const program = "elf BRAWL_SD_VOLATILE_WRITES BRAWL_ONLINE_CORE AURORA_HIDDEN_WINDOW BRAWL_ONLINE_SWITCH_SNAPSHOTS";
    const { em } = await installLinux("v0.7.19", program);
    const prepared = await em.prepareForSnapshotMaker();
    expect(prepared).toMatchObject({ version: "v0.7.19" });
    expect("exe" in prepared && path.basename(prepared.exe)).toBe("WiiCompiled");
  });
});

describe("the snapshot maker's app on macOS", () => {
  const PLIST = `<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>Emissary</string>
</dict>
</plist>
`;

  it("declares itself a background app in its own Info.plist, never the installed app's", async () => {
    const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "emissary-bg-"));
    try {
      const installed = path.join(dir, "versions", "v0.7.19", "Emissary.app", "Contents");
      const maker = path.join(dir, "snapshot-maker", "program", "Emissary.app", "Contents");
      for (const c of [installed, maker]) {
        await fs.promises.mkdir(path.join(c, "MacOS"), { recursive: true });
      }
      await fs.promises.writeFile(path.join(installed, "Info.plist"), PLIST);
      await fs.promises.writeFile(path.join(installed, "MacOS", "Emissary"), "program");
      // The maker's copy is links (linkProgram).
      await fs.promises.link(path.join(installed, "Info.plist"), path.join(maker, "Info.plist"));
      await fs.promises.link(path.join(installed, "MacOS", "Emissary"), path.join(maker, "MacOS", "Emissary"));

      await backgroundApp(path.join(maker, "MacOS", "Emissary"));
      const made = await fs.promises.readFile(path.join(maker, "Info.plist"), "utf8");
      expect(made).toContain("<dict>\n  <key>LSUIElement</key><true/>\n  <key>CFBundleExecutable</key>");
      expect(await fs.promises.readFile(path.join(installed, "Info.plist"), "utf8")).toBe(PLIST);
      // Again (the next maker): unchanged.
      await backgroundApp(path.join(maker, "MacOS", "Emissary"));
      expect(await fs.promises.readFile(path.join(maker, "Info.plist"), "utf8")).toBe(made);
      // A bare program has no app to change.
      await backgroundApp(path.join(dir, "snapshot-maker", "program", "WiiCompiled"));
    } finally {
      await fs.promises.rm(dir, { recursive: true, force: true });
    }
  });
});

describe("the playback program's UserData", () => {
  let tmp: string;
  beforeEach(async () => {
    tmp = await fs.promises.mkdtemp(path.join(os.tmpdir(), "emissary-pb-"));
  });
  afterEach(async () => {
    await fs.promises.rm(tmp, { recursive: true, force: true });
  });

  it("starts from Play's settings, shader caches and texture packs", async () => {
    const play = path.join(tmp, "UserData");
    const pb = path.join(tmp, "playback", "UserData");
    await fs.promises.mkdir(path.join(play, "Cache"), { recursive: true });
    await fs.promises.mkdir(path.join(play, "texture_replacements", "Load"), { recursive: true });
    await fs.promises.writeFile(path.join(play, "Config.toml"), "[video]\nscale = 4.5\n");
    await fs.promises.writeFile(path.join(play, "Cache", "pipeline_cache.bin"), "play's");
    await seedPlaybackUserData(play, pb);
    expect(await fs.promises.readFile(path.join(pb, "Config.toml"), "utf8")).toBe("[video]\nscale = 4.5\n");
    expect(await fs.promises.readFile(path.join(pb, "Cache", "pipeline_cache.bin"), "utf8")).toBe("play's");
    expect((await fs.promises.lstat(path.join(pb, "texture_replacements"))).isSymbolicLink()).toBe(true);
    expect(fs.existsSync(path.join(pb, "texture_replacements", "Load"))).toBe(true);

    // Its own newer cache stays; Play's settings are taken again.
    const own = path.join(pb, "Cache", "pipeline_cache.bin");
    await fs.promises.writeFile(own, "playback's, newer");
    const later = new Date(Date.now() + 60_000);
    await fs.promises.utimes(own, later, later);
    await fs.promises.writeFile(path.join(play, "Config.toml"), "[video]\nscale = 2\n");
    await seedPlaybackUserData(play, pb);
    expect(await fs.promises.readFile(own, "utf8")).toBe("playback's, newer");
    expect(await fs.promises.readFile(path.join(pb, "Config.toml"), "utf8")).toBe("[video]\nscale = 2\n");

    // The link goes, never Play's texture packs.
    await unlinkShared(pb);
    expect(fs.existsSync(path.join(pb, "texture_replacements"))).toBe(false);
    expect(fs.existsSync(path.join(play, "texture_replacements", "Load"))).toBe(true);
  });
});

describe("configIniOverrides", () => {
  it("takes the -C settings of the ini files the core reads and leaves the rest", () => {
    expect(
      configIniOverrides([
        "-C",
        "Dolphin.Online.MatchmakingHost=192.168.0.226",
        "-C",
        "Dolphin.Online.AccountsUrl=http://192.168.0.226:18080",
        "-C",
        "Logger.Options.WriteToFile=True",
        "--harness-port",
        "5000",
        "-C",
        "SYSCONF.IPL.AR=True",
      ]),
    ).toEqual([
      { file: "Dolphin.ini", section: "Online", key: "MatchmakingHost", value: "192.168.0.226" },
      { file: "Dolphin.ini", section: "Online", key: "AccountsUrl", value: "http://192.168.0.226:18080" },
      { file: "Logger.ini", section: "Options", key: "WriteToFile", value: "True" },
    ]);
  });
});
