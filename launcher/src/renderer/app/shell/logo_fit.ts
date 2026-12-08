// The sidebar's game name fitted to its width (sidebar.tsx FittedName).

/** The title font's size, and the smallest a long game name is made to fit the sidebar. */
export const LOGO_FONT_PX = 19;
const LOGO_MIN_FONT_PX = 13;
/** Smaller than this on one line, a name of two words or more goes onto two lines instead ("Raturdays / Online"). */
const LOGO_ONE_LINE_MIN_PX = 16;

/** The name as lines (one, or two at its last space) and their size, as large as fits `room`. */
export function fitName(
  text: string,
  room: number,
  width: (s: string, px: number) => number,
): { lines: string[]; size: number } {
  const fit = (w: number) => Math.floor((LOGO_FONT_PX * room * 4) / w) / 4;
  const full = width(text, LOGO_FONT_PX);
  if (full <= room) {
    return { lines: [text], size: LOGO_FONT_PX };
  }
  const one = fit(full);
  const cut = text.lastIndexOf(" ");
  if (one >= LOGO_ONE_LINE_MIN_PX || cut <= 0) {
    return { lines: [text], size: Math.max(LOGO_MIN_FONT_PX, one) };
  }
  const lines = [text.slice(0, cut), text.slice(cut + 1)];
  const widest = Math.max(...lines.map((l) => width(l, LOGO_FONT_PX)));
  return { lines, size: Math.max(LOGO_MIN_FONT_PX, Math.min(LOGO_FONT_PX, fit(widest))) };
}
