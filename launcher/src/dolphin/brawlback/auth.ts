// Brawlback's sign-in: its accounts are WorkOS AuthKit ones, signed in to in the browser. As its own
// client does (src-tauri/src/lib.rs authenticate_with_workos_blocking): a PKCE authorization
// request with a redirect to a one-time listener on this computer, whose code Brawlback's server
// then trades for a session (server_api.ts createSession).

import { createHash, randomBytes } from "crypto";
import http from "http";
import type { AddressInfo } from "net";

const WORKOS_AUTHORIZE_URL = "https://api.workos.com/user_management/authorize";
/** Brawlback's public client id at WorkOS (the one its client ships with). */
export const BRAWLBACK_WORKOS_CLIENT_ID = "client_01M5CREEBWWMBRPJMWK3DYD7Z5";
/** How long the browser has. */
export const SIGN_IN_TIMEOUT_MS = 180_000;

export class SignInCancelled extends Error {
  constructor() {
    super("Cancelled");
  }
}

export type SignInResult = { code: string; codeVerifier: string };

const urlToken = (bytes: number) => randomBytes(bytes).toString("base64url");

export function authorizeUrl(opts: {
  mode: "sign-in" | "sign-up";
  redirectUri: string;
  state: string;
  challenge: string;
  clientId?: string;
}): string {
  const url = new URL(WORKOS_AUTHORIZE_URL);
  url.searchParams.set("response_type", "code");
  url.searchParams.set("client_id", opts.clientId ?? BRAWLBACK_WORKOS_CLIENT_ID);
  url.searchParams.set("redirect_uri", opts.redirectUri);
  url.searchParams.set("provider", "authkit");
  url.searchParams.set("screen_hint", opts.mode);
  url.searchParams.set("prompt", "login");
  url.searchParams.set("max_age", "0");
  url.searchParams.set("state", opts.state);
  url.searchParams.set("code_challenge", opts.challenge);
  url.searchParams.set("code_challenge_method", "S256");
  return url.toString();
}

/** What the listener makes of the browser's request: the code, an error, or not the callback. */
export function readCallback(requestUrl: string, state: string): { code: string } | { error: string } | null {
  let url: URL;
  try {
    url = new URL(requestUrl, "http://127.0.0.1");
  } catch {
    return null;
  }
  if (url.pathname !== "/auth/callback") {
    return null;
  }
  if (url.searchParams.get("state") !== state) {
    return { error: "The sign-in answer was not for this request" };
  }
  const error = url.searchParams.get("error_description") ?? url.searchParams.get("error");
  if (error) {
    return { error };
  }
  const code = url.searchParams.get("code");
  return code ? { code } : { error: "The sign-in answer had no code" };
}

/**
 * Opens the sign-in page (`openUrl`) and waits for the browser to come back to the listener.
 * Rejects with SignInCancelled when `signal` aborts, and after SIGN_IN_TIMEOUT_MS.
 */
export async function signInWithBrowser(opts: {
  mode: "sign-in" | "sign-up";
  openUrl: (url: string) => Promise<void> | void;
  signal?: AbortSignal;
  timeoutMs?: number;
  /** Brawlback's client id at WorkOS, when its release names another than the one known here. */
  clientId?: string;
  /** The page the browser shows once the launcher has the answer. */
  page?: (ok: boolean) => string;
}): Promise<SignInResult> {
  const state = urlToken(32);
  const codeVerifier = urlToken(48);
  const challenge = createHash("sha256").update(codeVerifier).digest("base64url");
  const page =
    opts.page ??
    ((ok: boolean) =>
      ok
        ? "Authentication complete. You can return to the launcher."
        : "Authentication failed. You can return to the launcher.");

  const server = http.createServer();
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const { port } = server.address() as AddressInfo;
  const redirectUri = `http://127.0.0.1:${port}/auth/callback`;

  let timer: ReturnType<typeof setTimeout> | undefined;
  let abort: (() => void) | undefined;
  try {
    return await new Promise<SignInResult>((resolve, reject) => {
      timer = setTimeout(() => reject(new Error("Authentication timed out")), opts.timeoutMs ?? SIGN_IN_TIMEOUT_MS);
      abort = () => reject(new SignInCancelled());
      if (opts.signal?.aborted) {
        abort();
        return;
      }
      opts.signal?.addEventListener("abort", abort, { once: true });
      server.on("request", (request, response) => {
        const answer = readCallback(request.url ?? "", state);
        if (!answer) {
          response.writeHead(404).end();
          return;
        }
        const ok = "code" in answer;
        const body = page(ok);
        response.writeHead(200, {
          "Content-Type": "text/plain; charset=utf-8",
          "Content-Length": Buffer.byteLength(body),
          Connection: "close",
        });
        response.end(body);
        if (ok) {
          resolve({ code: answer.code, codeVerifier });
        } else {
          reject(new Error(answer.error));
        }
      });
      Promise.resolve(
        opts.openUrl(
          authorizeUrl({
            mode: opts.mode,
            redirectUri,
            state,
            challenge,
            ...(opts.clientId ? { clientId: opts.clientId } : {}),
          }),
        ),
      ).catch(reject);
    });
  } finally {
    clearTimeout(timer);
    if (abort) {
      opts.signal?.removeEventListener("abort", abort);
    }
    server.close();
    server.closeAllConnections?.();
  }
}
