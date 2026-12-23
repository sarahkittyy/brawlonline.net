import type { ModBuildCodes, ModCode } from "./types";

/** The rules a room's codes keep (docs/design/room-codes.md), for the Codes dialog: what Dolphin runs,
 * and what fits a room. The app keeps the same rules (dolphin_mods' code_rules.rs). */

/** How many Gecko code lines Dolphin fits in the game's RAM: its code list goes between the code
 * handler (Sys/codehandler.bin, 2880 bytes from 0x80001800) and 0x80003000, 8 bytes a line
 * (GeckoCode.cpp, InstallCodeHandlerLocked); a code past that is left out. */
export const GECKO_LINES_MAX = 407;

/** As many codes and lines as Dolphin's session takes (MachineSession.cpp ParseCodes). */
export const MAX_ROOM_CODES = 256;
export const MAX_ROOM_CODE_LINES = 2048;

/** The codes go on Dolphin's command line (`--mods-room`), whose whole length Windows caps at
 * 32767 characters: they keep well under. */
export const MAX_ROOM_CODES_JSON = 20000;

const HEX_LINE = /^[0-9A-F]{8} [0-9A-F]{8}$/;
const AR_ENCRYPTED = /^[0-9A-Z]{4}-[0-9A-Z]{4}-[0-9A-Z]{5}$/;

/** A code line as Dolphin takes it: "XXXXXXXX YYYYYYYY" (upper case, one space), or an encrypted
 * Action Replay line; null for anything else (a code with options to fill in, a comment). */
export function normalizeLine(line: string, kind: ModCode["kind"]): string | null {
  const l = line.trim().toUpperCase().replace(/\s+/g, " ");
  if (HEX_LINE.test(l)) {
    return l;
  }
  return kind === "ar" && AR_ENCRYPTED.test(l) ? l : null;
}

/** Every line of the code is one Dolphin runs. */
export function isRunnable(code: Pick<ModCode, "kind" | "lines">): boolean {
  return code.lines.length > 0 && code.lines.every((l) => normalizeLine(l, code.kind) !== null);
}

/** Text pasted as a code: its lines, and whether they are Action Replay's (encrypted ones are; hex
 * pairs are either: `kind` then). Null when a line is not a code line. */
export function parsePastedCode(
  text: string,
  kind: ModCode["kind"],
): { kind: ModCode["kind"]; lines: string[] } | null {
  const raw = text
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l);
  if (raw.length === 0) {
    return null;
  }
  const encrypted = raw.some((l) => AR_ENCRYPTED.test(l.toUpperCase()));
  const k = encrypted ? "ar" : kind;
  const lines = raw.map((l) => normalizeLine(l, k));
  return lines.every((l): l is string => l !== null) ? { kind: k, lines } : null;
}

/** Whether pasted text looks like an Action Replay code (an encrypted line). */
export function looksLikeActionReplay(text: string): boolean {
  return text.split(/\r?\n/).some((l) => AR_ENCRYPTED.test(l.trim().toUpperCase()));
}

/** Gecko code lines among these codes. */
export function geckoLines(codes: ModCode[]): number {
  return codes.reduce((n, c) => n + (c.kind === "gecko" ? c.lines.length : 0), 0);
}

/** Whether these codes fit a room: Dolphin's room limits, and the Gecko code lines the game's RAM
 * holds. */
export function fitsRoom(codes: ModCode[]): boolean {
  return (
    codes.length <= MAX_ROOM_CODES &&
    codes.reduce((n, c) => n + c.lines.length, 0) <= MAX_ROOM_CODE_LINES &&
    geckoLines(codes) <= GECKO_LINES_MAX &&
    JSON.stringify(codes.map(({ name, kind, lines }) => ({ name, kind, lines }))).length <= MAX_ROOM_CODES_JSON
  );
}

/** The addresses a code patches, from its plain writes and its hooks ([start, bytes]); ones it works
 * out as it runs are not known. */
function patches(code: Pick<ModCode, "kind" | "lines">): [number, number][] {
  const out: [number, number][] = [];
  for (let i = 0; i < code.lines.length; i++) {
    const line = normalizeLine(code.lines[i], code.kind);
    if (!line || !HEX_LINE.test(line)) {
      continue;
    }
    const a = parseInt(line.slice(0, 8), 16);
    const b = parseInt(line.slice(9), 16);
    const at = a % 0x2000000;
    const repeats = Math.floor(b / 0x10000) + 1;
    const type = Math.floor(a / 0x2000000) * 2;
    if (type === 0x00) {
      out.push([at, repeats]);
    } else if (type === 0x02) {
      out.push([at, repeats * 2]);
    } else if (type === 0x04) {
      out.push([at, 4]);
    } else if (code.kind === "gecko" && type === 0x06) {
      // A string, its bytes in the lines after.
      out.push([at, b]);
      i += Math.ceil(b / 8);
    } else if (code.kind === "gecko" && type === 0xc2) {
      out.push([at, 4]);
      i += b;
    } else if (code.kind === "gecko" && type === 0xc6) {
      out.push([at, 4]);
    }
  }
  return out;
}

/** Whether two codes patch the same place: only one of them would work, or neither (Melee with Input
 * Lag Reduction and Netplay Community Settings runs at 2 to 3 times its speed). */
export function clash(a: Pick<ModCode, "kind" | "lines">, b: Pick<ModCode, "kind" | "lines">): boolean {
  const theirs = patches(b);
  return patches(a).some(([s, n]) => theirs.some(([t, m]) => s < t + m && t < s + n));
}

/** What a room's Dolphin runs (`--mods-room`'s "codes", MachineSession.cpp ParseCodes). */
export function roomCodes(
  codes: ModBuildCodes | undefined,
): { name: string; kind: ModCode["kind"]; lines: string[] }[] {
  return (codes?.on ?? []).map(({ name, kind, lines }) => ({ name, kind, lines }));
}
