import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation, useNavigate } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// The settings store reads the app's settings when it loads (use_settings.ts).
const updateSettings = vi.hoisted(() => {
  const update = vi.fn(async (_updates: { key: string; value: unknown }[]) => undefined);
  (window as any).launcher = {
    settings: {
      getAppSettingsSync: () => ({ previousVersion: null, settings: { themeColor: null, launcherFont: "game" } }),
      updateSettings: update,
    },
    common: { listSystemFonts: async () => ["Arial", "Bahnschrift", "Comic Sans MS", "Segoe UI"] },
  };
  return update;
});

import { useSettingsStore } from "@/lib/hooks/use_settings";
import { ThemeColorSetting } from "@/pages/settings/appearance_settings/theme_color/theme_color";
import { useShownLauncherFont, useShownThemeColor, useThemeColorDraft } from "@/styles/game_theme_provider";
import { DEFAULT_THEME_COLOR } from "@/styles/theme_color";

import { ThemeColorButton } from "./theme_color_button";
import { ThemeColorPicker } from "./theme_color_picker";
import { THEME_COLOR_PICKER_PAGE, THEME_COLOR_SETTINGS_PAGE, useThemeColorPickerOpen } from "./use_theme_color_picker";

let shown = "";
let shownFont = "";
let path = "";
let navigateTo: (to: string) => void = () => undefined;
const Probe = () => {
  shown = useShownThemeColor();
  shownFont = useShownLauncherFont();
  path = useLocation().pathname;
  navigateTo = useNavigate();
  return null;
};

const renderApp = (at: string) =>
  render(
    <MemoryRouter initialEntries={[at]}>
      <Routes>
        <Route path="/settings/*" element={<ThemeColorSetting />} />
        <Route
          path="/main/*"
          element={
            <div>
              main page <ThemeColorButton />
            </div>
          }
        />
      </Routes>
      <ThemeColorPicker />
      <Probe />
    </MemoryRouter>,
  );

const setThemeColor = (value: string | null) =>
  act(() => useSettingsStore.getState().applyUpdates([{ key: "themeColor", value }]));
const setLauncherFont = (value: string) =>
  act(() => useSettingsStore.getState().applyUpdates([{ key: "launcherFont", value }]));

