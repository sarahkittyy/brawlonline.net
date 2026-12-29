// @vitest-environment jsdom
import { expect, it } from "vitest";

import { exposeOnWindow } from "./expose";

const rejection = (key: string) =>
  (window as unknown as Record<string, { install: () => Promise<void> }>)[key].install().then(
    () => null,
    (err: Error & { cancelled?: boolean; code?: string }) => err,
  );

// Bug report #1142: the page never heard that a download was cancelled, and showed "REX: Cancelled." as an error.
it("tells the page a rejection is the player's Cancel, and no other field of it", async () => {
  exposeOnWindow("cancelledApi", {
    install: async () => {
      throw Object.assign(new Error("Cancelled."), { cancelled: true, code: "SECRET" });
    },
  });
  const err = await rejection("cancelledApi");
  expect(err?.message).toBe("Cancelled.");
  expect(err?.cancelled).toBe(true);
  expect(err).not.toHaveProperty("code");
});

it("leaves a failure without it", async () => {
  exposeOnWindow("failedApi", {
    install: async () => {
      throw Object.assign(new Error("No room."), { cancelled: false });
    },
  });
  expect(await rejection("failedApi")).not.toHaveProperty("cancelled");
});
