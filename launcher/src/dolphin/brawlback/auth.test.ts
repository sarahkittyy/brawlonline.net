import { createHash } from "crypto";
import { describe, expect, it } from "vitest";

import { authorizeUrl, readCallback, SignInCancelled, signInWithBrowser } from "./auth";
import { summarize } from "./peer_ping";
import { accountFrom, httpBase } from "./server_api";
import { decodeFrames, encodeFrame } from "./ws_client";

describe("Brawlback's sign-in", () => {
  it("asks WorkOS for a fresh sign-in with a PKCE challenge, as Brawlback's client does", () => {
    const url = new URL(
      authorizeUrl({ mode: "sign-up", redirectUri: "http://127.0.0.1:8484/auth/callback", state: "s", challenge: "c" }),
    );
    expect(url.origin + url.pathname).toBe("https://api.workos.com/user_management/authorize");
    expect(Object.fromEntries(url.searchParams)).toEqual({
      response_type: "code",
      client_id: "client_01M5CREEBWWMBRPJMWK3DYD7Z5",
      redirect_uri: "http://127.0.0.1:8484/auth/callback",
      provider: "authkit",
      screen_hint: "sign-up",
      prompt: "login",
      max_age: "0",
      state: "s",
      code_challenge: "c",
      code_challenge_method: "S256",
    });
  });

  it("takes the code only from its own callback", () => {
    expect(readCallback("/auth/callback?state=s&code=abc", "s")).toEqual({ code: "abc" });
    expect(readCallback("/auth/callback?state=other&code=abc", "s")).toHaveProperty("error");
    expect(readCallback("/auth/callback?state=s&error=access_denied&error_description=No", "s")).toEqual({
      error: "No",
    });
    expect(readCallback("/auth/callback?state=s", "s")).toHaveProperty("error");
    expect(readCallback("/favicon.ico", "s")).toBeNull();
  });

  it("waits for the browser to come back, and hands out the code with its verifier", async () => {
    let opened = "";
    const result = await signInWithBrowser({
      mode: "sign-in",
      openUrl: async (url) => {
        opened = url;
        const asked = new URL(url);
        const redirect = new URL(asked.searchParams.get("redirect_uri")!);
        expect(redirect.hostname).toBe("127.0.0.1");
        // A stray request first: it is not the answer.
        expect((await fetch(new URL("/favicon.ico", redirect))).status).toBe(404);
        redirect.searchParams.set("state", asked.searchParams.get("state")!);
        redirect.searchParams.set("code", "the-code");
        expect(await (await fetch(redirect)).text()).toMatch(/complete/i);
      },
    });
    expect(result.code).toBe("the-code");
    const challenge = new URL(opened).searchParams.get("code_challenge");
    expect(createHash("sha256").update(result.codeVerifier).digest("base64url")).toBe(challenge);
  });

  it("fails on the sign-in page's error, on cancel, and when nobody comes back", async () => {
    await expect(
      signInWithBrowser({
        mode: "sign-in",
        openUrl: async (url) => {
          const asked = new URL(url);
          const redirect = new URL(asked.searchParams.get("redirect_uri")!);
          redirect.searchParams.set("state", asked.searchParams.get("state")!);
          redirect.searchParams.set("error", "access_denied");
          await fetch(redirect);
        },
      }),
    ).rejects.toThrow("access_denied");
    const abort = new AbortController();
    const waiting = signInWithBrowser({ mode: "sign-in", openUrl: () => undefined, signal: abort.signal });
    setTimeout(() => abort.abort(), 20);
    await expect(waiting).rejects.toBeInstanceOf(SignInCancelled);
    await expect(signInWithBrowser({ mode: "sign-in", openUrl: () => undefined, timeoutMs: 30 })).rejects.toThrow(
      /timed out/,
    );
  });
});

describe("Brawlback's server address and accounts", () => {
  it("is reached over TLS, plain only on this computer", () => {
    expect(httpBase("wss://15.204.91.26")).toBe("https://15.204.91.26");
    expect(httpBase("wss://15.204.91.26/path?x=1")).toBe("https://15.204.91.26");
    expect(httpBase("ws://127.0.0.1:18590")).toBe("http://127.0.0.1:18590");
    expect(() => httpBase("ws://example.com")).toThrow();
  });

  it("reads an account as the server sends it", () => {
    expect(
      accountFrom({ id: "u1", username: "sara", display_name: "Sara", avatar_url: "https://gravatar.com/a.png" }),
    ).toEqual({ id: "u1", username: "sara", displayName: "Sara", avatarUrl: "https://gravatar.com/a.png" });
    expect(accountFrom({ id: "u1", username: "sara", avatar_url: "https://example.com/track.png" })).toEqual({
      id: "u1",
      username: "sara",
      displayName: "sara",
      avatarUrl: null,
    });
    expect(() => accountFrom({ username: "sara" })).toThrow();
  });
});

describe("WebSocket frames", () => {
  it("come back as they were sent, masked or not, short or long, also in pieces", () => {
    for (const length of [0, 5, 125, 126, 70_000]) {
      const payload = Buffer.alloc(length, 0x61);
      for (const mask of [true, false]) {
        const frame = encodeFrame(0x1, payload, mask);
        const { frames, rest } = decodeFrames(Buffer.concat([frame, frame.subarray(0, 1)]));
        expect(frames).toHaveLength(1);
        expect(frames[0]).toMatchObject({ fin: true, opcode: 1 });
        expect(frames[0].payload.equals(payload)).toBe(true);
        expect(rest.length).toBe(1);
        expect(decodeFrames(frame.subarray(0, frame.length - 1)).frames).toHaveLength(0);
      }
    }
  });

  it("refuses a frame that claims to be huge", () => {
    const header = Buffer.alloc(10);
    header[0] = 0x81;
    header[1] = 127;
    header.writeBigUInt64BE(BigInt(1) << BigInt(40), 2);
    expect(() => decodeFrames(header)).toThrow();
  });
});

describe("the connection check's numbers", () => {
  it("are the median, the mean step between pings and the share lost, as Brawlback's client counts them", () => {
    const samples = new Map([
      [
        "peer",
        [
          { nonce: 1, micros: 30_400 },
          { nonce: 2, micros: 34_600 },
          { nonce: 4, micros: 31_000 },
        ],
      ],
    ]);
    // Median of 30.4, 31.0, 34.6 ms; steps 4.2 and 3.6 ms; 7 of 10 lost.
    expect(summarize(samples, 10)).toEqual({ pingMs: 31, jitterMs: 4, lossPercent: 70 });
  });
});
