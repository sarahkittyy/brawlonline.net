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

const WARM_UP_PATH = "/reachable";
/** How long the listener keeps an idle connection open: longer than any browser keeps its end. */
const KEEP_ALIVE_MS = 10 * 60_000;

const START_PATH = "/auth/start";

type ListenerAnswer = { page: string } | { redirect: string };

/** How often the listener is tried from this computer until a try gets through. */
const WARM_UP_EVERY_MS = 2000;
/** One try's own limit: Windows gives a connection that is never answered 21 seconds. */
const WARM_UP_TRY_MS = 25_000;
/** After this long without one try getting through, the listener is left alone. */
const WARM_UP_GIVE_UP_MS = 10 * 60_000;
/** How long a sign-in waits for the listener to be reachable before it opens the browser anyway. */
export const WARM_UP_WAIT_MS = 150_000;

/**
 * The listener the browser comes back to, and whether it can be reached at all.
 *
 * Sarah's board, 2026-12-02: "staging isnt connecting my account when i auth. stuck on connect acc".
 * Her PC keeps connections away from a program it has not seen before for its first minutes: each
 * one hangs 21 seconds and fails (measured on the freshly built staging launcher: the first five
 * connections to this listener, 105 seconds in all; then every one gets through, to this listener
 * and to any later one of the same launcher). The browser's way back from the sign-in is such a
 * connection, so a sign-in in the launcher's first minutes hung in the browser and never arrived.
 * Whatever does it (security software inspecting a new program), a launcher is new after every
 * update, on any PC that has the same.
 *
 * So the listener is not made for one sign-in at the moment of the click: the launcher opens it
 * once, when it starts, and tries it from this computer until a connection gets through (`ready`).
 * A sign-in opens the browser only then. By the time a player has found Connect account the wait
 * is usually over; a sign-in right after the start waits for it, with the spinner it has anyway.
 */
export class SignInListener {
  private server: http.Server | null = null;
  private opening: Promise<number> | null = null;
  private port = 0;
  private reached = false;
  private warming: Promise<boolean> | null = null;
  private closed = false;
  private handler: ((url: string) => ListenerAnswer | null) | null = null;
  private openedAt = 0;

  constructor(private readonly log: (message: string) => void = () => undefined) {}

  /** Starts listening (once). Resolves with the port. */
  open(): Promise<number> {
    this.opening ??= new Promise<number>((resolve, reject) => {
      const server = http.createServer((request, response) => this.answer(request, response));
      server.once("error", reject);
      // The browser keeps the connection it first makes and comes back on it (see signInWithBrowser).
      server.keepAliveTimeout = KEEP_ALIVE_MS;
      server.listen(0, "127.0.0.1", () => {
        this.server = server;
        this.port = (server.address() as AddressInfo).port;
        this.openedAt = Date.now();
        resolve(this.port);
      });
    });
    return this.opening;
  }

  get redirectUri(): string {
    return `http://127.0.0.1:${this.port}/auth/callback`;
  }

  private answer(request: http.IncomingMessage, response: http.ServerResponse): void {
    const url = request.url ?? "";
    if (url === WARM_UP_PATH) {
      response.writeHead(204, { Connection: "close" }).end();
      return;
    }
    const answer = this.handler?.(url) ?? null;
    if (answer === null) {
      // The browser's own asks (its icon), and an answer nobody waits for.
      response.writeHead(404, { "Content-Length": 0 }).end();
      return;
    }
    if ("redirect" in answer) {
      response.writeHead(302, { Location: answer.redirect, "Content-Length": 0, "Cache-Control": "no-store" }).end();
      return;
    }
    response.writeHead(200, {
      "Content-Type": "text/plain; charset=utf-8",
      "Content-Length": Buffer.byteLength(answer.page),
      "Cache-Control": "no-store",
    });
    response.end(answer.page);
  }

  /**
   * Hands the browser's requests to one sign-in until the function it returns is called. `take`
   * gives what to answer a request it takes as its own (a page, or where to send the browser), or
   * null for one that is not.
   */
  attach(take: (url: string) => ListenerAnswer | null): () => void {
    this.handler = take;
    return () => {
      if (this.handler === take) {
        this.handler = null;
      }
    };
  }

  /** One connection to the listener from this computer; resolves whether it got through. */
  private tryOnce(): Promise<boolean> {
    return new Promise<boolean>((resolve) => {
      const request = http.get(
        { host: "127.0.0.1", port: this.port, path: WARM_UP_PATH, agent: false, timeout: WARM_UP_TRY_MS },
        (response) => {
          response.resume();
          resolve(true);
        },
      );
      request.on("timeout", () => request.destroy(new Error("timed out")));
      request.on("error", () => resolve(false));
    });
  }

  /**
   * Resolves true once a connection from this computer has got through to the listener, false when
   * none has within `maxMs` (or the wait was aborted). The tries go on in the background either way.
   */
  async ready(maxMs = WARM_UP_WAIT_MS, signal?: AbortSignal): Promise<boolean> {
    await this.open();
    if (this.reached) {
      return true;
    }
    this.warming ??= new Promise<boolean>((resolve) => {
      const started = Date.now();
      let tries = 0;
      const stop = (ok: boolean) => {
        clearInterval(timer);
        resolve(ok);
      };
      const next = () => {
        if (this.reached || this.closed) {
          return;
        }
        if (Date.now() - started > WARM_UP_GIVE_UP_MS) {
          this.log(`Brawlback's sign-in: no connection got through to the listener in ${tries} tries; giving up`);
          stop(false);
          return;
        }
        tries++;
        void this.tryOnce().then((ok) => {
          if (ok && !this.reached) {
            this.reached = true;
            const waited = Math.round((Date.now() - this.openedAt) / 1000);
            // Said only when it took a while: on most computers the first try gets through at once.
            if (tries > 1 || waited >= 3) {
              this.log(`Brawlback's sign-in: the listener can be reached (${waited} s after it opened, try ${tries})`);
            }
            stop(true);
          }
        });
      };
      const timer = setInterval(next, WARM_UP_EVERY_MS);
      next();
    });
    let timer: ReturnType<typeof setTimeout> | undefined;
    let aborted: (() => void) | undefined;
    try {
      return await Promise.race([
        this.warming,
        new Promise<boolean>((resolve) => {
          timer = setTimeout(() => resolve(false), maxMs);
          aborted = () => resolve(false);
          signal?.addEventListener("abort", aborted, { once: true });
        }),
      ]);
    } finally {
      clearTimeout(timer);
      if (aborted) {
        signal?.removeEventListener("abort", aborted);
      }
    }
  }

