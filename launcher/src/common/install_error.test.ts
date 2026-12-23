import { describe, expect, it } from "vitest";

import { isWordedInstallError } from "./install_error";

const remote = (message: string) => new Error(`Error invoking remote method 'downloadDolphin': Error: ${message}`);

describe("isWordedInstallError", () => {
  it("is true for the messages that say what to do", () => {
    const messages = [
      "Not enough disk space on C: for Dolphin: the disk is full.",
      "Windows did not let the launcher write Dolphin.exe into C:\\x: an antivirus or another security program is probably blocking it",
      "Your antivirus removed Dolphin.exe from the launcher's copy of Dolphin 0.2.65",
      "The launcher's copy of Dolphin 0.2.65 is incomplete (2 of its 3 files)",
      "Could not replace C:\\x: another program still has the old Dolphin open",
    ];
    messages.forEach((message) => expect(isWordedInstallError(remote(message))).toBe(true));
  });

  it("is false for a system's own error text", () => {
    expect(isWordedInstallError(remote("EPERM: operation not permitted, copyfile 'a' -> 'b'"))).toBe(false);
    expect(isWordedInstallError(undefined)).toBe(false);
  });
});
