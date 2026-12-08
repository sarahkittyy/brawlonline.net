/**
 * A lobby's codes (docs/design/room-lobby.md): the host's room lists each code's key beside its name, and a member
 * boots the lobby's game only on codes its own launcher has, found by those keys. Nothing of the host's code runs on
 * a member's machine then.
 */

import { createHash } from "crypto";

import type { ModCode } from "./types";

/** A room code's lines as Dolphin runs them. */
export type RoomCode = { name: string; kind: ModCode["kind"]; lines: string[] };

/** A code's key: SHA-256 (64 hex digits) of its kind and lines, one per line; the name is not part of it. */
export function codeKey(code: Pick<ModCode, "kind" | "lines">): string {
  return createHash("sha256")
    .update([code.kind, ...code.lines].join("\n"), "utf8")
    .digest("hex");
}

/**
 * The room's codes from the player's own lists: for each of the room's names and keys (in the room's order), the
 * code in `lists` with that key, under the room's name (every player's machine must hold the same names: they are in
 * the session's codes). Null when a key is missing from the lists, or the room did not send a key per name.
 */
export function roomCodesFromLists(
  names: readonly string[] | undefined,
  keys: readonly string[] | undefined,
  lists: readonly Pick<ModCode, "kind" | "lines">[],
): RoomCode[] | null {
  const n = names ?? [];
  const k = keys ?? [];
  if (n.length !== k.length) {
    return null;
  }
  const byKey = new Map<string, Pick<ModCode, "kind" | "lines">>();
  for (const code of lists) {
    const key = codeKey(code);
    if (!byKey.has(key)) {
      byKey.set(key, code);
    }
  }
  const out: RoomCode[] = [];
  for (let i = 0; i < n.length; i++) {
    const code = byKey.get(k[i]);
    if (!code) {
      return null;
    }
    out.push({ name: n[i], kind: code.kind, lines: [...code.lines] });
  }
  return out;
}
