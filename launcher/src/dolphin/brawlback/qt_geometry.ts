// Where a Dolphin's window is, as Dolphin keeps it: `geometry` of a section of its User folder's
// Config/Qt.ini (Qt's saveGeometry, written by QSettings). Our game plays in our Dolphin's render
// window (`[renderwidget]`, kept as it was before any fullscreen), or in its main window
// (`[mainwindow]`) only with Graphics > Render to Main Window on; the main window is otherwise the
// game list, wherever the player last left it (bug report #442: a second screen). Brawlback's
// Dolphin plays in a render window of its own (`[renderwidget]`) and puts it in the middle of some
// screen when it has no geometry kept. So ours is handed to it before a match: its window opens
// where our game's was, at its size, and fullscreen goes to that screen; the hand-over window sits
// there too.

import { readIniValue } from "./ini_text";

/** The raw `geometry=` value of `[section]` as the file has it (with its quotes, if any), or null. */
export function readQtGeometry(qtIni: string, section: string): string | null {
  let inSection = false;
  for (const line of qtIni.split(/\r?\n/)) {
    const header = /^\s*\[(.*)\]\s*$/.exec(line);
    if (header) {
      inSection = header[1].toLowerCase() === section.toLowerCase();
    } else if (inSection && line.startsWith("geometry=")) {
      return line.slice("geometry=".length);
    }
  }
  return null;
}

/** `[section]`'s `geometry=` set to `raw`, the rest of the file kept. */
export function writeQtGeometry(qtIni: string, section: string, raw: string): string {
  const newline = qtIni.includes("\r\n") ? "\r\n" : "\n";
  const lines = qtIni.length > 0 ? qtIni.split(/\r?\n/) : [];
  if (lines.length > 0 && lines[lines.length - 1] === "") {
    lines.pop();
  }
  const header = lines.findIndex((line) => line.trim().toLowerCase() === `[${section.toLowerCase()}]`);
  if (header < 0) {
    lines.push(`[${section}]`, `geometry=${raw}`);
    return lines.join(newline) + newline;
  }
  let end = lines.findIndex((line, index) => index > header && /^\s*\[.*\]\s*$/.test(line));
  if (end < 0) {
    end = lines.length;
  }
  const at = lines.findIndex((line, index) => index > header && index < end && line.startsWith("geometry="));
  if (at >= 0) {
    lines[at] = `geometry=${raw}`;
  } else {
    lines.splice(header + 1, 0, `geometry=${raw}`);
  }
  return lines.join(newline) + newline;
}

/** The bytes of a QSettings `@ByteArray(...)` value (its `\xHH`, octal and letter escapes undone). */
function byteArray(raw: string): number[] | null {
  let text = raw.trim();
  if (text.startsWith('"') && text.endsWith('"')) {
    text = text.slice(1, -1);
  }
  const inner = /^@ByteArray\(([\s\S]*)\)$/.exec(text)?.[1];
  if (inner === undefined) {
    return null;
  }
  const letters: Record<string, number> = { a: 7, b: 8, f: 12, n: 10, r: 13, t: 9, v: 11 };
  const bytes: number[] = [];
  for (let i = 0; i < inner.length; i++) {
    const c = inner[i];
    if (c !== "\\") {
      bytes.push(c.charCodeAt(0) & 0xff);
      continue;
    }
    const next = inner[++i] ?? "";
    if (next === "x") {
      // As many hex digits as follow: QSettings escapes a hex letter that comes after one.
      let hex = "";
      while (/[0-9a-fA-F]/.test(inner[i + 1] ?? "")) {
        hex += inner[++i];
      }
      bytes.push(parseInt(hex || "0", 16) & 0xff);
    } else if (/[0-7]/.test(next)) {
      let octal = next;
      while (/[0-7]/.test(inner[i + 1] ?? "")) {
        octal += inner[++i];
      }
      bytes.push(parseInt(octal, 8) & 0xff);
    } else {
      bytes.push(letters[next] ?? next.charCodeAt(0) & 0xff);
    }
  }
  return bytes;
}

/**
 * The window's place out of a saved geometry: its normal (not maximized) rectangle, in Qt's screen
 * coordinates. Null for anything that is not a saveGeometry of a window with a size.
 */
export function qtGeometryRect(raw: string): { x: number; y: number; width: number; height: number } | null {
  const bytes = byteArray(raw);
  // Magic, version (2 + 2 bytes), the frame's rectangle, then the normal one: four int32 each.
  if (!bytes || bytes.length < 8 + 32) {
    return null;
  }
  const data = Buffer.from(bytes);
  if (data.readUInt32BE(0) !== 0x01d9d0cb) {
    return null;
  }
  const [left, top, right, bottom] = [0, 4, 8, 12].map((at) => data.readInt32BE(8 + 16 + at));
  const width = right - left + 1;
  const height = bottom - top + 1;
  return width > 0 && height > 0 ? { x: left, y: top, width, height } : null;
}

/**
 * The geometry of the window our Dolphin played its game in (see the top of this file), from its
 * Qt.ini and Dolphin.ini; null when it has kept none with a size (Brawlback's Dolphin then keeps
 * its own).
 */
export function ourGameGeometry(qtIni: string, dolphinIni: string): string | null {
  const renderToMain = (readIniValue(dolphinIni, "Display", "RenderToMain") ?? "").toLowerCase() === "true";
  const raw = readQtGeometry(qtIni, renderToMain ? "mainwindow" : "renderwidget");
  return raw !== null && qtGeometryRect(raw) !== null ? raw : null;
}
