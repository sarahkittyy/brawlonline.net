// The game switch card across a restart (switch_card_window.ts): what it shows and when it goes.

/**
 * The card: black, the game's name in the middle, as core/ui OSD::DrawGameSwitchCard draws it in the game (its OSD
 * font, `osdFont` the bytes of Sys/Resources/OSD_Font.ttf when known, white, 7% of the height), so the game's card and
 * this one are one card.
 */
export function switchCardHtml(name: string, osdFont?: Buffer | null): string {
  const text = name.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
  const face = osdFont
    ? `@font-face { font-family: "BrawlOnlineOSD"; src: url(data:font/ttf;base64,${osdFont.toString("base64")}); }\n`
    : "";
  return `<!doctype html><html><head><meta charset="utf-8"><style>
${face}html, body { margin: 0; height: 100%; background: #000; overflow: hidden; cursor: none; user-select: none; }
body { display: flex; align-items: center; justify-content: center; }
div { color: #fff; font: 400 7vh "BrawlOnlineOSD", monospace; white-space: pre; }
</style></head><body><div>${text}</div></body></html>`;
}

/** What the new game says of itself (game-status.json): its process and screen. */
export type GameStatusSeen = { pid: number | null; screen: string | null } | null;

/** The new game is past its boot: on its online character select, already searching or playing. */
export function newGameShown(status: GameStatusSeen, oldPid: number | null): boolean {
  if (!status || status.pid == null || status.pid === oldPid) {
    return false;
  }
  return status.screen === "online-css" || status.screen === "searching" || status.screen === "match";
}
