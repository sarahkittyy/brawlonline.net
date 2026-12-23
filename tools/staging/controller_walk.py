"""Controller mode's check on the real page: every control of every page can be reached with a controller.

    python tools/staging/controller_walk.py --port <remote debugging port> [page ...]

The launcher must run with PPO_REMOTE_DEBUGGING_PORT and a logged-in profile (docs/staging.md), best one of its own. A
simulated Xbox controller moves the focus from every control in the four directions; what no move from the page's first
control leads to is named, and so is what only the mouse can click. Exit code 1 when anything is.
"""
import argparse
import json
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "harness"))
from ppharness import cdp  # noqa: E402

PLAYERS = "[data-testid^=players-rail]"
# ("players": the players' column, which every page has.)
PAGES = ["players", "play", "other-games", "spectate", "replays", "leaderboard", "rulesets", "settings"]

PAD = """(() => {
  if (window.__walk) return;
  const pad = {id: 'Xbox 360 Controller (XInput STANDARD GAMEPAD)', index: 0, connected: true, mapping: 'standard',
    axes: [0, 0, 0, 0], timestamp: 0, buttons: Array.from({length: 17}, () => ({pressed: false, touched: false, value: 0}))};
  navigator.getGamepads = () => [pad, null, null, null];
  const told = new Event('gamepadconnected'); told.gamepad = pad; window.dispatchEvent(told);
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const press = async (button) => { pad.buttons[button].pressed = true; await wait(34); pad.buttons[button].pressed = false; await wait(34); };
  const drawn = (el) => {
    const around = el.matches('input, textarea') ? el.closest('.MuiSwitch-root, .MuiCheckbox-root, .MuiSlider-root, .MuiInputBase-root') ?? el : el;
    const r = around.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && around.checkVisibility({opacityProperty: true, visibilityProperty: true});
  };
  const CONTROL = 'button, a[href], input, select, textarea, [role=button], [role=tab], [role=combobox], [role=menuitem], [role=option]';
  const name = (el) => `${el.tagName.toLowerCase()} "${(el.getAttribute('aria-label') || el.textContent || el.getAttribute('placeholder') || el.dataset.testid || el.className || '').toString().trim().slice(0, 50)}"`;
  const controls = (skip, only) => [...document.querySelectorAll(CONTROL)].filter((el) => !el.disabled && el.getAttribute('aria-disabled') !== 'true'
    && !el.closest('[aria-hidden=true], [inert]') && el.type !== 'hidden' && (el.tabIndex >= 0 || el.matches('[role=tab], [role=menuitem], [role=option]')) && drawn(el) && !(skip && el.closest(skip)) && (!only || el.closest(only)));
  const mouseOnly = (skip, only) => [...document.querySelectorAll('body *')].filter((el) => getComputedStyle(el).cursor === 'pointer'
    && getComputedStyle(el.parentElement).cursor !== 'pointer' && !el.closest(CONTROL + ', label') && !el.querySelector(CONTROL) && drawn(el) && !(skip && el.closest(skip)) && (!only || el.closest(only)));
  window.__walk = {press, wait, name, at: () => name(document.activeElement), async page(skip, only) {
    document.activeElement?.blur?.();
    await press(only ? 3 : 13);
    // (A long list: its first two screens.)
    const all = controls(skip, only).filter((el) => el.getBoundingClientRect().top < innerHeight * 2), first = document.activeElement, seen = new Set([first]), todo = [first];
    let presses = 1, redrawn = 0;
    while (todo.length) {
      const from = todo.shift();
      for (const dir of [12, 13, 14, 15]) {
        if (!from.isConnected || from.matches('input[type=range]') && dir > 13) continue;
        from.focus({preventScroll: true}); from.scrollIntoView({block: 'nearest'});
        await press(dir); presses++;
        const to = document.activeElement;
        if (to !== document.body && !seen.has(to) && !(skip && to.closest(skip)) && (!only || to.closest(only))) { seen.add(to); if (all.includes(to) || redrawn++ < 40) todo.push(to); }
      }
    }
    return {first: name(first), controls: all.length, reached: all.filter((el) => seen.has(el)).length, presses,
      missed: all.filter((el) => el.isConnected && !seen.has(el)).map(name), mouseOnly: mouseOnly(skip, only).map(name)};
  }};
})()"""


def walk(page, only_players):
    """One walk of the page shown: the players' column, or all but it. None when it does not end."""
    skip, only = (None, PLAYERS) if only_players else (PLAYERS, None)
    page.evaluate("void delete window.__walked")
    page.evaluate(f"void __walk.page({json.dumps(skip)}, {json.dumps(only)}).then((r) => (window.__walked = r), (e) => (window.__walked = {{error: String(e)}}))")
    end = time.time() + 120
    while time.time() < end:
        time.sleep(0.5)
        found = page.evaluate("window.__walked ?? null")
        if found is not None:
            return found
    return None


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--port", type=int, required=True)
    ap.add_argument("pages", nargs="*", default=PAGES)
    args = ap.parse_args()
    page = cdp.CdpSession.connect(args.port)
    page.send("Emulation.setFocusEmulationEnabled", {"enabled": True})
    end = time.time() + 30
    while page.evaluate("document.querySelector('[data-testid=controller-mode]')?.dataset.status ?? 'off'") == "off":
        if time.time() > end:
            sys.exit("controller mode did not turn on: is the launcher logged in and on its main page?")
        page.evaluate("document.querySelector('[data-testid=controller-mode]')?.click()")
        time.sleep(1)
    page.evaluate(PAD)
    failed = False
    for name in args.pages:
        page.evaluate(f"location.hash = {json.dumps('#/settings' if name == 'settings' else '#/main/' + ('play' if name == 'players' else name))}")
        time.sleep(2)
        only = name == "players"
        # Lists of players and games are live, and a row drawn anew during the walk was not reached: only what a second
        # walk misses too counts.
        found = walk(page, only)
        if found and found.get("missed"):
            again = walk(page, only)
            if again and "error" not in again:
                again["missed"] = [each for each in again["missed"] if each in found["missed"]]
                found = again
        if not found or "error" in found:
            print(f"{name}: did not finish: {found}")
            failed = True
            continue
        print(f"{name}: {found['controls'] - len(found['missed'])} of {found['controls']} controls reached, from {found['first']} ({found['presses']} presses)", flush=True)
        for what in ("missed", "mouseOnly"):
            for each in found[what]:
                failed = True
                print(f"  {'not reached' if what == 'missed' else 'mouse only'}: {each}")
    page.evaluate("location.hash = '#/main/play'")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
