import type { ListingItem } from "@skins/types";
import type { StageLibrary } from "@stages/types";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useSkinsView } from "../skins/skins_store";
import { fixtureApi, fixtureLibrary, listed, MELEE, NIGHT, WIDE } from "./fixture";
import { stagePlaces } from "./places";
import { StageDetails } from "./stage_details";
import { StagesPage } from "./stages_page";
import { stagesCame, useStages } from "./stages_store";

const fresh = useStages.getState();
let library: StageLibrary;
let stages: ReturnType<typeof fixtureApi>;

const setUp = (listing?: ListingItem[]) => {
  library = fixtureLibrary();
  stages = fixtureApi(library, listing);
  (window as any).launcher = {
    stages,
    music: { art: async () => ({ folder: "music/stages/pplus", names: ["1", "1_icon", "1_L"] }) },
    skins: {
      listingDownloads: async () => ({}),
      aboutMod: async () => ({ authorPage: null, description: "", credits: [] }),
      onListingProgress: () => () => undefined,
    },
    shell: { openExternal: vi.fn() },
    utils: { getFilePath: (file: File) => `C:/pictures/${file.name}` },
  };
};

beforeEach(() => {
  useStages.setState(fresh, true);
  useSkinsView.setState({ build: "pplus" });
  setUp();
});
afterEach(cleanup);

const open = async (view: "stages" | "downloaded" | "install") => {
  useStages.setState({ view });
  render(
    <>
      <StagesPage builds={[{ id: "vbrawl", name: "Brawl" }]} />
      <StageDetails builds={[]} />
    </>,
  );
  await waitFor(() => expect(useStages.getState().library).not.toBeNull());
};

describe("the stages of the stage select", () => {
  it("come in its order, each with its layouts", () => {
    const places = stagePlaces([...fixtureLibrary().layouts].reverse(), "pplus");
    expect(places.map((p) => [p.name, p.layouts.length])).toEqual([
      ["Final Destination", 1],
      ["Battlefield", 2],
    ]);
  });

  it("each show one of the player's, or the game's own", async () => {
    await open("stages");
    fireEvent.click(await screen.findByTestId("stage-1"));
    const names = () => screen.getAllByTestId("stage-skin").map((r) => r.querySelector("b")!.textContent);
    // Those that play online there first.
    expect(names()).toEqual([NIGHT.name, MELEE.name, WIDE.name]);
    expect(screen.getAllByTestId("stage-offline-only")).toHaveLength(1);
    expect(screen.getByRole<HTMLInputElement>("radio", { name: NIGHT.name }).checked).toBe(true);
    fireEvent.click(screen.getByRole("radio", { name: MELEE.name }));
    await waitFor(() => expect(library.on).toEqual({ Battlefield: MELEE.sha256 }));
    expect(await screen.findByText("Changes play from the next game start.")).toBeTruthy();
    fireEvent.click(screen.getByRole("radio", { name: "Project+" }));
    await waitFor(() => expect(library.on).toEqual({}));
    // Another layout has its own.
    fireEvent.click(screen.getByRole("tab", { name: /BF Melee/ }));
    expect(names()).toEqual([MELEE.name]);
  });

  it("are found by what is on them", async () => {
    await open("stages");
    await screen.findByTestId("stage-2");
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "night" } });
    await waitFor(() => expect(screen.queryByTestId("stage-2")).toBeNull());
    expect(screen.getByTestId("stage-1")).toBeTruthy();
  });
});

