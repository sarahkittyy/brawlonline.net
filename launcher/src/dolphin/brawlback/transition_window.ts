// The hand-over window (Sarah's board, 2026-12-01: "it suddenly closes your own client and then
// just sits on the desktop like it crashed for 5 seconds before loading brawlback ... maybe show
// some sort of prompt like our update prompt as it transfers you"). From the moment Brawlback's
// side has the match until its Dolphin runs the game, a small window in the middle of the screen
// says what is happening, as the installer's "Updating Brawl Online..." box does during an update:
// over our closing game, over the desktop in between, and over Brawlback's Dolphin while it still
// shows nothing. It takes no focus and is in no taskbar; nothing in it can be clicked.

import type { BrowserWindow as BrowserWindowType, Point } from "electron";
import { BrowserWindow, screen } from "electron";

import { TRANSITION_SIZE, transitionHtml, transitionPhaseText } from "./transition_page";
import type { BrawlbackMatch } from "./types";

/** Gone after this long whatever happens: a match that never starts fails long before. */
const LONGEST_MS = 90_000;

export class TransitionWindow {
  private window: BrowserWindowType | null = null;
  private matchId: string | null = null;
  private shown = "";
  private timer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private readonly opts: {
      /** The launcher's Theme Color, or null for its default. */
      themeColor: () => string | null;
      /** The middle of our game's window, or null when it is not known. */
      near: () => Point | null;
      log: (message: string) => void;
    },
  ) {}

  /** Follows the match: shown while it is on its way to the game, gone once it plays or is over. */
  follow(match: BrawlbackMatch | null): void {
    if (!match || match.phase === "playing") {
      this.close();
      return;
    }
    const text = `${match.opponents.join("\n")}\n${transitionPhaseText(match.phase)}`;
    if (this.window && !this.window.isDestroyed() && this.matchId === match.id) {
      if (text !== this.shown) {
        this.shown = text;
        void this.load(this.window, match);
      }
      return;
    }
    this.close();
    try {
      // Over the middle of our game's window when that is known, else in the middle of the screen the
      // cursor is on; always whole on one screen.
      const near = this.opts.near();
      const display = screen.getDisplayNearestPoint(near ?? screen.getCursorScreenPoint());
      const { width, height } = TRANSITION_SIZE;
      const area = display.workArea;
      const middle = near ?? { x: area.x + area.width / 2, y: area.y + area.height / 2 };
      const within = (value: number, low: number, high: number) => Math.round(Math.min(Math.max(value, low), high));
      const window = new BrowserWindow({
        width,
        height,
        x: within(middle.x - width / 2, area.x, area.x + area.width - width),
        y: within(middle.y - height / 2, area.y, area.y + area.height - height),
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
        backgroundColor: "#171a2e",
        webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false, javascript: false },
      });
      // Over a game that fills the screen without owning it, too.
      window.setAlwaysOnTop(true, "screen-saver");
      window.setMenuBarVisibility(false);
      window.once("ready-to-show", () => {
        if (!window.isDestroyed()) {
          window.showInactive();
        }
      });
      this.window = window;
      this.matchId = match.id;
      this.shown = text;
      void this.load(window, match);
      this.timer = setTimeout(() => this.close(), LONGEST_MS);
    } catch (err) {
      // The match goes on without it.
      this.opts.log(`The hand-over window could not be shown: ${err instanceof Error ? err.message : String(err)}`);
      this.close();
    }
  }

  private async load(window: BrowserWindowType, match: BrawlbackMatch): Promise<void> {
    const page = transitionHtml(match, this.opts.themeColor());
    await window
      .loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(page)}`)
      .catch((err: unknown) => this.opts.log(`The hand-over window did not load: ${String(err)}`));
  }

  close(): void {
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    if (this.window && !this.window.isDestroyed()) {
      this.window.destroy();
    }
    this.window = null;
    this.matchId = null;
    this.shown = "";
  }
}