  close(): void {
    this.closed = true;
    this.server?.close();
    this.server?.closeAllConnections?.();
    this.server = null;
  }
}

/**
 * Opens the sign-in page (`openUrl`) and waits for the browser to come back to the listener.
 * Rejects with SignInCancelled when `signal` aborts, and after SIGN_IN_TIMEOUT_MS.
 *
 * The browser is not sent to the sign-in page directly but to the listener (`/auth/start`), which
 * sends it on. So the browser has a connection to the listener before the player signs in, and it
 * comes back on that connection (browsers keep one open for a minute or two: Firefox 115 s) instead
 * of having to make a new one at the end, which is the moment a connection that does not get
 * through loses the whole sign-in (tried with Firefox: the answer came on the same connection 40 s
 * later). And a browser that can't reach the launcher at all shows so at once, not after the
 * player has signed in.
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
  /** The launcher's own listener, open since its start; without one, a listener for this sign-in alone. */
  listener?: SignInListener;
  /** How long to wait for the listener to be reachable before the browser is opened anyway. */
  warmUpMs?: number;
  /**
   * Each step, for the launcher's log: a sign-in that never comes back leaves nothing else to go by.
   * Never the code or the state.
   */
  log?: (message: string) => void;
}): Promise<SignInResult> {
  const state = urlToken(32);
  const start = urlToken(16);
  const codeVerifier = urlToken(48);
  const challenge = createHash("sha256").update(codeVerifier).digest("base64url");
  const page =
    opts.page ??
    ((ok: boolean) =>
      ok
        ? "Authentication complete. You can return to the launcher."
        : "Authentication failed. You can return to the launcher.");
  const log = opts.log ?? (() => undefined);
  const started = Date.now();
  const since = () => `${Math.round((Date.now() - started) / 1000)} s`;

  const listener = opts.listener ?? new SignInListener(log);
  await listener.open();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let abort: (() => void) | undefined;
  let release: (() => void) | undefined;
  let requests = 0;
  try {
    // The browser is opened once its way back works: see SignInListener.
    if (opts.signal?.aborted) {
      throw new SignInCancelled();
    }
    if (!(await listener.ready(opts.warmUpMs ?? WARM_UP_WAIT_MS, opts.signal))) {
      if (opts.signal?.aborted) {
        log(`Brawlback's sign-in: cancelled after ${since()}, before the browser was opened`);
        throw new SignInCancelled();
      }
      log(
        `Brawlback's sign-in: the listener could not be reached from this computer in ${since()}; opening the page anyway`,
      );
    }
    const redirectUri = listener.redirectUri;
    log(`Brawlback's sign-in: the browser is opened on the listener, to come back to ${redirectUri}`);
    const authorize = authorizeUrl({
      mode: opts.mode,
      redirectUri,
      state,
      challenge,
      ...(opts.clientId ? { clientId: opts.clientId } : {}),
    });
    return await new Promise<SignInResult>((resolve, reject) => {
      timer = setTimeout(() => {
        log(`Brawlback's sign-in: the browser never came back (${since()}, ${requests} request(s) to the listener)`);
        reject(new Error("Authentication timed out"));
      }, opts.timeoutMs ?? SIGN_IN_TIMEOUT_MS);
      abort = () => {
        log(`Brawlback's sign-in: cancelled after ${since()}, the browser had not come back (${requests} request(s))`);
        reject(new SignInCancelled());
      };
      if (opts.signal?.aborted) {
        abort();
        return;
      }
      opts.signal?.addEventListener("abort", abort, { once: true });
      release = listener.attach((url) => {
        requests++;
        if (url === `${START_PATH}?n=${start}`) {
          log(`Brawlback's sign-in: the browser reached the listener after ${since()} and goes on to the sign-in page`);
          return { redirect: authorize };
        }
        const answer = readCallback(url, state);
        if (!answer) {
          log(`Brawlback's sign-in: the listener was asked for ${url.split("?")[0]}, not the answer`);
          return null;
        }
        const ok = "code" in answer;
        log(
          ok
            ? `Brawlback's sign-in: the browser came back with a code after ${since()}`
            : `Brawlback's sign-in: the browser came back after ${since()} with: ${answer.error}`,
        );
        if (ok) {
          resolve({ code: answer.code, codeVerifier });
        } else {
          reject(new Error(answer.error));
        }
        return { page: page(ok) };
      });
      Promise.resolve(opts.openUrl(`http://127.0.0.1:${new URL(redirectUri).port}${START_PATH}?n=${start}`)).catch(
        reject,
      );
    });
  } finally {
    clearTimeout(timer);
    if (abort) {
      opts.signal?.removeEventListener("abort", abort);
    }
    release?.();
    if (!opts.listener) {
      listener.close();
    }
  }
}