describe("the game the stages are of", () => {
  it("is picked on every view, and all of them are its own", async () => {
    const asked = (["library", "listing", "look", "install"] as const).map((f) => vi.spyOn(stages, f as "library"));
    await open("stages");
    fireEvent.click(await screen.findByTestId("stage-1"));
    fireEvent.change(screen.getByTestId("stages-build"), { target: { value: "vbrawl" } });
    await waitFor(() => expect(useStages.getState().library?.build).toBe("vbrawl"));
    // Back at its stages, and nothing was changed by it.
    fireEvent.click(await screen.findByTestId("stage-1"));
    expect(screen.getByRole("radio", { name: "Brawl" })).toBeTruthy();
    expect(screen.queryByText("Changes play from the next game start.")).toBeNull();
    fireEvent.click(screen.getByTestId("stages-view-install"));
    // (Nothing is known of the mods there: they are all listed.)
    const items = await screen.findAllByTestId("listing-item");
    expect(items).toHaveLength(12);
    expect(screen.queryByTestId("skins-verified")).toBeNull();
    fireEvent.click(within(items[1]).getByRole("button", { name: "Install" }));
    fireEvent.click(within(items[3]).getAllByRole("button", { hidden: true })[0]);
    await waitFor(() => asked.forEach((f) => expect(f.mock.lastCall![0]).toBe("vbrawl")));
  });

  it("keeps an answer for the one picked before out", async () => {
    await open("stages");
    let late: (library: StageLibrary) => void = () => undefined;
    stages.library = () => new Promise((resolve) => (late = resolve));
    fireEvent.change(screen.getByTestId("stages-build"), { target: { value: "vbrawl" } });
    await waitFor(() => expect(useStages.getState().library).toBeNull());
    stages.library = async (build) => ({ ...fixtureLibrary(), build });
    fireEvent.change(screen.getByTestId("stages-build"), { target: { value: "pplus" } });
    await waitFor(() => expect(useStages.getState().library?.build).toBe("pplus"));
    late({ ...fixtureLibrary(), build: "vbrawl" });
    await Promise.resolve();
    expect(useStages.getState().library?.build).toBe("pplus");
  });
});

describe("the player's stages", () => {
  it("are turned on, off and removed", async () => {
    await open("downloaded");
    const cards = () => screen.getAllByTestId("own-stage");
    await waitFor(() => expect(cards()).toHaveLength(3));
    fireEvent.click(screen.getByRole("checkbox", { name: NIGHT.name }));
    await waitFor(() => expect(library.on).toEqual({}));
    fireEvent.click(screen.getByRole("button", { name: MELEE.name }));
    // A switch for each layout it fits.
    const places = await screen.findAllByTestId("stage-place");
    expect(places).toHaveLength(2);
    fireEvent.click(within(places[1]).getByRole("checkbox"));
    await waitFor(() => expect(library.on).toEqual({ Battlefield: MELEE.sha256 }));
    fireEvent.click(screen.getByRole("button", { name: "Uninstall" }));
    await waitFor(() => expect(cards()).toHaveLength(2));
    expect(library.on).toEqual({});
  });

  it("show where an import put them", async () => {
    await open("stages");
    await stagesCame([WIDE]);
    expect((await screen.findByTestId("stage-details")).textContent).toContain(WIDE.name);
    expect(useStages.getState().view).toBe("downloaded");
  });
});

