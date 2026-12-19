/*
 * Settings > Appearance > Disable Animations (the disableAnimations setting): GameThemeProvider puts
 * data-animations-off on the page's root while it is on. CSS (styles/_depth_motion.scss) then ends every CSS
 * animation and transition at once, and the code that animates through Web Animations or smooth scrolling asks
 * animationsOff() first. Loading spinners still turn: they say something is happening.
 */

export const ANIMATIONS_OFF_ATTRIBUTE = "data-animations-off";

/** Whether the player has turned the launcher's animations off. */
export function animationsOff(): boolean {
  return typeof document !== "undefined" && document.documentElement.hasAttribute(ANIMATIONS_OFF_ATTRIBUTE);
}

/** Puts the setting on the page's root (or takes it off). */
export function setAnimationsOff(off: boolean): void {
  document.documentElement.toggleAttribute(ANIMATIONS_OFF_ATTRIBUTE, off);
}

/** "smooth", or "auto" (a jump) with animations off: for scrollTo / scrollIntoView. */
export function scrollBehavior(): ScrollBehavior {
  return animationsOff() ? "auto" : "smooth";
}
