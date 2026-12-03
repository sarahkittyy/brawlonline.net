import { describe, expect, it } from "vitest";

import { checkedSettings, isReleaseAsset, latestRelease, platformPackage, releaseSettings } from "./install";

describe("what a Brawlback release's own client is built with", () => {
  const source: Record<string, string> = {
    "src-tauri/resources/project-plus-sd.json": JSON.stringify({
      name: "the supported Project+ SD card",
      size_bytes: 2097152000,
      sha256: "C0BB317AC40E50AB5FB30B0AF42CFA292226088C7C8C016B330417DCF5C7043A",
    }),
    "src/app-model.ts":
      'export const defaultSettings: ClientSettings = {\n  serverUrl: import.meta.env?.VITE_BRAWLBACK_SERVER_URL?.trim() || "wss://play.brawlback.gg",\n  settingsDefaultsVersion: 3,\n',
    "src-tauri/src/lib.rs":
      'const WORKOS_CLIENT_ID: &str = match option_env!("BRAWLBACK_WORKOS_CLIENT_ID") {\n    Some(value) => value,\n    None => "client_01NEWCLIENT00000000000000",\n};',
  };
  const fetchOf = (files: Record<string, string>) =>
    (async (input: Parameters<typeof fetch>[0]) => {
      const url = String(input);
      expect(url.startsWith("https://raw.githubusercontent.com/Brawlback-Team/brawlback-client/v1.2.0/")).toBe(true);
      const text = files[url.split("/v1.2.0/")[1]];
      return text === undefined ? new Response("", { status: 404 }) : new Response(text);
    }) as typeof fetch;

  it("is read from its source at the release's tag: the server, the sign-in client and the card", async () => {
    expect(await releaseSettings("v1.2.0", fetchOf(source))).toEqual({
      serverUrl: "wss://play.brawlback.gg",
      workosClientId: "client_01NEWCLIENT00000000000000",
      card: { bytes: 2097152000, sha256: "c0bb317ac40e50ab5fb30b0af42cfa292226088c7c8c016b330417dcf5c7043a" },
    });
  });

  it("leaves out what it can't read, and what is not a secure address, a client id or a card", async () => {
    expect(await releaseSettings("v1.2.0", fetchOf({}))).toEqual({ serverUrl: null, workosClientId: null, card: null });
    expect(
      await releaseSettings(
        "v1.2.0",
        fetchOf({
          "src/app-model.ts": 'serverUrl: "wss://user:pw@evil.example"',
          "src-tauri/resources/project-plus-sd.json": '{"size_bytes": -1, "sha256": "zz"}',
          "src-tauri/src/lib.rs": "nothing here",
        }),
      ),
    ).toEqual({ serverUrl: null, workosClientId: null, card: null });
    expect(checkedSettings({ serverUrl: "ws://15.204.91.26", workosClientId: "client_x", card: null })).toEqual({
      serverUrl: null,
      workosClientId: null,
      card: null,
    });
    expect(checkedSettings({ serverUrl: "wss://15.204.91.26/" }).serverUrl).toBe("wss://15.204.91.26");
  });
});

describe("Brawlback's latest release", () => {
  const windows = platformPackage("win32", "x64")!;
  const linux = platformPackage("linux", "x64")!;
  const download = "https://github.com/Brawlback-Team/brawlback-client/releases/download";

  it("knows each release's download by its name (v1.0.0's, and v1.0.1's on)", () => {
    expect(isReleaseAsset(windows, "Brawlback-Windows.zip")).toBe(true);
    expect(isReleaseAsset(windows, "Brawlback-1.0.1-windows-x86_64-portable.zip")).toBe(true);
    expect(isReleaseAsset(windows, "Brawlback-1.0.1-linux-x86_64-portable.zip")).toBe(false);
    expect(isReleaseAsset(windows, "Brawlback-1.0.1-macos-x86_64-portable.zip")).toBe(false);
    expect(isReleaseAsset(windows, "SHA256SUMS")).toBe(false);
    expect(isReleaseAsset(linux, "Brawlback-Linux.zip")).toBe(true);
    expect(isReleaseAsset(linux, "Brawlback-1.0.1-linux-x86_64-portable.zip")).toBe(true);
  });

  it("is v1.0.1's download for this computer as GitHub's API lists it", async () => {
    const assets = ["windows", "linux", "macos"].map((platform, index) => ({
      name: `Brawlback-1.0.1-${platform}-x86_64-portable.zip`,
      size: 100 + index,
      browser_download_url: `${download}/v1.0.1/Brawlback-1.0.1-${platform}-x86_64-portable.zip`,
    }));
    const fetchFn = (async () =>
      new Response(
        JSON.stringify({ tag_name: "v1.0.1", assets: [...assets, { name: "SHA256SUMS", size: 326 }] }),
      )) as unknown as typeof fetch;
    expect(await latestRelease(linux, fetchFn)).toEqual({
      version: "v1.0.1",
      url: `${download}/v1.0.1/Brawlback-1.0.1-linux-x86_64-portable.zip`,
      size: 101,
    });
  });

  /** GitHub with its API refusing: the release page says the tag, `sums` is the release's SHA256SUMS. */
  const rateLimited = (tag: string, sums: string | null) =>
    (async (input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
      const url = String(input);
      if (url.startsWith("https://api.github.com/")) {
        return new Response("rate limited", { status: 403 });
      }
      if (url === `${download}/${tag}/SHA256SUMS`) {
        return sums === null ? new Response("Not Found", { status: 404 }) : new Response(sums);
      }
      expect(init?.redirect).toBe("manual");
      return new Response(null, {
        status: 302,
        headers: { location: `https://github.com/Brawlback-Team/brawlback-client/releases/tag/${tag}` },
      });
    }) as typeof fetch;

  it("is found on its release page and in its SHA256SUMS when GitHub's API has answered too often", async () => {
    const sums = [
      "967ac2aefb77031a6ad8cfdd42a57ba2103e687b11da6686f19270d1733b8724  Brawlback-1.0.2-windows-x86_64-portable.zip",
      "c7725b9a919efc648b5c5a0fab9625f514b6985ed4d0eaff3b2cb51ffb7940d4  Brawlback-1.0.2-linux-x86_64-portable.zip",
      "",
    ].join("\n");
    expect(await latestRelease(windows, rateLimited("v1.0.2", sums))).toEqual({
      version: "v1.0.2",
      url: `${download}/v1.0.2/Brawlback-1.0.2-windows-x86_64-portable.zip`,
      size: 0,
    });
  });

  it("has its download's name guessed when the release has no SHA256SUMS", async () => {
    expect((await latestRelease(windows, rateLimited("v1.0.1", null))).url).toBe(
      `${download}/v1.0.1/Brawlback-1.0.1-windows-x86_64-portable.zip`,
    );
    expect((await latestRelease(windows, rateLimited("v1.0.0", null))).url).toBe(
      `${download}/v1.0.0/Brawlback-Windows.zip`,
    );
  });
});
