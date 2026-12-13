// Brawlback's server over HTTP (its client's src/api.ts): the session made from a sign-in code,
// the profile, and the one-use ticket a WebSocket connection is opened with.

import type { BrawlbackAccount } from "./types";

/**
 * Brawlback's production server (its client's default `serverUrl` since v1.0.3; wss://15.204.91.26
 * before, gone since). Only when neither the installed nor the latest release's could be read.
 */
export const BRAWLBACK_SERVER = "wss://mm.brawlback.gg";

type Fetch = typeof fetch;

/** The session is no longer valid: the player has to sign in again. */
export class BrawlbackSignedOut extends Error {}

export type BrawlbackSession = { token: string; account: BrawlbackAccount };

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** `https://host` for a `wss://host` server address. Plain http only for this computer. */
export function httpBase(serverUrl: string): string {
  const url = new URL(serverUrl);
  const local = url.hostname === "127.0.0.1" || url.hostname === "localhost";
  if (url.protocol === "wss:" || url.protocol === "https:") {
    url.protocol = "https:";
  } else if ((url.protocol === "ws:" || url.protocol === "http:") && local) {
    url.protocol = "http:";
  } else {
    throw new Error("Brawlback's server address must be secure (wss://)");
  }
  url.pathname = "";
  url.search = "";
  url.hash = "";
  return url.toString().replace(/\/$/, "");
}

export function isLocalServer(serverUrl: string): boolean {
  const { hostname } = new URL(serverUrl);
  return hostname === "127.0.0.1" || hostname === "localhost";
}

/**
 * An account's picture, only from where Brawlback's own client loads pictures from (Gravatar): the
 * launcher fetches no address a server names from anywhere else.
 */
function avatarUrlOf(value: unknown): string | null {
  if (typeof value !== "string") {
    return null;
  }
  try {
    const url = new URL(value);
    const gravatar = url.hostname === "gravatar.com" || url.hostname.endsWith(".gravatar.com");
    return url.protocol === "https:" && gravatar ? url.toString() : null;
  } catch {
    return null;
  }
}

export function accountFrom(value: unknown): BrawlbackAccount {
  if (!isRecord(value) || typeof value.id !== "string" || !value.id) {
    throw new Error("Brawlback's server sent an invalid account");
  }
  const username = typeof value.username === "string" ? value.username : "";
  return {
    id: value.id,
    username,
    displayName: typeof value.display_name === "string" && value.display_name ? value.display_name : username,
    avatarUrl: avatarUrlOf(value.avatar_url),
  };
}

async function readJson(response: Response): Promise<Record<string, unknown>> {
  const value: unknown = await response.json().catch(() => ({}));
  return isRecord(value) ? value : {};
}

const errorOf = (payload: Record<string, unknown>, fallback: string) =>
  typeof payload.error === "string" && payload.error ? payload.error : fallback;

function sessionFrom(payload: Record<string, unknown>): BrawlbackSession {
  if (typeof payload.token !== "string" || !payload.token) {
    throw new Error("Brawlback's server sent no session");
  }
  return { token: payload.token, account: accountFrom(payload.user) };
}

/** Brawlback's server could not be reached, or took too long: the join's own words, with why for the log. */
export class BrawlbackNoAnswer extends Error {
  constructor(readonly why: string) {
    super("Brawlback's server did not answer.");
  }
}

/** How long Brawlback's server has to answer a sign-in. */
const SESSION_TIMEOUT_MS = 20_000;

export class BrawlbackServerApi {
  private readonly base: string;

  constructor(
    readonly serverUrl: string,
    private readonly fetchFn: Fetch = fetch,
    private readonly userAgent = "BrawlOnline",
  ) {
    this.base = httpBase(serverUrl);
  }

  private headers(extra: Record<string, string> = {}): Record<string, string> {
    return { "user-agent": this.userAgent, ...extra };
  }

  /** Trades the sign-in page's code for a session (`POST /v1/accounts/session`). */
  async createSession(code: string, codeVerifier: string): Promise<BrawlbackSession> {
    const response = await this.fetchFn(`${this.base}/v1/accounts/session`, {
      method: "POST",
      headers: this.headers({ "content-type": "application/json" }),
      body: JSON.stringify({ code, code_verifier: codeVerifier }),
      // A server that never answers must not leave the launcher signing in for good.
      signal: AbortSignal.timeout(SESSION_TIMEOUT_MS),
    }).catch((err: unknown) => {
      throw new BrawlbackNoAnswer(err instanceof Error ? err.message : String(err));
    });
    const payload = await readJson(response);
    if (!response.ok) {
      throw new Error(errorOf(payload, "Authentication failed"));
    }
    return sessionFrom(payload);
  }

  /** A numbered test player's session: only a server on this computer has them. */
  async createTestSession(player: number, name?: string): Promise<BrawlbackSession> {
    if (!isLocalServer(this.serverUrl)) {
      throw new Error("Test sessions need a Brawlback server on this computer");
    }
    const response = await this.fetchFn(`${this.base}/v1/test/session`, {
      method: "POST",
      headers: this.headers({ "content-type": "application/json" }),
      body: JSON.stringify(name ? { player, name } : { player }),
    });
    const payload = await readJson(response);
    if (!response.ok) {
      throw new Error(errorOf(payload, "Could not create a test session"));
    }
    return sessionFrom(payload);
  }

  async profile(token: string): Promise<BrawlbackAccount> {
    const response = await this.fetchFn(`${this.base}/v1/account/profile`, {
      headers: this.headers({ authorization: `Bearer ${token}` }),
    });
    const payload = await readJson(response);
    if (response.status === 401) {
      throw new BrawlbackSignedOut(errorOf(payload, "Session expired"));
    }
    if (!response.ok) {
      throw new Error(errorOf(payload, "Could not load the Brawlback profile"));
    }
    return accountFrom(payload.user);
  }

  /** Ends the session on the server. Failures don't matter to the caller: the token is dropped anyway. */
  async deleteSession(token: string): Promise<void> {
    await this.fetchFn(`${this.base}/v1/accounts/session`, {
      method: "DELETE",
      headers: this.headers({ authorization: `Bearer ${token}` }),
    }).then((response) => response.body?.cancel());
  }

  /** The address of a new WebSocket connection (`POST /v1/ws-ticket`, then `/v1/ws?ticket=`). */
  async socketUrl(token: string): Promise<string> {
    const response = await this.fetchFn(`${this.base}/v1/ws-ticket`, {
      method: "POST",
      headers: this.headers({ authorization: `Bearer ${token}` }),
    });
    const payload = await readJson(response);
    if (response.status === 401) {
      throw new BrawlbackSignedOut(errorOf(payload, "Session expired"));
    }
    if (!response.ok || typeof payload.ticket !== "string" || !payload.ticket) {
      throw new Error(errorOf(payload, "Could not connect to Brawlback's server"));
    }
    const url = new URL("/v1/ws", this.serverUrl);
    url.protocol = this.base.startsWith("https:") ? "wss:" : "ws:";
    url.searchParams.set("ticket", payload.ticket);
    return url.toString();
  }
}
