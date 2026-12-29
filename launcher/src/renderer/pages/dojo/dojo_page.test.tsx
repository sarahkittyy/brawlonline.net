import { PPLUS_DOJO_URL } from "@common/product";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { DojoPage } from "./dojo_page";

const page = () =>
  render(
    <MemoryRouter>
      <DojoPage />
    </MemoryRouter>,
  );

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("DojoPage", () => {
  it("shows the site in a frame that can't move the launcher's page or download files", () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => new Response()),
    );
    const { getByTestId } = page();
    const frame = getByTestId("dojo-frame");
    expect(frame.getAttribute("src")).toBe(PPLUS_DOJO_URL);
    const may = frame.getAttribute("sandbox")?.split(" ") ?? [];
    expect(may).toContain("allow-scripts");
    expect(may.filter((what) => /top-navigation|downloads|modals|escape/.test(what))).toEqual([]);
    // No permission is handed to it (camera, clipboard, ...).
    expect(frame.getAttribute("allow")).toBeNull();
  });

  it("offers Retry when the site can't be reached, even though its frame says it loaded", async () => {
    const fetched = vi.fn(async (): Promise<Response> => {
      throw new TypeError("Failed to fetch");
    });
    vi.stubGlobal("fetch", fetched);
    const { getByTestId, queryByTestId } = page();
    fireEvent.load(getByTestId("dojo-frame"));
    await waitFor(() => expect(queryByTestId("dojo-frame")).toBeNull());
    fetched.mockImplementation(async () => new Response());
    fireEvent.click(getByTestId("dojo-retry"));
    await waitFor(() => expect(getByTestId("dojo-frame")).toBeTruthy());
    expect(fetched).toHaveBeenCalledTimes(2);
  });
});
