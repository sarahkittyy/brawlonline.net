import type { GlobalChatLine } from "@social/types";
import log from "electron-log";

/*
 * Says in main.log when the newest global chat line went out of view by itself and came back (board card 2673: lines,
 * the player's and others', go for about a second with the chat left alone; not reproduced). The report says which it
 * was: the line left the list ("gone"), the view moved off it ("below"), or the whole chat was drawn anew. None of them
 * at a time the player saw it: the page had the line in place and the web view didn't paint it. No text and no names.
 */

/** Looked at each frame for this long after a line came or the view moved. */
const WATCH_MS = 5000;
/** Out of view for less than this isn't seen. */
const LOST_MS = 100;
/** Under the view's bottom by more than this is out of view (rounding at a zoom is up to 1 px). */
const BELOW_PX = 4;
/** A chat drawn again this soon after it went was one the player had open. */
const REDRAWN_MS = 10_000;
/** Reports per launch. */
const MAX_REPORTS = 20;

let reports = 0;
let goneAt = -Infinity;

const report = (text: string) => {
  if (reports < MAX_REPORTS) {
    reports++;
    log.warn(`Global chat: ${text}`);
  }
};

/** For tests: as at the launcher's start. */
export const resetLostLineWatch = () => {
  reports = 0;
  goneAt = -Infinity;
};

type Newest = { id: number; key: string; uid: string; text: string; seen: boolean };
type Lost = { at: number; how: "gone" | "below"; most: number; wasPending: boolean };

export class LostLineWatch {
  private lines: GlobalChatLine[] = [];
  private newest: Newest | null = null;
  private lost: Lost | null = null;
  private until = 0;
  private frame: number | undefined;
  private notes: { at: number; what: string }[] = [];

  /** `following`: the view is to be at the bottom (the player hasn't scrolled up). */
  constructor(private readonly view: () => HTMLElement | null, private readonly following: () => boolean) {}

  opened() {
    const away = performance.now() - goneAt;
    if (away < REDRAWN_MS) {
      report(`drawn anew ${Math.round(away)} ms after it went`);
    }
  }

  closed() {
    goneAt = performance.now();
    if (this.frame !== undefined) {
      cancelAnimationFrame(this.frame);
      this.frame = undefined;
    }
  }

  /** What happened, for the next report. */
  note(what: string) {
    this.notes = [...this.notes.slice(-14), { at: performance.now(), what }];
  }

  /** The list drawn now. */
  drew(lines: GlobalChatLine[]) {
    const last = lines[lines.length - 1];
    this.note(`${lines.length} lines to ${last ? last.id || "pending" : "none"}`);
    this.lines = lines;
    const had = this.newest;
    // The server's line in the pending one's place is the same line; a list without the newest is what is looked for.
    const same = had && this.find(had);
    if (had && same) {
      had.id = same.id;
      had.key = same.key;
    }
    if (last && !this.lost && (!had || (same && last !== same))) {
      this.newest = { id: last.id, key: last.key, uid: last.author.uid, text: last.text, seen: false };
    }
    this.watch();
  }

  /** The view moved. */
  scrolled() {
    const el = this.view();
    if (el) {
      this.note(`scroll ${Math.round(el.scrollTop)}+${el.clientHeight}/${el.scrollHeight}`);
    }
    this.watch();
  }

  private find(n: Newest) {
    return (
      this.lines.find((l) => l.key === n.key) ??
      (n.id === 0 ? this.lines.filter((l) => l.author.uid === n.uid && l.text === n.text).pop() : undefined)
    );
  }

  private watch() {
    this.until = performance.now() + WATCH_MS;
    this.frame ??= requestAnimationFrame(this.look);
  }

  private readonly look = () => {
    this.frame = undefined;
    const now = performance.now();
    this.check(now);
    if (now < this.until) {
      this.frame = requestAnimationFrame(this.look);
    } else {
      // Not back in all that time: deleted, or left behind; no more to say about it.
      this.lost = null;
      this.newest = null;
    }
  };

  private check(now: number) {
    const el = this.view();
    const n = this.newest;
    if (!el || !n) {
      return;
    }
    if (!this.following()) {
      this.lost = null;
      n.seen = false;
      return;
    }
    const line = this.find(n);
    // Rows are drawn in the list's order, to its end.
    const row = line && el.children[el.children.length - (this.lines.length - this.lines.indexOf(line))];
    const below = row ? row.getBoundingClientRect().bottom - el.getBoundingClientRect().bottom : 0;
    if (line && below <= BELOW_PX) {
      n.seen = true;
      if (this.lost && now - this.lost.at >= LOST_MS) {
        this.tell(n, this.lost, now);
      }
      this.lost = null;
    } else if (n.seen) {
      this.lost ??= { at: now, how: line ? "below" : "gone", most: 0, wasPending: n.id === 0 };
      this.lost.most = Math.max(this.lost.most, below);
      // Not back in all that time, in a chat that goes on: deleted. The next line is looked at instead.
      if (now - this.lost.at > WATCH_MS) {
        this.lost = null;
        this.newest = null;
      }
    }
  }

  private tell(n: Newest, lost: Lost, now: number) {
    const what = lost.how === "gone" ? "left the list" : `was ${Math.round(lost.most)} px under the view`;
    const whose = lost.wasPending ? "a line being sent" : `line ${n.id}`;
    const before = this.notes.map((e) => `${Math.round(e.at - lost.at)}:${e.what}`).join(", ");
    report(`${whose} ${what} for ${Math.round(now - lost.at)} ms by itself (ms from then: ${before})`);
  }
}
