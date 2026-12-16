// What the hand-over window shows while a Brawlback match takes the player from our game to
// Brawlback's Dolphin (src-tauri/crates/brawlback/src/transition_window.rs): the sidebar's Brawlback match box on its own, the
// same three lines in the same words (renderer/app/shell/queue_box.tsx BrawlbackMatchBox; a test
// there holds the two to each other). A plain page with nothing to load, so it is on the screen at
// once.

import type { BrawlbackMatch } from "./types";
import { BRAWLBACK_NAME } from "./types";

/** The launcher's default Theme Color (renderer/styles/theme_color.ts). */
export const TRANSITION_DEFAULT_COLOR = "#5463c8";

export const TRANSITION_SIZE = { width: 340, height: 92 };

/** As the sidebar's box says them (SpectateMessages.vs / and, ModsMessages.opening, SocialMessages.connecting). */
export const TransitionWords = {
  vs: "vs",
  and: "&",
  opening: "Starting Dolphin…",
  connecting: "Connecting...",
};

/** The line under the opponents: what the match waits on. */
export function transitionPhaseText(phase: BrawlbackMatch["phase"]): string {
  return phase === "connecting" || phase === "synchronizing" ? TransitionWords.connecting : TransitionWords.opening;
}

export function transitionOpponents(match: Pick<BrawlbackMatch, "opponents">): string {
  return match.opponents.length > 0 ? `${TransitionWords.vs} ${match.opponents.join(` ${TransitionWords.and} `)}` : "";
}

const escapeHtml = (text: string) =>
  text.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c] ?? c));

const colorOf = (value: string | null | undefined) =>
  value && /^#[0-9a-fA-F]{6}$/.test(value) ? value : TRANSITION_DEFAULT_COLOR;

/** The page: Brawlback's mark in a turning ring, its name, the opponents, the phase. */
export function transitionHtml(match: Pick<BrawlbackMatch, "opponents" | "phase">, themeColor?: string | null): string {
  const color = colorOf(themeColor);
  return `<!doctype html>
<html>
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<style>
  html, body { margin: 0; height: 100%; overflow: hidden; background: #171a2e; }
  body {
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 0 20px;
    border: 2px solid ${color};
    color: #e9e9e9;
    font: 600 14px/1.35 "Segoe UI", system-ui, sans-serif;
    user-select: none;
    cursor: default;
  }
  .mark { position: relative; flex: none; width: 48px; height: 48px; display: grid; place-items: center; }
  .mark svg { width: 25px; height: 24px; fill: currentColor; }
  .ring {
    position: absolute;
    inset: 0;
    border: 3px solid rgb(255 255 255 / 14%);
    border-top-color: ${color};
    border-radius: 50%;
    animation: turn 0.9s linear infinite;
  }
  @keyframes turn { to { transform: rotate(360deg); } }
  .text { min-width: 0; }
  .name { font-size: 16px; font-weight: 700; }
  .sub { color: #b4b4b4; font-weight: 500; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
</style>
</head>
<body>
  <div class="mark">
    <div class="ring"></div>
    <svg viewBox="0 0 662.04 624.51" role="img" aria-label="${escapeHtml(BRAWLBACK_NAME)}">
      <path d="M205.68,269.48l101.79,58.77v117.54l-101.79,58.77-101.79-58.77v-117.54l101.79-58.77M205.68,149.51L0,268.26v237.5l205.68,118.75,205.68-118.75v-237.5l-205.68-118.75h0Z"/>
      <polygon points="540.07 191.66 540.07 191.64 540.05 191.65 333.68 72.5 332.79 192.19 436.07 251.82 436.07 370.72 540.07 429.73 540.07 191.66 540.07 191.66 540.07 191.66"/>
      <polygon points="662.04 119.16 662.04 119.14 662.02 119.15 455.65 0 454.76 119.69 558.04 179.32 558.04 298.22 662.04 357.23 662.04 119.16 662.04 119.16 662.04 119.16"/>
    </svg>
  </div>
  <div class="text">
    <div class="name">${escapeHtml(BRAWLBACK_NAME)}</div>
    <div class="sub">${escapeHtml(transitionOpponents(match))}</div>
    <div class="sub" id="phase">${escapeHtml(transitionPhaseText(match.phase))}</div>
  </div>
</body>
</html>`;
}
