import type { SocialState } from "./types";

/**
 * Whether two values are the same as data: the same object, or lists and plain objects holding the same values (a
 * value met again by reference is not walked). The social client makes new lists and objects around unchanged ones
 * (the online list on every player's change rebuilds the conversations and invites around the same entries).
 */
export function sameValue(a: unknown, b: unknown): boolean {
  if (a === b) {
    return true;
  }
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) {
    return false;
  }
  if (Array.isArray(a) || Array.isArray(b)) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) {
      return false;
    }
    for (let i = 0; i < a.length; i++) {
      if (!sameValue(a[i], b[i])) {
        return false;
      }
    }
    return true;
  }
  const ka = Object.keys(a);
  const kb = Object.keys(b);
  if (ka.length !== kb.length) {
    return false;
  }
  for (const k of ka) {
    if (!Object.prototype.hasOwnProperty.call(b, k)) {
      return false;
    }
    if (!sameValue((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k])) {
      return false;
    }
  }
  return true;
}

/**
 * The parts of the social state (its top-level fields) that differ from the state sent before, which the page puts
 * over the state it has (social_stateChanged). Every field when nothing was sent yet; a field that is gone is
 * there as undefined. The whole state went to the page on every change: with hundreds of players online, every
 * player's coming or going sent the global chat and every conversation again (about 1 MB with 20 conversations), and
 * the page compared all of it (5 ms a change, measured).
 */
export function stateChanges(before: SocialState | null, now: SocialState): Partial<SocialState> {
  if (!before) {
    return { ...now };
  }
  const changes: Record<string, unknown> = {};
  for (const key of Object.keys(now)) {
    const value = (now as Record<string, unknown>)[key];
    if (
      !Object.prototype.hasOwnProperty.call(before, key) ||
      !sameValue((before as Record<string, unknown>)[key], value)
    ) {
      changes[key] = value;
    }
  }
  for (const key of Object.keys(before)) {
    if (!Object.prototype.hasOwnProperty.call(now, key)) {
      changes[key] = undefined;
    }
  }
  return changes as Partial<SocialState>;
}
