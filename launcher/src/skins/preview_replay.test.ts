import { describe, expect, it } from "vitest";
import { inflateSync } from "zlib";

import { buildPreviewReplay, PREVIEW_CLIP, PREVIEW_FRAMES, previewSession, walkStickX } from "./preview_replay";

type Chunk = { type: string; flags: number; raw: Buffer };

function chunks(file: Buffer): Chunk[] {
  expect(file.subarray(0, 8).equals(Buffer.from([0x89, 0x42, 0x52, 0x50, 0x0d, 0x0a, 0x1a, 0x0a]))).toBe(true);
  expect(file.readUInt16LE(8)).toBe(1);
  const out: Chunk[] = [];
  for (let at = 32; at < file.length; ) {
    const type = file.toString("latin1", at, at + 4);
    const flags = file.readUInt32LE(at + 4);
    const stored = file.readUInt32LE(at + 8);
    const rawLen = file.readUInt32LE(at + 12);
    const data = file.subarray(at + 20, at + 20 + stored);
    const raw = flags & 1 ? inflateSync(data) : data;
    expect(raw.length).toBe(rawLen);
    out.push({ type, flags, raw });
    at += 20 + stored;
  }
  return out;
}

describe("skin preview replay", () => {
  const file = buildPreviewReplay({ kind: 0x14, costume: 2, stage: 0x21 });
  const list = chunks(file);

  it("has INFO, a critical SETP and frame chunks for every frame", () => {
    expect(list.map((c) => c.type)).toEqual(["INFO", "SETP", ...Array(7).fill("FRMS")]);
    const setp = JSON.parse(list[1].raw.toString());
    expect(list[1].flags & 2).toBe(2);
    expect(setp.ports).toBe(7);
    expect(setp.local_slot).toBe(0);
    expect(setp.start_frame).toBeGreaterThanOrEqual(60);
    expect(setp.session).toBe(previewSession({ kind: 0x14, costume: 2, stage: 0x21 }).toString("hex"));
    let frames = 0;
    for (const c of list.slice(2)) {
      expect(c.raw.readUInt32LE(0)).toBe(frames);
      frames += c.raw.readUInt16LE(4);
    }
    expect(frames).toBe(PREVIEW_FRAMES);
    expect(PREVIEW_CLIP.endFrame).toBeLessThan(PREVIEW_FRAMES);
  });

  it("puts the fighter in port 1 and the others' gone marker in ports 2 and 3", () => {
    const s = previewSession({ kind: 0x14, costume: 2, stage: 0x21 });
    expect(s.readUInt16BE(0x08)).toBe(0x21);
    expect(s[0x0b]).toBe(3);
    expect([s[0x0c + 1], s[0x0c + 2]]).toEqual([0x14, 2]);
    expect(s[0x0c + 3 * 0x80]).toBe(0);
    expect([s[0x220], s[0x221]]).toEqual([1, 0]); // valid rules, time
    const first = list[2].raw;
    const count = first.readUInt16LE(4);
    const port = (p: number, f: number) => first.subarray(8 + (p * count + f) * 0x40, 8 + (p * count + f + 1) * 0x40);
    expect(port(1, 0).toString("latin1", 0x39, 0x3c)).toBe("GON");
    expect(port(2, 0).toString("latin1", 0x39, 0x3c)).toBe("GON");
    // (Later frames are XORed with the one before: the marker stays, so they're zero.)
    expect(port(1, 1).every((b) => b === 0)).toBe(true);
  });

  it("walks there and back as far", () => {
    let sum = 0;
    for (let f = 0; f < PREVIEW_FRAMES; f++) {
      sum += walkStickX(f);
    }
    expect(sum).toBeLessThanOrEqual(0x30 * 3);
    expect(walkStickX(0)).toBe(0);
    expect(walkStickX(PREVIEW_CLIP.startFrame)).toBe(0);
  });
});
