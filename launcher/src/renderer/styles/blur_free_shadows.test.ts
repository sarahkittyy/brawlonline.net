import { describe, expect, it } from "vitest";

import { BLUR_FREE_SHADOWS_ATTRIBUTE, setBlurFreeShadows } from "./blur_free_shadows";

describe("setBlurFreeShadows", () => {
  it("marks the root on Linux and clears it elsewhere", () => {
    const root = document.createElement("html");
    setBlurFreeShadows(true, root);
    expect(root.hasAttribute(BLUR_FREE_SHADOWS_ATTRIBUTE)).toBe(true);
    setBlurFreeShadows(false, root);
    expect(root.hasAttribute(BLUR_FREE_SHADOWS_ATTRIBUTE)).toBe(false);
  });
});
