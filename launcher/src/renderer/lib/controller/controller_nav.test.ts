import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { act, move, scroll } from "./controller_nav";

/** jsdom draws nothing: every element with data-box="left top width height" is there. */
const boxOfData = (el: Element) => {
  const [left, top, width, height] = (el.getAttribute("data-box") ?? "0 0 0 0").split(" ").map(Number);
  return { left, top, width, height, right: left + width, bottom: top + height, x: left, y: top } as DOMRect;
};

const at = () => document.activeElement?.id || document.activeElement?.tagName;
const noSettings = () => {};

beforeEach(() => {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    return boxOfData(this);
  });
  document.elementFromPoint = (x, y) =>
    Array.from(document.querySelectorAll("[data-box]"))
      .reverse()
      .find((el) => {
        const { left, right, top, bottom } = boxOfData(el);
        return x >= left && x <= right && y >= top && y <= bottom;
      }) ?? null;
  window.location.hash = "#/main/play";
});
afterEach(() => {
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const PAGE = `
  <aside data-testid="sidebar">
    <a id="play" data-testid="nav-play" aria-current="page" href="#/main/play" data-box="0 100 200 40">Play</a>
    <a id="games" data-testid="nav-games" href="#/main/games" data-box="0 142 200 40">Games</a>
    <button id="cog" data-box="0 800 30 30"></button>
  </aside>
  <main>
    <button id="launch" data-box="600 20 200 40"></button>
    <button id="ranked" data-box="240 200 120 30"></button>
    <button id="unranked" data-box="240 160 120 30"></button>
    <button id="off" disabled data-box="240 240 120 30"></button>
    <div id="room1" role="button" tabindex="0" data-box="240 300 800 50"><span data-player-menu="" id="name1" data-box="250 310 50 20"></span></div>
    <div id="room2" role="button" tabindex="0" data-box="240 350 800 50"><button id="invite2" data-box="980 360 30 30"></button></div>
    <div id="room3" role="button" tabindex="0" data-box="240 400 800 50"><button id="invite3" data-box="980 410 30 30"></button></div>
  </main>
  <aside data-testid="players-rail">
    <ul><li><div id="friend" role="button" tabindex="0" data-box="1100 340 250 40"></div></li></ul>
  </aside>`;

const press = (...dirs: ("up" | "down" | "left" | "right")[]) => {
  const path = [];
  for (const dir of dirs) {
    move(dir);
    path.push(at());
  }
  return path;
};

describe("moving around the page", () => {
  beforeEach(() => {
    document.body.innerHTML = PAGE;
  });

  it("starts at the page's first control, not in the sidebar", () => {
    expect(press("down")).toEqual(["launch"]);
  });

  it("goes down the column, past what is off, and stops at its end", () => {
    document.getElementById("unranked")!.focus();
    expect(press("down", "down", "down", "down", "down")).toEqual(["ranked", "room1", "room2", "room3", "room3"]);
  });

  it("goes into a row's own buttons and back, and from one row's button to the next row's", () => {
    document.getElementById("room2")!.focus();
    expect(press("right", "down", "left", "up")).toEqual(["invite2", "invite3", "room3", "room2"]);
  });

  it("goes into the buttons drawn over a row that can't hold them, and on down from them", () => {
    const row = (n: number, top: number) => `
      <div>
        <button id="row${n}" data-box="240 ${top} 800 50"></button>
        <span><button id="star${n}" data-box="960 ${top + 10} 30 30"></button><button id="play${n}" data-box="1000 ${
      top + 10
    } 30 30"></button></span>
      </div>`;
    document.querySelector("main")!.innerHTML = row(1, 100) + row(2, 150);
    document.getElementById("row1")!.focus();
    expect(press("right", "right", "left", "left", "down")).toEqual(["star1", "play1", "star1", "row1", "row2"]);
    document.getElementById("play1")!.focus();
    expect(press("down", "up")).toEqual(["play2", "play1"]);
  });

  it("passes over no band, though nothing in it is right above or below", () => {
    document.querySelector("main")!.innerHTML = `
      <button id="launch" data-box="800 20 200 40"></button>
      <div data-controller-band="" data-box="240 80 800 30">
        <button id="chip1" data-box="240 80 80 30"></button><button id="chip2" data-box="330 80 80 30"></button>
      </div>
      <section data-controller-band="start" data-box="240 130 800 120">
        <button id="unranked" data-box="250 140 120 30"></button><button id="switch" data-box="420 144 24 24"></button>
        <button id="ranked" data-box="250 180 120 30"></button>
      </section>
      <button id="create" data-box="800 280 150 30"></button>`;
    document.getElementById("launch")!.focus();
    expect(press("down", "down", "down", "down")).toEqual(["chip2", "unranked", "ranked", "create"]);
    expect(press("up", "up", "up", "up")).toEqual(["ranked", "unranked", "chip1", "launch"]);
    document.getElementById("switch")!.focus();
    expect(press("down")).toEqual(["ranked"]);
    // Its buttons are off (a search is starting): on to what is after it.
    document.querySelectorAll("section button").forEach((el) => el.setAttribute("disabled", ""));
    document.getElementById("chip2")!.focus();
    expect(press("down", "up")).toEqual(["create", "chip2"]);
  });

  it("goes from column to column sideways only", () => {
    document.getElementById("room1")!.focus();
    expect(press("right")).toEqual(["friend"]);
    expect(press("down", "up", "left")).toEqual(["friend", "friend", "room2"]);
    document.getElementById("ranked")!.focus();
    expect(press("left", "down", "up")).toEqual(["games", "cog", "games"]);
  });

  it("starts again where the control was when it is gone from the page", () => {
    document.getElementById("ranked")!.focus();
    press("down");
    const room = document.getElementById("room1")!;
    room.remove();
    expect(at()).toBe("BODY");
    expect(press("down")).toEqual(["room2"]);
  });
});

/** The pages in the bar under the page (page_bar.tsx), as controller mode has them. */
const BAR_PAGE = `
  <main>
    <button id="far" data-box="20 100 120 30"></button>
    <button id="low" data-box="20 700 120 30"></button>
  </main>
  <aside data-testid="sidebar" data-bar="">
    <button id="logo" data-box="300 800 36 36"></button>
    <a id="play" data-testid="nav-play" href="#/main/play" data-box="350 800 36 36">Play</a>
    <a id="games" data-testid="nav-games" aria-current="page" href="#/main/games" data-box="390 800 90 36">Games</a>
    <button id="cog" data-box="500 800 30 30"></button>
  </aside>
  <aside data-testid="players-rail">
    <ul><li><div id="friend" role="button" tabindex="0" data-box="1100 340 250 40"></div></li></ul>
  </aside>`;

describe("the bar under the page", () => {
  beforeEach(() => {
    document.body.innerHTML = BAR_PAGE;
  });

  it("is past the page's last control, at the page that is open, and up goes back", () => {
    document.getElementById("far")!.focus();
    expect(press("down", "down", "up")).toEqual(["low", "games", "low"]);
  });

  it("is moved along sideways, on to the players and never into the page", () => {
    document.getElementById("games")!.focus();
    expect(press("left", "left", "left")).toEqual(["play", "logo", "logo"]);
    document.getElementById("cog")!.focus();
    expect(press("right")).toEqual(["friend"]);
  });

  it("is not where a move sideways from the page goes", () => {
    document.getElementById("low")!.focus();
    expect(press("right")).toEqual(["friend"]);
  });
});

describe("the buttons", () => {
  beforeEach(() => {
    document.body.innerHTML = PAGE;
  });

  it("A presses what has the focus, where it is", () => {
    const clicked = vi.fn();
    const ranked = document.getElementById("ranked")!;
    ranked.addEventListener("click", (e) => clicked(e.clientX, e.clientY));
    ranked.focus();
    act("confirm", noSettings);
    expect(clicked).toHaveBeenCalledExactlyOnceWith(300, 215);
  });

  it("the menu button opens the player menu of the row's name", () => {
    const opened = vi.fn();
    document.getElementById("name1")!.addEventListener("contextmenu", opened);
    document.getElementById("room1")!.focus();
    act("menu", noSettings);
    expect(opened).toHaveBeenCalledOnce();
  });

  it("the menu button opens a row's own menu, and the player menu on a name in it", () => {
    document.body.innerHTML = `
      <main><div id="game" role="button" tabindex="0" data-row-menu="" data-box="240 300 800 50">
        <button id="who" data-box="250 310 50 20"><span data-player-menu="" id="name" data-box="250 310 50 20"></span></button>
        <button id="star" data-box="900 310 30 30"></button>
      </div></main>`;
    const opened: string[] = [];
    document.body.addEventListener("contextmenu", (e) => opened.push((e.target as Element).id));
    for (const id of ["game", "star", "who"]) {
      document.getElementById(id)!.focus();
      act("menu", noSettings);
    }
    expect(opened).toEqual(["game", "game", "name"]);
  });

  it("A plays a row that a click only selects", () => {
    const heard: string[] = [];
    const ranked = document.getElementById("ranked")!;
    ranked.setAttribute("data-double-click", "");
    ranked.addEventListener("click", () => heard.push("click"));
    ranked.addEventListener("dblclick", () => heard.push("dblclick"));
    ranked.focus();
    act("confirm", noSettings);
    expect(heard).toEqual(["click", "dblclick"]);
  });

  it("Y goes to the players and back, the shoulder buttons turn the page, Start opens Settings", () => {
    act("friends", noSettings);
    expect(at()).toBe("friend");
    act("friends", noSettings);
    expect(at()).toBe("launch");
    const games = vi.fn((e: Event) => e.preventDefault());
    document.getElementById("games")!.addEventListener("click", games);
    act("nextPage", noSettings);
    act("prevPage", noSettings);
    expect(games).toHaveBeenCalledTimes(2);
    const settings = vi.fn();
    act("settings", settings);
    expect(settings).toHaveBeenCalledOnce();
  });

  it("steps a slider sideways, as React hears it", () => {
    document.querySelector(
      "main",
    )!.innerHTML = `<div class="MuiSlider-root" data-box="240 160 120 30"><input id="slider" type="range" min="0" max="10" value="4"></div>`;
    const changed = vi.fn();
    const slider = document.getElementById("slider") as HTMLInputElement;
    slider.addEventListener("input", () => changed(slider.value));
    slider.focus();
    press("right", "right", "left");
    expect(changed.mock.calls).toEqual([["5"], ["6"], ["5"]]);
  });

  it("moves a slider that has only marks (step any)", () => {
    document.querySelector(
      "main",
    )!.innerHTML = `<div class="MuiSlider-root" data-box="240 160 120 30"><input id="slider" type="range" min="0" max="2" step="any" value="1"></div>`;
    const changed = vi.fn();
    const slider = document.getElementById("slider") as HTMLInputElement;
    slider.addEventListener("input", () => changed(Number(slider.value) > 1));
    slider.focus();
    press("right");
    expect(changed.mock.calls).toEqual([[true]]);
  });

  it("gives a slider of our own (the colour wheel) the arrow keys, and leaves it up or down", () => {
    document.querySelector(
      "main",
    )!.innerHTML = `<div id="wheel" role="slider" tabindex="0" data-box="240 160 300 300"></div>
      <button id="apply" data-box="240 500 80 30"></button>`;
    const keys: string[] = [];
    const wheel = document.getElementById("wheel")!;
    wheel.addEventListener("keydown", (e) => keys.push(e.key));
    wheel.focus();
    expect(press("left", "right", "down")).toEqual(["wheel", "wheel", "apply"]);
    expect(keys).toEqual(["ArrowLeft", "ArrowRight"]);
  });

  it("A takes hold of the colour wheel, so up and down move in it too, until A or B lets go", () => {
    document.querySelector(
      "main",
    )!.innerHTML = `<div id="wheel" role="slider" tabindex="0" data-box="240 160 300 300"></div>
      <button id="apply" data-box="240 500 80 30"></button>`;
    const keys: string[] = [];
    const wheel = document.getElementById("wheel")!;
    document.addEventListener("keydown", (e) => keys.push(e.key), { once: false });
    wheel.focus();
    act("confirm", noSettings);
    expect(wheel.hasAttribute("data-controller-grabbed")).toBe(true);
    expect(press("up", "down", "left")).toEqual(["wheel", "wheel", "wheel"]);
    // B only lets go: the picker, which Escape closes, stays.
    act("back", noSettings);
    expect(wheel.hasAttribute("data-controller-grabbed")).toBe(false);
    expect(keys).toEqual(["ArrowUp", "ArrowDown", "ArrowLeft"]);
    act("confirm", noSettings);
    act("confirm", noSettings);
    expect(press("down")).toEqual(["apply"]);
  });
});

describe("the theme's colour wheel", () => {
  it("follows the stick itself once A has hold of it: no arrow keys, and the ring stays", () => {
    document.body.innerHTML = `<main><div id="wheel" role="slider" tabindex="0" data-color-wheel="" data-box="240 160 300 300"></div>
      <button id="apply" data-box="240 500 80 30"></button></main>`;
    const keys: string[] = [];
    const wheel = document.getElementById("wheel")!;
    wheel.addEventListener("keydown", (e) => keys.push(e.key));
    wheel.focus();
    act("confirm", noSettings);
    expect(press("up", "down", "left")).toEqual(["wheel", "wheel", "wheel"]);
    expect(keys).toEqual([]);
    act("confirm", noSettings);
    expect(press("left", "down")).toEqual(["wheel", "apply"]);
    expect(keys).toEqual(["ArrowLeft"]);
  });
});

describe("the right stick", () => {
  /** A list 200 px high of four rows, 100 px each: jsdom has no layout, so the boxes follow its scrollTop. */
  const list = () => {
    document.body.innerHTML = `<main><div id="list" style="overflow-y: auto" data-box="0 100 300 200">
      ${[0, 1, 2, 3].map((i) => `<button id="row${i}" data-box="0 ${100 + i * 100} 300 100"></button>`).join("")}
    </div></main>`;
    const el = document.getElementById("list")!;
    let top = 0;
    Object.defineProperties(el, {
      clientHeight: { value: 200 },
      scrollHeight: { value: 400 },
      scrollTop: {
        get: () => top,
        set: (to: number) => {
          top = Math.max(0, Math.min(200, to));
          el.querySelectorAll("button").forEach((b, i) => (b.dataset.box = `0 ${100 + i * 100 - top} 300 100`));
        },
      },
    });
    return el;
  };

  it("scrolls the list and leaves the focus where it is", () => {
    const el = list();
    document.getElementById("row0")!.focus();
    scroll("down", 50);
    expect(el.scrollTop).toBe(55);
    scroll("up", 20);
    expect(el.scrollTop).toBe(33);
    expect(at()).toBe("row0");
  });

  it("the next move goes on from what is on the screen", () => {
    const el = list();
    document.getElementById("row0")!.focus();
    for (let i = 0; i < 6; i++) {
      scroll("down", 50);
    }
    expect(el.scrollTop).toBe(200);
    expect(press("down")).toEqual(["row2"]);
  });

  it("finds the page's list with nothing picked", () => {
    const el = list();
    scroll("down", 50);
    expect(el.scrollTop).toBe(55);
  });
});

describe("with a pop-up open", () => {
  let escaped: string[] = [];
  beforeEach(() => {
    escaped = [];
    document.body.innerHTML = `<div id="root" aria-hidden="true">${PAGE}</div>
      <div class="MuiModal-root" id="dialog" data-box="300 100 600 600"><div role="dialog" tabindex="-1" id="box" data-box="300 100 600 600">
        <button id="yes" data-box="320 600 80 30"></button><button id="no" data-box="420 600 80 30"></button>
      </div></div>`;
    document.getElementById("dialog")!.addEventListener("keydown", (e) => escaped.push(e.key));
    document.getElementById("box")!.focus();
  });

  it("stays inside it", () => {
    expect(press("down", "right", "right", "up", "left", "left")).toEqual(["yes", "no", "no", "no", "yes", "yes"]);
  });

  it("changes nothing behind it: no page turned, no Settings, no players", () => {
    const games = vi.fn();
    document.getElementById("games")!.addEventListener("click", games);
    const settings = vi.fn();
    document.getElementById("yes")!.focus();
    act("nextPage", settings);
    act("friends", settings);
    act("settings", settings);
    expect(games).not.toHaveBeenCalled();
    expect(settings).not.toHaveBeenCalled();
    expect(at()).toBe("yes");
  });

  it("B closes it alone: Escape reaches it once", () => {
    const outside = vi.fn();
    document.getElementById("root")!.addEventListener("keydown", outside);
    act("back", noSettings);
    expect(escaped).toEqual(["Escape"]);
    expect(outside).not.toHaveBeenCalled();
  });
});

describe("after a pop-up that opened by itself", () => {
  it("starts on the page, not at what is where the pop-up's button was", () => {
    document.body.innerHTML = `${PAGE}<div id="news" role="dialog" data-box="0 90 300 200"><button id="close" data-box="10 145 30 30"></button></div>`;
    expect(press("down")).toEqual(["close"]);
    document.getElementById("news")!.remove();
    expect(press("down")).toEqual(["launch"]);
  });
});

describe("the set-up's page", () => {
  it("B does not skip it, as Escape does", () => {
    window.location.hash = "#/landing";
    const key = vi.fn();
    document.addEventListener("keydown", key);
    act("back", noSettings);
    document.removeEventListener("keydown", key);
    expect(key).not.toHaveBeenCalled();
  });
});
