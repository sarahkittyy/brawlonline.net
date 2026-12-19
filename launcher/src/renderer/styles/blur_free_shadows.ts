/*
 * On Linux the page's shadow tokens have no blur (styles/_depth_motion.scss, :root[data-blur-free-shadows]):
 * WebKitGTK paints blurred box-shadows on the CPU again whenever anything over them changes, which made the pages
 * with cards (Play, Other Games, Spectate, Replays, Settings) lag there (bug #847).
 */

export const BLUR_FREE_SHADOWS_ATTRIBUTE = "data-blur-free-shadows";

/** Puts the attribute on the page's root when the launcher runs on Linux (or takes it off). */
export function setBlurFreeShadows(isLinux: boolean, root: HTMLElement = document.documentElement): void {
  root.toggleAttribute(BLUR_FREE_SHADOWS_ATTRIBUTE, isLinux);
}
