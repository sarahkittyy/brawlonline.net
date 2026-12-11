import { createHash } from "crypto";
import { mkdtemp, rm, writeFile } from "fs/promises";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { discIdentity } from "./disc_info";
import { readWadTmd, wadIdentity } from "./wad";

type Content = { id: number; index: number; type: number; data: Buffer };
type WadOptions = {
  titleId?: bigint;
  titleVersion?: number;
  ios?: bigint;
  contents?: Content[];
  /** The parts that do not make the game: what two dumps of one title differ by. */
  certFill?: number;
  ticketFill?: number;
  tmdSignatureFill?: number;
  tmdPadding?: number;
  footer?: Buffer;
};

const align = (n: number) => Math.ceil(n / 0x40) * 0x40;

/** A WAD laid out as Dolphin reads one (DiscIO/VolumeWad.cpp); the contents are not encrypted, as
 * only the TMD is read here. */
function makeWad(o: WadOptions = {}): Buffer {
  const contents = o.contents ?? [
    { id: 0, index: 0, type: 1, data: Buffer.from("the boot DOL") },
    { id: 5, index: 1, type: 1, data: Buffer.alloc(100, 7) },
  ];
  const cert = Buffer.alloc(0xa00, o.certFill ?? 1);
  const ticket = Buffer.alloc(0x2a4, o.ticketFill ?? 2);
  const tmd = Buffer.alloc(0x1e4 + contents.length * 0x24);
  tmd.writeUInt32BE(0x00010001, 0);
  tmd.fill(o.tmdSignatureFill ?? 3, 4, 0x104);
  tmd.write("Root-CA00000001-CP00000004", 0x140, "latin1");
  tmd.writeBigUInt64BE(o.ios ?? 0x000000010000003an, 0x184);
  tmd.writeBigUInt64BE(o.titleId ?? 0x000100014e414c45n, 0x18c);
  tmd.writeUInt32BE(1, 0x194);
  tmd.write("01", 0x198, "latin1");
  tmd.writeUInt16BE(o.tmdPadding ?? 0, 0x1e2);
  tmd.writeUInt16BE(o.titleVersion ?? 2, 0x1dc);
  tmd.writeUInt16BE(contents.length, 0x1de);
  contents.forEach((c, i) => {
    const at = 0x1e4 + i * 0x24;
    tmd.writeUInt32BE(c.id, at);
    tmd.writeUInt16BE(c.index, at + 4);
    tmd.writeUInt16BE(c.type, at + 6);
    tmd.writeBigUInt64BE(BigInt(c.data.length), at + 8);
    createHash("sha1")
      .update(c.data)
      .digest()
      .copy(tmd, at + 16);
  });
  const data = Buffer.concat(
    contents.map((c) => Buffer.concat([c.data, Buffer.alloc(align(c.data.length) - c.data.length)])),
  );
  const footer = o.footer ?? Buffer.alloc(0);
  const header = Buffer.alloc(0x20);
  header.writeUInt32BE(0x20, 0);
  header.write("Is", 4, "latin1");
  header.writeUInt32BE(cert.length, 0x08);
  header.writeUInt32BE(ticket.length, 0x10);
  header.writeUInt32BE(tmd.length, 0x14);
  header.writeUInt32BE(data.length, 0x18);
  header.writeUInt32BE(footer.length, 0x1c);
  const parts = [header, cert, ticket, tmd, data, footer].map((p) =>
    Buffer.concat([p, Buffer.alloc(align(p.length) - p.length)]),
  );
  return Buffer.concat(parts);
}

describe("Wii WADs", () => {
  let dir = "";
  let n = 0;
  const write = async (wad: Buffer, name = `game${n++}.wad`) => {
    const p = path.join(dir, name);
    await writeFile(p, wad);
    return p;
  };

  beforeAll(async () => {
    dir = await mkdtemp(path.join(os.tmpdir(), "mods-wad-"));
  });
  afterAll(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  it("reads the TMD after the header, certificates and ticket", async () => {
    const tmd = await readWadTmd(await write(makeWad()));
    expect(tmd.readBigUInt64BE(0x18c)).toBe(0x000100014e414c45n);
    expect(tmd.readUInt16BE(0x1de)).toBe(2);
  });

  it("is the same game whatever its ticket, certificates, signature, padding and footer", async () => {
    const a = await wadIdentity(await write(makeWad()));
    const b = await wadIdentity(
      await write(
        makeWad({ certFill: 9, ticketFill: 8, tmdSignatureFill: 0, tmdPadding: 0x1234, footer: Buffer.alloc(0x40, 5) }),
      ),
    );
    expect(b).toBe(a);
  });

  it("is another game when what the machine runs differs", async () => {
    const a = await wadIdentity(await write(makeWad()));
    const other = [
      makeWad({ titleVersion: 3 }),
      makeWad({ ios: 0x0000000100000038n }),
      makeWad({ titleId: 0x000100014e414c4an }),
      makeWad({
        contents: [
          { id: 0, index: 0, type: 1, data: Buffer.from("the boot DOL") },
          { id: 5, index: 1, type: 1, data: Buffer.alloc(100, 6) },
        ],
      }),
    ];
    for (const wad of other) {
      expect(await wadIdentity(await write(wad))).not.toBe(a);
    }
  });

  it("refuses a file that is not a WAD", async () => {
    await expect(wadIdentity(await write(Buffer.from("not a WAD at all, not even close to one")))).rejects.toThrow(
      "not a Wii WAD",
    );
    const cut = makeWad().subarray(0, 0x20 + 0xa00 + 0x2c0 + 0x100);
    await expect(wadIdentity(await write(cut))).rejects.toThrow("not a Wii WAD");
  });

  it("is a build's disc part without DolphinTool", async () => {
    const wadPath = await write(makeWad(), "Virtual Console.WAD");
    const read = async () => {
      throw new Error("DolphinTool gamedata only accepts discs");
    };
    expect(await discIdentity("tool", wadPath, undefined, read)).toBe(await wadIdentity(wadPath));
  });
});
