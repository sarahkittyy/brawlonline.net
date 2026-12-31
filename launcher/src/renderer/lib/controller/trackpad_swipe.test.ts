import { beforeEach, describe, expect, it } from "vitest";

import { TrackpadSwipe } from "./trackpad_swipe";

let turned: number[];
let swipe: TrackpadSwipe;
let now: number;

beforeEach(() => {
  turned = [];
  swipe = new TrackpadSwipe((step) => turned.push(step));
  now = 1000;
  document.body.innerHTML = `<div id="page"></div><div role="dialog"><p id="over"></p></div>`;
});

const wheel = (deltaX: number, { deltaY = 0, on = "page", after = 16, ...more } = {}) => {
  now += after;
  const target = document.getElementById(on);
  swipe.onWheel({ deltaX, deltaY, target, timeStamp: now, shiftKey: false, ctrlKey: false, ...more } as any);
};

describe("two fingers sideways on a trackpad", () => {
  it("turn the page once they went far enough, the way they went", () => {
    [20, 30, 30].forEach((x) => wheel(x));
    expect(turned).toEqual([]);
    wheel(30);
    expect(turned).toEqual([1]);
    wheel(-50, { after: 400 });
    wheel(-50);
    expect(turned).toEqual([1, -1]);
  });

  it("turn one page a swipe, however long the trackpad goes on by itself", () => {
    [40, 80].forEach((x) => wheel(x));
    for (let speed = 80; speed > 1; speed *= 0.95) {
      wheel(speed);
    }
    expect(turned).toEqual([1]);
  });

  it("turn the next page with a new swipe while the last one still goes on", () => {
    [40, 80, 60, 30, 12, 6].forEach((x) => wheel(x));
    [30, 60, 60].forEach((x) => wheel(x));
    expect(turned).toEqual([1, 1]);
  });

  it("do nothing up and down, over a pop-up, with Shift or a pinch, or in short separate moves", () => {
    for (let i = 0; i < 8; i++) {
      wheel(30, { deltaY: 40 });
      wheel(30, { on: "over" });
      wheel(30, { shiftKey: true } as object);
      wheel(30, { ctrlKey: true } as object);
    }
    [60, 60].forEach((x) => wheel(x, { after: 400 }));
    expect(turned).toEqual([]);
  });

  it("leave what scrolls sideways itself alone", () => {
    const page = document.getElementById("page")!;
    page.style.overflowX = "auto";
    Object.defineProperties(page, { scrollWidth: { value: 900 }, clientWidth: { value: 300 } });
    [60, 60].forEach((x) => wheel(x));
    expect(turned).toEqual([]);
  });
});
