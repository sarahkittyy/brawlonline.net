import { describe, expect, it } from "vitest";

import { checkedSettings, latestRelease, releaseSettings } from "./install";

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
  it("is found on its release page when GitHub's API has answered too often", async () => {
    const fetchFn = (async (input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
      const url = String(input);
      if (url.startsWith("https://api.github.com/")) {
        return new Response("rate limited", { status: 403 });
      }
      expect(init?.redirect).toBe("manual");
      return new Response(null, {
        status: 302,
        headers: { location: "https://github.com/Brawlback-Team/brawlback-client/releases/tag/v1.0.1" },
      });
    }) as typeof fetch;
    expect(await latestRelease("Brawlback-Windows.zip", fetchFn)).toEqual({
      version: "v1.0.1",
      url: "https://github.com/Brawlback-Team/brawlback-client/releases/download/v1.0.1/Brawlback-Windows.zip",
      size: 0,
    });
  });
});
