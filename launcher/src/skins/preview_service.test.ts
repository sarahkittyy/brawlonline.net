import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image, pattern } from "@brawl_assets/testing/fat_image";
import type { RenderDolphin } from "@dolphin/render_queue";
import type { ReplayCommunication, ReplayPlaybackStatus } from "@dolphin/types";
import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { SkinPreviewService } from "./preview_service";

let tmp: string;
let card: string;

beforeAll(async () => {
  tmp = await fs.promises.mkdtemp(path.join(os.tmpdir(), "skin-preview-"));
  card = path.join(tmp, "sd.raw");
  await makeEmptyFat32Image(card, { partitioned: false, sectorsPerCluster: 1 });
  const vol = await Fat32Volume.open(card, { writable: true });
  // Mario's first three slots: files 00, 06, 03.
  const masq = Buffer.alloc(102);
  Buffer.from("0000090601030c00", "hex").copy(masq);
  await vol.writeFile("/Project+/pf/info/costumeslots/00.masq", masq);
  await vol.writeFile("/Project+/pf/fighter/mario/FitMario06.pac", pattern(4000, 1));
  await vol.close();
});

afterAll(async () => {
  await fs.promises.rm(tmp, { recursive: true, force: true });
});

/** A render Dolphin that "renders" by writing the output file once played. */
function fakeDolphin(log: { comm: ReplayCommunication; overlay: Buffer | null }[]) {
  return (overlay: { key: string; write: (card: string) => Promise<string> } | null): RenderDolphin => {
    let status: ReplayPlaybackStatus | null = null;
    let open = true;
    return {
      async play(comm) {
        const written = overlay ? await fs.promises.readFile(await overlay.write(card)) : null;
        log.push({ comm, overlay: written });
        await fs.promises.writeFile(comm.output!, "video");
        status = { commandId: comm.commandId, state: "ended" } as ReplayPlaybackStatus;
      },
      readStatus: async () => status,
      isOpen: () => open,
      close: async () => {
        open = false;
      },
    };
  };
}

describe("skin previews", () => {
  it("counts a fighter's CSS costumes", async () => {
    const service = new SkinPreviewService({
      folder: tmp,
      card: () => card,
      launch: fakeDolphin([]),
      renderBusy: () => false,
    });
    expect(await service.slotCount(0x00)).toBe(3);
  });

  it("renders a stock costume once, then gives the kept video", async () => {
    const log: { comm: ReplayCommunication; overlay: Buffer | null }[] = [];
    const service = new SkinPreviewService({
      folder: tmp,
      card: () => card,
      launch: fakeDolphin(log),
      renderBusy: () => false,
      sleep: async () => undefined,
    });
    const a = await service.preview({ kind: 0x00, slot: 1 });
    const b = await service.preview({ kind: 0x00, slot: 1 });
    expect(a).toBe(b);
    expect(await fs.promises.readFile(a, "utf8")).toBe("video");
    expect(log).toHaveLength(1);
    expect(log[0].comm).toMatchObject({ mode: "render", preview: true, height: 480 });
    expect(log[0].comm.queue).toHaveLength(1);
    expect(log[0].overlay).toBeNull();
    await service.close();
  });

  it("puts a tried file in the slot's costume file through an overlay", async () => {
    const log: { comm: ReplayCommunication; overlay: Buffer | null }[] = [];
    const service = new SkinPreviewService({
      folder: tmp,
      card: () => card,
      launch: fakeDolphin(log),
      renderBusy: () => false,
      sleep: async () => undefined,
    });
    const skin = path.join(tmp, "skin.pac");
    await fs.promises.writeFile(skin, pattern(9000, 7));
    await service.preview({ kind: 0x00, slot: 1, file: skin });
    expect(log).toHaveLength(1);
    expect(log[0].overlay?.toString("latin1", 0, 8)).toBe("BOSDOVL1");
    // (The overlay holds the file's bytes: a slot's file is replaced, nothing written into the card.)
    expect(log[0].overlay!.includes(pattern(9000, 7).subarray(0, 512))).toBe(true);
    await service.close();
  });

  it("refuses while a render runs, and slots past the list", async () => {
    const service = new SkinPreviewService({
      folder: tmp,
      card: () => card,
      launch: fakeDolphin([]),
      renderBusy: () => true,
    });
    await expect(service.preview({ kind: 0x00, slot: 2 })).rejects.toThrow();
    const skin = path.join(tmp, "skin.pac");
    await expect(service.preview({ kind: 0x00, slot: 7, file: skin })).rejects.toThrow();
  });
});
