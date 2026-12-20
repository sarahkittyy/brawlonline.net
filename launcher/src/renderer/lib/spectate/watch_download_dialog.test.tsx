import { act, fireEvent, render } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { ModsMessages } from "@/pages/home/mods/mods.messages";

import { askWatchDownload, WatchDownloadDialog } from "./watch_download_dialog";

describe("asking before a watch downloads a mod (bug report #886)", () => {
  it("asks Download {name}? and answers with the button pressed", async () => {
    const { findByText, queryByText } = render(<WatchDownloadDialog />);
    let answer!: Promise<boolean>;
    act(() => {
      answer = askWatchDownload("cobalt-x", "Cobalt 1.35.2");
    });
    expect(await findByText(ModsMessages.downloadGameTitle("Cobalt 1.35.2"))).toBeTruthy();
    fireEvent.click(await findByText(ModsMessages.no()));
    expect(await answer).toBe(false);

    act(() => {
      answer = askWatchDownload("cobalt-x", "Cobalt 1.35.2");
    });
    fireEvent.click(await findByText(ModsMessages.yes()));
    expect(await answer).toBe(true);
    expect(queryByText(ModsMessages.downloadGameTitle("Cobalt 1.35.2"))).toBeNull();
  });
});
