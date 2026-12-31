/** How far (px) two fingers go sideways for the next page. */
const FAR = 90;
/** This long without the trackpad's events, and the next one begins a swipe of its own. */
const GAP_MS = 160;

/** What has a use of its own for the wheel, or is over the page. */
const NOT_ON =
  '.MuiModal-root, [role="dialog"], [role="menu"], [role="listbox"], input, textarea, [contenteditable="true"]';

const scrollsSideways = (target: Element): boolean => {
  for (let el: Element | null = target; el && el !== document.body; el = el.parentElement) {
    if (el.scrollWidth > el.clientWidth + 1 && /auto|scroll/.test(getComputedStyle(el).overflowX)) {
      return true;
    }
  }
  return false;
};

/**
 * Two fingers sideways on a trackpad turn the page, once a swipe. A trackpad goes on by itself after the fingers left
 * it (over a second on a Mac), slower and slower: that turns nothing more, but a new swipe in it, faster again, does.
 */
export class TrackpadSwipe {
  private far = 0;
  private lastAt = -Infinity;
  /** The slowest event since this swipe turned the page, null while it hasn't. */
  private turned: number | null = null;

  constructor(private readonly turn: (step: 1 | -1) => void) {}

  readonly onWheel = (event: WheelEvent) => {
    const { deltaX, deltaY, target, timeStamp } = event;
    if (event.timeStamp - this.lastAt > GAP_MS) {
      this.far = 0;
      this.turned = null;
    }
    this.lastAt = timeStamp;
    // (Shift: a mouse's wheel, which then goes sideways. Ctrl: a pinch.)
    if (event.shiftKey || event.ctrlKey || Math.abs(deltaY) >= Math.abs(deltaX)) {
      return;
    }
    const speed = Math.abs(deltaX);
    if (this.turned !== null) {
      if (speed <= this.turned * 2 + 12) {
        this.turned = Math.min(this.turned, speed);
        return;
      }
      this.turned = null;
      this.far = 0;
    }
    if (target instanceof Element && (target.closest(NOT_ON) || scrollsSideways(target))) {
      return;
    }
    this.far += deltaX;
    if (Math.abs(this.far) >= FAR) {
      this.turned = speed;
      this.turn(this.far > 0 ? 1 : -1);
      this.far = 0;
    }
  };
}