describe("Theme Color", () => {
  afterEach(cleanup);

  beforeEach(() => {
    updateSettings.mockClear();
    setThemeColor(null);
    setLauncherFont("game");
    useThemeColorPickerOpen.setState({ open: false, returnTo: null });
    useThemeColorDraft.setState({ draft: undefined, font: undefined });
  });

  it("shows PM's blue, the default, with no reset while no colour is chosen", () => {
    renderApp(THEME_COLOR_SETTINGS_PAGE);
    const swatch = screen.getByRole("button", { name: "Change theme color" });
    expect(DEFAULT_THEME_COLOR).toBe("#5463c8");
    expect(swatch.style.background).toBe("rgb(84, 99, 200)");
    expect(shown).toBe(DEFAULT_THEME_COLOR);
    expect(screen.queryByRole("button", { name: "Reset to default" })).toBeNull();
  });

  it("offers a reset once a colour is chosen, and it goes back to the default", async () => {
    setThemeColor("#d33c3c");
    renderApp(THEME_COLOR_SETTINGS_PAGE);
    expect(screen.getByRole("button", { name: "Change theme color" }).style.background).toBe("rgb(211, 60, 60)");
    expect(shown).toBe("#d33c3c");

    fireEvent.click(screen.getByRole("button", { name: "Reset to default" }));
    await waitFor(() => expect(updateSettings).toHaveBeenCalledWith([{ key: "themeColor", value: null }]));
    expect(shown).toBe(DEFAULT_THEME_COLOR);
    expect(screen.queryByRole("button", { name: "Reset to default" })).toBeNull();
  });

  it("opens the wheel over the main page, shows a picked colour before Apply, and Cancel puts it back", async () => {
    setThemeColor("#d33c3c");
    renderApp(THEME_COLOR_SETTINGS_PAGE);
    fireEvent.click(screen.getByRole("button", { name: "Change theme color" }));
    expect(path).toBe(THEME_COLOR_PICKER_PAGE);
    expect(screen.getByText("main page")).toBeTruthy();
    const wheel = screen.getByRole("slider", { name: "Color wheel" });
    expect(shown).toBe("#d33c3c");

    // Left on the wheel, away from red: the launcher takes it at once, the setting stays.
    for (let i = 0; i < 12; i++) {
      fireEvent.keyDown(wheel, { key: "ArrowLeft" });
    }
    await waitFor(() => expect(shown).not.toBe("#d33c3c"));
    expect(useSettingsStore.getState().settings.themeColor).toBe("#d33c3c");

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(path).toBe(THEME_COLOR_SETTINGS_PAGE);
    expect(shown).toBe("#d33c3c");
    expect(updateSettings).not.toHaveBeenCalled();
    expect(screen.queryByRole("slider", { name: "Color wheel" })).toBeNull();
  });

  it("moves the wheel's marker the arrow's way, as far as the edge", () => {
    setThemeColor("#d33c3c");
    renderApp(THEME_COLOR_SETTINGS_PAGE);
    fireEvent.click(screen.getByRole("button", { name: "Change theme color" }));
    const wheel = screen.getByRole("slider", { name: "Color wheel" });
    const marker = () =>
      ((wheel.lastElementChild as HTMLElement).style.transform.match(/-?[\d.]+(?=px)/g) ?? []).map(Number);
    const press = (key: string, times: number) => {
      for (let i = 0; i < times; i++) {
        fireEvent.keyDown(wheel, { key });
      }
      return marker();
    };
    const [x0, y0] = marker();
    const [x1, y1] = press("ArrowLeft", 2);
    expect(x1).toBeCloseTo(x0 - 15, 3);
    expect(y1).toBeCloseTo(y0, 3);
    const [x2, y2] = press("ArrowUp", 2);
    expect(x2).toBeCloseTo(x1, 3);
    expect(y2).toBeCloseTo(y1 - 15, 3);
    expect(Math.hypot(...press("ArrowDown", 80))).toBeCloseTo(150, 3);
  });

  it("saves the picked colour on Apply", async () => {
    renderApp(THEME_COLOR_SETTINGS_PAGE);
    fireEvent.click(screen.getByRole("button", { name: "Change theme color" }));
    const wheel = screen.getByRole("slider", { name: "Color wheel" });
    for (let i = 0; i < 10; i++) {
      fireEvent.keyDown(wheel, { key: "ArrowUp" });
    }
    await waitFor(() => expect(shown).not.toBe(DEFAULT_THEME_COLOR));
    const picked = shown;

    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(path).toBe(THEME_COLOR_SETTINGS_PAGE));
    expect(updateSettings).toHaveBeenCalledWith([{ key: "themeColor", value: picked }]);
    expect(useSettingsStore.getState().settings.themeColor).toBe(picked);
    expect(shown).toBe(picked);
    expect(screen.getByRole("button", { name: "Reset to default" })).toBeTruthy();
  });

  it("takes a typed hex code at once and saves it exactly on Apply", async () => {
    setThemeColor("#d33c3c");
    renderApp(THEME_COLOR_SETTINGS_PAGE);
    fireEvent.click(screen.getByRole("button", { name: "Change theme color" }));
    const field = screen.getByRole("textbox", { name: "Hex code" }) as HTMLInputElement;
    expect(field.value).toBe("#d33c3c");

    fireEvent.focus(field);
    fireEvent.change(field, { target: { value: "2a9d" } });
    expect(field.getAttribute("aria-invalid")).toBe("true");
    expect(shown).toBe("#d33c3c");
    fireEvent.change(field, { target: { value: "2A9D8F" } });
    expect(field.getAttribute("aria-invalid")).toBe("false");
    expect(shown).toBe("#2a9d8f");
    expect(useSettingsStore.getState().settings.themeColor).toBe("#d33c3c");
    fireEvent.blur(field);
    expect(field.value).toBe("#2a9d8f");

    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(path).toBe(THEME_COLOR_SETTINGS_PAGE));
    expect(updateSettings).toHaveBeenCalledWith([{ key: "themeColor", value: "#2a9d8f" }]);
  });

  it("puts a typed colour outside the wheel's lightness on its nearest ring, and the wheel takes over once moved", async () => {
    renderApp(THEME_COLOR_SETTINGS_PAGE);
    fireEvent.click(screen.getByRole("button", { name: "Change theme color" }));
    const field = screen.getByRole("textbox", { name: "Hex code" }) as HTMLInputElement;
    fireEvent.focus(field);
    fireEvent.change(field, { target: { value: "#000000" } });
    fireEvent.blur(field);
    expect(field.value).not.toBe("#000000");
    expect(shown).toBe(field.value);

    const ring = shown;
    fireEvent.keyDown(screen.getByRole("slider", { name: "Color wheel" }), { key: "ArrowUp" });
    await waitFor(() => expect(shown).not.toBe(ring));
    expect(field.value).toBe(shown);
  });

  it("has a reset icon by Apply only while a colour is chosen, which saves the default and closes", async () => {
    renderApp("/main/replays/list");
    fireEvent.click(screen.getByRole("button", { name: "Theme Color" }));
    expect(screen.queryByRole("button", { name: "Reset to default" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));

    setThemeColor("#d33c3c");
    fireEvent.click(screen.getByRole("button", { name: "Theme Color" }));
    fireEvent.keyDown(screen.getByRole("slider", { name: "Color wheel" }), { key: "ArrowLeft" });
    await waitFor(() => expect(shown).not.toBe("#d33c3c"));
    const reset = screen.getByRole("button", { name: "Reset to default" });
    fireEvent.mouseOver(reset);
    expect((await screen.findByRole("tooltip")).textContent).toBe("Reset to default");

    fireEvent.click(reset);
    await waitFor(() => expect(useThemeColorPickerOpen.getState().open).toBe(false));
    expect(updateSettings).toHaveBeenCalledWith([{ key: "themeColor", value: null }]);
    expect(useSettingsStore.getState().settings.themeColor).toBeNull();
    expect(shown).toBe(DEFAULT_THEME_COLOR);
    expect(path).toBe("/main/replays/list");
  });

  it("shows a picked font at once, puts it back on Cancel and saves it with the colour on Apply", async () => {
    renderApp(THEME_COLOR_SETTINGS_PAGE);
    fireEvent.click(screen.getByRole("button", { name: "Change theme color" }));
    const fonts = screen.getByRole("radiogroup", { name: "Font" });
    expect(Array.from(fonts.querySelectorAll("button")).map((b) => b.getAttribute("aria-label"))).toEqual([
      "Game",
      "System",
      "TF2 Build",
      "Pick Your Own",
    ]);
    expect(Array.from(fonts.querySelectorAll("button")).every((b) => b.textContent === "Aa")).toBe(true);
    expect(screen.getByRole("radio", { name: "Game" }).getAttribute("aria-checked")).toBe("true");

    fireEvent.click(screen.getByRole("radio", { name: "System" }));
    expect(shownFont).toBe("system");
    expect(screen.getByRole("radio", { name: "System" }).getAttribute("aria-checked")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(shownFont).toBe("game");
    expect(updateSettings).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Change theme color" }));
    fireEvent.click(screen.getByRole("radio", { name: "System" }));
    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(path).toBe(THEME_COLOR_SETTINGS_PAGE));
    expect(updateSettings).toHaveBeenCalledWith([
      { key: "themeColor", value: DEFAULT_THEME_COLOR },
      { key: "launcherFont", value: "system" },
    ]);
    expect(useSettingsStore.getState().settings.launcherFont).toBe("system");
    expect(shownFont).toBe("system");
  });

  it("offers TF2 Build, drawn in it, and saves it on Apply", async () => {
    renderApp(THEME_COLOR_SETTINGS_PAGE);
    fireEvent.click(screen.getByRole("button", { name: "Change theme color" }));
    const tf2 = screen.getByRole("radio", { name: "TF2 Build" });
    expect(tf2.style.fontFamily).toMatch(/^"TF2 Build", /);
    fireEvent.click(tf2);
    expect(shownFont).toBe("tf2");
    expect(tf2.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(path).toBe(THEME_COLOR_SETTINGS_PAGE));
    expect(updateSettings).toHaveBeenCalledWith([
      { key: "themeColor", value: DEFAULT_THEME_COLOR },
      { key: "launcherFont", value: "tf2" },
    ]);
  });

  it("Pick Your Own lists the installed fonts in their own fonts, finds one by name and saves it on Apply", async () => {
    renderApp(THEME_COLOR_SETTINGS_PAGE);
    fireEvent.click(screen.getByRole("button", { name: "Change theme color" }));
    fireEvent.click(screen.getByRole("radio", { name: "Pick Your Own" }));
    const list = await screen.findByRole("listbox", { name: "Pick Your Own" });
    const options = Array.from(list.querySelectorAll("li"));
    expect(options.map((o) => o.textContent)).toEqual(["Arial", "Bahnschrift", "Comic Sans MS", "Segoe UI"]);
    expect(options[2].style.fontFamily).toMatch(/^"Comic Sans MS"/);

    // Escape closes the list only.
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Search" }), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
    expect(useThemeColorPickerOpen.getState().open).toBe(true);

    fireEvent.click(screen.getByRole("radio", { name: "Pick Your Own" }));
    fireEvent.change(await screen.findByRole("textbox", { name: "Search" }), { target: { value: "sans" } });
    expect(Array.from(screen.getByRole("listbox").querySelectorAll("li")).map((o) => o.textContent)).toEqual([
      "Comic Sans MS",
    ]);
    fireEvent.click(screen.getByRole("option", { name: "Comic Sans MS" }));
    expect(shownFont).toBe("family:Comic Sans MS");
    const own = screen.getByRole("radio", { name: "Pick Your Own" });
    expect(own.getAttribute("aria-checked")).toBe("true");
    expect(own.style.fontFamily).toMatch(/^"Comic Sans MS"/);

    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(path).toBe(THEME_COLOR_SETTINGS_PAGE));
    expect(updateSettings).toHaveBeenCalledWith([
      { key: "themeColor", value: DEFAULT_THEME_COLOR },
      { key: "launcherFont", value: "family:Comic Sans MS" },
    ]);
  });

  it("offers the reset for a font other than Brawl's, and it puts Brawl's back", async () => {
    setLauncherFont("system");
    renderApp("/main/replays/list");
    fireEvent.click(screen.getByRole("button", { name: "Theme Color" }));
    expect(screen.getByRole("radio", { name: "System" }).getAttribute("aria-checked")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Reset to default" }));
    await waitFor(() => expect(useThemeColorPickerOpen.getState().open).toBe(false));
    expect(updateSettings).toHaveBeenCalledWith([
      { key: "themeColor", value: null },
      { key: "launcherFont", value: "game" },
    ]);
    expect(shownFont).toBe("game");
  });

  it("closes without saving on Escape or when the main page is left", async () => {
    renderApp(THEME_COLOR_SETTINGS_PAGE);
    fireEvent.click(screen.getByRole("button", { name: "Change theme color" }));
    fireEvent.keyDown(screen.getByRole("slider", { name: "Color wheel" }), { key: "ArrowUp" });
    await waitFor(() => expect(shown).not.toBe(DEFAULT_THEME_COLOR));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(path).toBe(THEME_COLOR_SETTINGS_PAGE);
    expect(shown).toBe(DEFAULT_THEME_COLOR);

    fireEvent.click(screen.getByRole("button", { name: "Change theme color" }));
    fireEvent.keyDown(screen.getByRole("slider", { name: "Color wheel" }), { key: "ArrowUp" });
    await waitFor(() => expect(shown).not.toBe(DEFAULT_THEME_COLOR));
    act(() => navigateTo("/settings/advanced-settings"));
    expect(useThemeColorPickerOpen.getState().open).toBe(false);
    expect(shown).toBe(DEFAULT_THEME_COLOR);
    expect(updateSettings).not.toHaveBeenCalled();
  });

  it("opens from the header's palette over the page it is on, and closing it stays there", async () => {
    renderApp("/main/replays/list");
    fireEvent.click(screen.getByRole("button", { name: "Theme Color" }));
    const wheel = screen.getByRole("slider", { name: "Color wheel" });
    expect(path).toBe("/main/replays/list");

    fireEvent.keyDown(wheel, { key: "ArrowUp" });
    await waitFor(() => expect(shown).not.toBe(DEFAULT_THEME_COLOR));
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(path).toBe("/main/replays/list");
    expect(shown).toBe(DEFAULT_THEME_COLOR);
    expect(screen.queryByRole("slider", { name: "Color wheel" })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Theme Color" }));
    fireEvent.keyDown(screen.getByRole("slider", { name: "Color wheel" }), { key: "ArrowUp" });
    await waitFor(() => expect(shown).not.toBe(DEFAULT_THEME_COLOR));
    const picked = shown;
    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(useThemeColorPickerOpen.getState().open).toBe(false));
    expect(path).toBe("/main/replays/list");
    expect(updateSettings).toHaveBeenCalledWith([{ key: "themeColor", value: picked }]);

    fireEvent.click(screen.getByRole("button", { name: "Theme Color" }));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(path).toBe("/main/replays/list");
    expect(useThemeColorPickerOpen.getState().open).toBe(false);
  });
});
