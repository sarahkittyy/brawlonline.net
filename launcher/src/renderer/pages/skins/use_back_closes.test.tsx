import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { HashRouter, Link, Route, Routes } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { useBackCloses } from "./use_back_closes";

const List = () => {
  const [open, setOpen] = useState(false);
  useBackCloses(open, () => setOpen(false));
  return (
    <>
      <span>list</span>
      <button onClick={() => setOpen(true)}>open</button>
      {open && <button onClick={() => setOpen(false)}>arrow</button>}
    </>
  );
};

/** A step through the history, arrived. */
const step = (go: () => void) =>
  act(async () => {
    const came = new Promise((resolve) => window.addEventListener("popstate", resolve, { once: true }));
    go();
    await came;
  });
const back = () => step(() => window.history.back());
/** Our own step back may follow one. */
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 50)));
const click = (name: string) => fireEvent.click(screen.getByText(name));

beforeEach(async () => {
  window.location.hash = "#/play";
  render(
    <HashRouter>
      <Link to="/play">Play</Link>
      <Link to="/skins">Skins</Link>
      <Routes>
        <Route path="/play" element={<span>play page</span>} />
        <Route path="/skins" element={<List />} />
      </Routes>
    </HashRouter>,
  );
  await settle();
  click("Skins");
  await screen.findByText("list");
});

afterEach(cleanup);

describe("useBackCloses", () => {
  it("closes what is open first, and leaves the page the next time", async () => {
    click("open");
    await back();
    expect(screen.queryByText("arrow")).toBeNull();
    expect(screen.getByText("list")).toBeTruthy();
    await back();
    expect(await screen.findByText("play page")).toBeTruthy();
  });

  it("leaves no step behind for what was closed another way", async () => {
    click("open");
    click("arrow");
    await settle();
    expect(screen.getByText("list")).toBeTruthy();
    await back();
    expect(await screen.findByText("play page")).toBeTruthy();
  });

  it("keeps what is opened while the step of the last one is still going", async () => {
    click("open");
    click("arrow");
    click("open");
    await settle();
    expect(screen.getByText("arrow")).toBeTruthy();
    await back();
    expect(screen.queryByText("arrow")).toBeNull();
    expect(screen.getByText("list")).toBeTruthy();
  });

  it("closes it after the sidebar's link to the same page, too", async () => {
    click("open");
    click("Skins");
    await settle();
    expect(screen.getByText("arrow")).toBeTruthy();
    await back();
    expect(screen.queryByText("arrow")).toBeNull();
    expect(screen.getByText("list")).toBeTruthy();
  });

  it("is on the list again after another page, one step from the page before", async () => {
    click("open");
    click("Play");
    await screen.findByText("play page");
    await back();
    expect(await screen.findByText("list")).toBeTruthy();
    await settle();
    expect(screen.queryByText("arrow")).toBeNull();
    await back();
    await waitFor(() => expect(screen.getByText("play page")).toBeTruthy());
  });
});