describe("the stages to install", () => {
  const items = () =>
    screen.getAllByTestId("listing-item").map((i) => within(i).getAllByRole("button", { hidden: true })[0].ariaLabel);

  it("are narrowed and sorted as the skins are", async () => {
    setUp([listed(0), listed(1, { mature: true }), listed(2), listed(3, { checked: undefined })]);
    const asked = vi.spyOn(stages, "listing");
    await open("install");
    // The verified ones first of all, without the mature ones.
    await waitFor(() => expect(items()).toEqual(["Night Battlefield"]));
    fireEvent.click(screen.getByTestId("skins-filters"));
    fireEvent.click(screen.getByRole("checkbox", { name: "Hide mature" }));
    expect(items()).toEqual(["Night Battlefield", "Snowy Battlefield"]);
    fireEvent.click(screen.getByTestId("skins-verified"));
    expect(items()).toHaveLength(4);
    expect(screen.getAllByTestId("listing-offline")).toHaveLength(1);
    fireEvent.click(screen.getByRole("checkbox", { name: "Hide installed" }));
    // (Mod 700 is NIGHT's.)
    await waitFor(() => expect(items()).not.toContain("Night Battlefield"));
    expect(asked).toHaveBeenLastCalledWith("pplus", { search: "", sort: "popular", featured: false, since: null }, 1);
  });

  it("say of a mod with no stage that can be used that it fits none, in the list and on its page", async () => {
    setUp([listed(0, { checked: "unusable" })]);
    await open("install");
    const item = await screen.findByTestId("listing-item");
    expect(within(item).getByRole("img", { name: "Doesn't fit any stage." })).toBeTruthy();
    fireEvent.click(within(item).getAllByRole("button", { hidden: true })[0]);
    const page = await screen.findByTestId("stage-mod-details");
    expect(within(page).getByTestId("listing-unusable").parentElement!.textContent).toBe("Doesn't fit any stage.");
  });

  it("are on once they are installed", async () => {
    setUp([listed(5)]);
    await open("install");
    const [item] = await screen.findAllByTestId("listing-item");
    fireEvent.click(within(item).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(Object.keys(library.on)).toContain("FinalDestination"));
  });

  it("say what each of a mod's stages is good for", async () => {
    await open("install");
    fireEvent.click(await screen.findByRole("button", { name: "Kingdom II" }));
    const looked = await screen.findAllByTestId("looked-stage");
    expect(looked).toHaveLength(3);
    expect(within(looked[1]).getByTestId("stage-offline-only")).toBeTruthy();
    expect(within(looked[2]).getByTestId("stage-unusable")).toBeTruthy();
    expect(within(looked[2]).queryByRole("button", { name: "Preview" })).toBeNull();
  });
});

describe("the stage select's icons", () => {
  const iconOf = (el: HTMLElement) => within(el).getByTestId("stage-icon");

  it("are the game's own until the player picks another of the shown stage's pictures", async () => {
    await open("stages");
    const card = (await screen.findByTestId("stage-1")).parentElement!;
    await waitFor(() => expect(iconOf(card).dataset.from).toBe("game"));
    // (Final Destination's card has no picture in this game.)
    expect(screen.getAllByTestId("stage-icon")).toHaveLength(1);
    fireEvent.click(iconOf(card));
    const tiles = () => screen.getAllByRole("radio").map((r) => [r.getAttribute("aria-label"), (r as any).ariaChecked]);
    expect(tiles().map((t) => t[0])).toEqual(["Project+", NIGHT.name, "Auto generate"]);
    fireEvent.click(screen.getByTestId("stage-icon-included"));
    await waitFor(() => expect(iconOf(card).dataset.from).toBe("included"));
    expect(useStages.getState().changed).toBe(true);
    // It is not the stage's page that opens.
    expect(useStages.getState().stage).toBeNull();
  });

  it("can be the player's own picture", async () => {
    await open("downloaded");
    const card = (await screen.findAllByTestId("own-stage")).find((c) => c.textContent!.includes(MELEE.name))!;
    await waitFor(() => expect(iconOf(card).dataset.from).toBe("game"));
    const file = new File(["x"], "mine.png");
    fireEvent.change(within(card).getByTestId("stage-icon-input"), { target: { files: [file] } });
    await waitFor(() => expect(iconOf(card).dataset.from).toBe("own"));
    fireEvent.click(iconOf(card));
    expect(screen.getByTestId("stage-icon-own").getAttribute("aria-checked")).toBe("true");
  });

  it("of the game's own stages are drawn when they are looked at", async () => {
    library.on = {};
    await open("stages");
    fireEvent.click(await screen.findByTestId("stage-1"));
    const row = screen.getAllByTestId("stage-icon")[0];
    expect(row.dataset.from).toBe("game");
    fireEvent.click(row);
    fireEvent.click(await screen.findByTestId("stage-icon-auto"));
    await waitFor(() => expect(row.dataset.from).toBe("auto"));
    expect(useStages.getState().icons!.of).toHaveProperty("Battlefield");
  });
});
