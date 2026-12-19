import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setAnimationsOff } from "./animations_off";
import { attachListMotion } from "./use_list_motion";

// jsdom lays nothing out and has no Web Animations: each row's place is its data-top, and animate() is recorded.
type Call = { el: HTMLElement; frames: Keyframe[]; options: KeyframeAnimationOptions };
let calls: Call[] = [];
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  calls = [];
  Object.defineProperty(HTMLElement.prototype, "offsetTop", {
    configurable: true,
    get(this: HTMLElement) {
      return Number(this.dataset.top ?? 0);
    },
  });
  HTMLElement.prototype.animate = vi.fn(function (
    this: HTMLElement,
    frames: Keyframe[],
    options: KeyframeAnimationOptions,
  ) {
    calls.push({ el: this, frames, options });
    return { onfinish: null } as unknown as Animation;
  }) as unknown as HTMLElement["animate"];
});

afterEach(() => {
  delete (HTMLElement.prototype as Partial<HTMLElement>).animate;
  delete (HTMLElement.prototype as { offsetTop?: number }).offsetTop;
});

const row = (key: string, top: number) => {
  const li = document.createElement("li");
  li.textContent = key;
  li.dataset.top = String(top);
  return li;
};

describe("attachListMotion", () => {
  it("staggers the rows a list first shows, then animates only what changes", async () => {
    const list = document.createElement("ul");
    const a = row("a", 0);
    const b = row("b", 56);
    list.append(a, b);
    document.body.append(list);
    const detach = attachListMotion(list);

    // First show: both rows rise in, the second a little later.
    expect(calls.map((c) => c.el)).toEqual([a, b]);
    expect(calls[1].options.delay).toBeGreaterThan(calls[0].options.delay ?? 0);

    // A new room at the top: it fades in, the two under it slide down from where they were.
    calls = [];
    const c = row("c", 0);
    a.dataset.top = "56";
    b.dataset.top = "112";
    list.prepend(c);
    await tick();
    expect(calls.find((x) => x.el === c)?.frames[0]).toMatchObject({ opacity: 0 });
    expect(calls.find((x) => x.el === a)?.frames[0]).toMatchObject({ transform: "translate(0px, -56px)" });
    expect(calls.find((x) => x.el === b)?.frames[0]).toMatchObject({ transform: "translate(0px, -56px)" });

    // A room gone: a copy fades where it was, and the row under it slides up.
    calls = [];
    list.removeChild(a);
    b.dataset.top = "56";
    await tick();
    const ghost = list.querySelector<HTMLElement>("[data-list-ghost]");
    expect(ghost?.textContent).toBe("a");
    expect(ghost?.style.top).toBe("56px");
    expect(calls.find((x) => x.el === ghost)?.frames[1]).toMatchObject({ opacity: 0 });
    expect(calls.find((x) => x.el === b)?.frames[0]).toMatchObject({ transform: "translate(0px, 56px)" });

    // The same rows again (a re-render with nothing new): nothing moves.
    calls = [];
    list.append(document.createTextNode(""));
    await tick();
    expect(calls).toEqual([]);
    detach();
  });

  it("animates nothing with Disable Animations on: rows come, go and move at once", async () => {
    setAnimationsOff(true);
    try {
      const list = document.createElement("ul");
      const a = row("a", 0);
      list.append(a);
      document.body.append(list);
      const detach = attachListMotion(list);
      const b = row("b", 0);
      a.dataset.top = "56";
      list.prepend(b);
      await tick();
      list.removeChild(a);
      await tick();
      expect(calls).toEqual([]);
      expect(list.querySelector("[data-list-ghost]")).toBeNull();
      detach();
    } finally {
      setAnimationsOff(false);
    }
  });

  it("does nothing where the engine has no Web Animations", () => {
    delete (HTMLElement.prototype as Partial<HTMLElement>).animate;
    const list = document.createElement("ul");
    list.append(row("a", 0));
    expect(() => attachListMotion(list)()).not.toThrow();
  });
});
