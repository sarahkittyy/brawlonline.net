// The game switch's card across a restart (docs/design/game-switch.md §4.1.6). A search of several games that finds
// its match in a game the running one has no snapshot of cannot switch in place: the launcher closes the game and
// starts that one. The old game first fades to its black card naming the new game (core GameSwitchKept, as an
// in-place switch does); this window takes the card over before that game closes, stays over the screen while the
// other one starts, and fades out once it is on its online character select. So the player sees the same fade and
// card as with a snapshot, only for longer, and never the desktop or a window opening.
//
// It covers the whole screen the game was on (the in-game card fills the game's window, which is usually that
// screen). It takes no focus, is in no taskbar, and nothing in it can be clicked.

import type { BrowserWindow as BrowserWindowType, Rectangle } from "electron";
import { BrowserWindow, screen } from "electron";

import type { GameStatusSeen } from "./switch_card";
import { newGameShown, switchCardHtml } from "./switch_card";

/** Gone after this long whatever happens: a boot that has not reached its menus by then shows itself. */
const LONGEST_MS = 60_000;
/** Gone this long after the closed game if no new one started (the hand-off failed). */
const NO_GAME_MS = 15_000;
const POLL_MS = 100;
/** The new game on another screen than its character select (its menus: the hand-off did not take) this long. */
const OTHER_SCREEN_MS = 5_000;
/** The card's fade out, as the in-game card's (GameSwitchKept CARD_OUT). */
const FADE_OUT_MS = 300;

export class SwitchCardWindow {
  private window: BrowserWindowType | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private poll: ReturnType<typeof setInterval> | null = null;

  constructor(private readonly log: (message: string) => void) {}

  /**
   * Puts the card over `area` (a screen's bounds) in the game's OSD font (`osdFont`, switchCardHtml); resolves once it
   * is shown (or could not be).
   */
  async show(name: string, area: Rectangle, osdFont?: Buffer | null): Promise<void> {
    this.close();
    try {
      const window = new BrowserWindow({
        ...area,
        show: false,
        frame: false,
        resizable: false,
        movable: false,
        minimizable: false,
        maximizable: false,
        fullscreenable: false,
        focusable: false,
        skipTaskbar: true,
        alwaysOnTop: true,
        hasShadow: false,
        backgroundColor: "#000000",
        webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false, javascript: false },
      });
      // Over a game that fills the screen without owning it, too.
      window.setAlwaysOnTop(true, "screen-saver");
      window.setMenuBarVisibility(false);
      window.setIgnoreMouseEvents(true);
      this.window = window;
      this.timer = setTimeout(() => this.close(), LONGEST_MS);
      const shown = new Promise<void>((resolve) => {
        window.once("ready-to-show", () => {
          if (!window.isDestroyed()) {
            window.setBounds(area);
            window.showInactive();
          }
          resolve();
        });
        setTimeout(resolve, 1000);
      });
      await window
        .loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(switchCardHtml(name, osdFont))}`)
        .catch((err: unknown) => this.log(`The game switch card did not load: ${String(err)}`));
      await shown;
    } catch (err) {
      // The switch goes on without it.
      this.log(`The game switch card could not be shown: ${err instanceof Error ? err.message : String(err)}`);
      this.close();
    }
  }

  /**
   * Holds the card until the new game is shown (newGameShown on `read()`), then fades it out; or takes it away when
   * no game runs for NO_GAME_MS (`running()`: a netplay game is open).
   */
  holdUntilShown(oldPid: number | null, read: () => Promise<GameStatusSeen>, running: () => boolean): void {
    if (!this.window) {
      return;
    }
    let idleSince = running() ? null : Date.now();
    let otherSince: number | null = null;
    let busy = false;
    this.poll = setInterval(() => {
      if (busy) {
        return;
      }
      busy = true;
      void read()
        .then((status) => {
          if (!this.window) {
            return;
          }
          if (newGameShown(status, oldPid)) {
            this.log("The new game is on its character select: the switch card fades out");
            this.fadeOut();
            return;
          }
          // Its menus or a room instead (the hand-off did not take): shown after a while all the same.
          if (status && status.pid != null && status.pid !== oldPid && status.screen && status.screen !== "other") {
            otherSince ??= Date.now();
            if (Date.now() - otherSince > OTHER_SCREEN_MS) {
              this.log(`The new game stays on ${status.screen}: the switch card fades out`);
              this.fadeOut();
              return;
            }
          }
          if (running()) {
            idleSince = null;
          } else if (idleSince == null) {
            idleSince = Date.now();
          } else if (Date.now() - idleSince > NO_GAME_MS) {
            this.log("No game started after the switch: the card goes");
            this.close();
          }
        })
        .catch(() => undefined)
        .finally(() => {
          busy = false;
        });
    }, POLL_MS);
  }

  private fadeOut(): void {
    this.stopPoll();
    const window = this.window;
    if (!window || window.isDestroyed()) {
      this.close();
      return;
    }
    const start = Date.now();
    const step = setInterval(() => {
      const t = (Date.now() - start) / FADE_OUT_MS;
      if (t >= 1 || window.isDestroyed()) {
        clearInterval(step);
        if (this.window === window) {
          this.close();
        } else if (!window.isDestroyed()) {
          window.destroy();
        }
        return;
      }
      window.setOpacity(1 - t);
    }, 16);
  }

  private stopPoll(): void {
    if (this.poll) {
      clearInterval(this.poll);
      this.poll = null;
    }
  }

  close(): void {
    this.stopPoll();
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    if (this.window && !this.window.isDestroyed()) {
      this.window.destroy();
    }
    this.window = null;
  }
}

/** The screen a game window at `rect` is on (most of it), else the primary one: the card's area. */
export function cardArea(rect: Rectangle | null): Rectangle {
  const display = rect ? screen.getDisplayMatching(rect) : screen.getPrimaryDisplay();
  return display.bounds;
}
