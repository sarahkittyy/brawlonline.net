/**
 * What the original gives for the sound formats (formats/dsp_adpcm, rwsd, brsar, sawnd) and wav.ts:
 * what its builders write, what its parsers and decoders give for that and for damaged copies.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawl_assets/tests/golden/sound.golden.ts > src-tauri/crates/brawl_assets/tests/golden/sound.json
 */
/* eslint-disable no-bitwise */
import type { BrsarGroup } from "../../../../../src/brawl_assets/formats/brsar";
import { fileGroups, findSound, parseBrsar, readBrsarFile } from "../../../../../src/brawl_assets/formats/brsar";
import {
  adpcmByteLength,
  decodeDspAdpcm,
  decodePcm8,
  decodePcm16BE,
  nibblesToSamples,
  samplesToNibbles,
} from "../../../../../src/brawl_assets/formats/dsp_adpcm";
import { decodeRwsdSound, decodeRwsdWave, parseRwsd } from "../../../../../src/brawl_assets/formats/rwsd";
import { parseSawnd, sawndFile, sawndPath } from "../../../../../src/brawl_assets/formats/sawnd";
import { decodeWav, encodeWav } from "../../../../../src/brawl_assets/wav";
import type { BrsarSpec, Node, RwsdSpec } from "./lib";
import { attempt, build, damage, digest, emit, fixture, rng, tried } from "./lib";

const r = rng(20261214);
const cases: unknown[] = [];
const seed = () => r.next();
const int16 = () => (r.below(4) === 0 ? r.below(65536) - 32768 : r.below(4096) - 2048);

// --- dsp_adpcm -------------------------------------------------------------------------------------------------
cases.push({
  fn: "nibbles",
  out: Array.from({ length: 300 }, (_, n) => [nibblesToSamples(n), samplesToNibbles(n), adpcmByteLength(n)]),
});
for (let i = 0; i < 200; i++) {
  const data: Node = { gen: [r.pick([3, 3, 3, 0, 7]), r.below(8) === 0 ? r.below(9) : r.below(200), seed()] };
  const coefs = Array.from({ length: r.pick([16, 16, 16, 16, 8, 3, 0]) }, int16);
  const hist1 = r.below(3) === 0 ? undefined : int16();
  const hist2 = r.below(3) === 0 ? undefined : int16();
  const sampleCount = r.below(400);
  cases.push({
    fn: "decodeDspAdpcm",
    in: data,
    sampleCount,
    coefs,
    hist1,
    hist2,
    out: attempt(() => decodeDspAdpcm(build(data), sampleCount, { coefs, hist1, hist2 })),
  });
}
for (let i = 0; i < 40; i++) {
  const data: Node = { gen: [3, r.below(100), seed()] };
  const sampleCount = r.below(120);
  cases.push({ fn: "decodePcm8", in: data, sampleCount, out: attempt(() => decodePcm8(build(data), sampleCount)) });
  cases.push({
    fn: "decodePcm16BE",
    in: data,
    sampleCount,
    out: attempt(() => decodePcm16BE(build(data), sampleCount)),
  });
}

// --- rwsd ------------------------------------------------------------------------------------------------------
function rwsdSpec(): RwsdSpec {
  const waves: RwsdSpec["waves"] = [];
  const n = 1 + r.below(3);
  for (let i = 0; i < n; i++) {
    const encoding = r.below(3);
    const sampleCount = r.below(8) === 0 ? 0 : 1 + r.below(120);
    const bytes = encoding === 0 ? sampleCount : encoding === 1 ? sampleCount * 2 : adpcmByteLength(sampleCount);
    const channels = Array.from({ length: 1 + r.below(2) }, () => ({
      data: { gen: [3, r.below(6) === 0 ? r.below(bytes + 1) : bytes, seed()] } as Node,
      ...(encoding === 2 && r.below(6) !== 0 ? { coefs: Array.from({ length: 16 }, int16) } : {}),
      ...(r.below(3) === 0 ? { hist1: int16(), hist2: int16() } : {}),
    }));
    waves.push({
      encoding,
      sampleRate: r.pick([8000, 22050, 32000, 44100, 0xffffff]),
      sampleCount,
      channels,
      ...(r.below(3) === 0 ? { looped: r.below(2) === 0, loopStart: r.below(sampleCount + 1) } : {}),
    });
  }
  const entries = Array.from({ length: 1 + r.below(4) }, () => ({
    waveIndex: r.below(8) === 0 ? n + r.below(3) : r.below(n),
    ...(r.below(2) === 0 ? { pitch: r.pick([1, 2, 0.5, 1.5, 0.75, 0]) } : {}),
    ...(r.below(3) === 0 ? { notePitch: r.pick([1, 2, 0.5, 1.25]) } : {}),
  }));
  return { entries, waves };
}

const sounds = (header: Buffer, waveData: Buffer) => {
  const rwsd = parseRwsd(header);
  return {
    rwsd,
    waves: rwsd.waves.map((w) => tried(() => decodeRwsdWave(w, waveData))),
    sounds: [-1, 0, 1, 2, 3, 4, 5].map((i) => tried(() => decodeRwsdSound(rwsd, waveData, i))),
  };
};
for (let i = 0; i < 50; i++) {
  const spec = rwsdSpec();
  const header = fixture({ rwsd: spec, part: "header" });
  const wave = fixture({ rwsd: spec, part: "waveData" });
  const h = build(header);
  const w = build(wave);
  cases.push({
    fn: "rwsd",
    in: header,
    wave,
    built: digest(h),
    builtWave: digest(w),
    out: attempt(() => sounds(h, w)),
  });
  for (let k = 0; k < 8; k++) {
    const bad = damage(r, header, h.length, 0x200);
    const cut: Node = r.below(4) === 0 ? { mut: wave, muts: [], len: r.below(w.length + 1) } : wave;
    cases.push({ fn: "rwsd", in: bad, wave: cut, out: attempt(() => sounds(build(bad), build(cut))) });
  }
}

// --- brsar -----------------------------------------------------------------------------------------------------
const SOUND_NAMES = ["snd_se_a", "snd_se_b", "snd_bgm_c", "7", "nope", "café", ""];
function brsarSpec(): BrsarSpec {
  let fileId = 0;
  const groups: BrsarSpec["groups"] = [];
  const nGroups = 1 + r.below(3);
  for (let g = 0; g < nGroups; g++) {
    const files = Array.from({ length: r.below(4) }, () => {
      const any = r.below(4) === 0;
      const spec = rwsdSpec();
      return {
        fileId: fileId++,
        header: any ? ({ gen: [3, r.below(90), seed()] } as Node) : ({ rwsd: spec, part: "header" } as Node),
        waveData: any ? ({ gen: [3, r.below(90), seed()] } as Node) : ({ rwsd: spec, part: "waveData" } as Node),
      };
    });
    groups.push({ name: `snd_group_${g}`, files });
  }
  const sounds = Array.from({ length: r.below(6) }, (_, i) => ({
    name: r.below(3) === 0 ? r.pick(SOUND_NAMES) : `snd_se_${i}`,
    fileId: r.below(Math.max(1, fileId) + 1),
    index: r.below(4),
    ...(r.below(3) === 0 ? { soundType: r.pick([1, 2, 3]) } : {}),
    ...(r.below(3) === 0 ? { volume: r.below(128) } : {}),
  }));
  return { sounds, groups };
}
const IDS = [-1, 0, 1, 2, 3, 4, 5, 9];
const KEYS: (string | number)[] = [...SOUND_NAMES, "snd_se_0", "snd_se_3", "0", "3", "99", "007", "1e1", 0, 2, 40];
const archive = (b: Buffer) => {
  const brsar = parseBrsar(b);
  return {
    brsar,
    files: IDS.map((id) => tried(() => readBrsarFile(b, brsar, id))),
    found: KEYS.map((k) => findSound(brsar, k)?.id ?? null),
    groups: IDS.map((id) => fileGroups(brsar, id).map((g) => g.id)),
  };
};
for (let i = 0; i < 40; i++) {
  const node = fixture({ brsar: brsarSpec() });
  const b = build(node);
  cases.push({ fn: "brsar", in: node, built: digest(b), out: attempt(() => archive(b)) });
  for (let k = 0; k < 10; k++) {
    const bad = damage(r, node, b.length, 0x400);
    cases.push({ fn: "brsar", in: bad, out: attempt(() => archive(build(bad))) });
  }
}

// --- sawnd -----------------------------------------------------------------------------------------------------
cases.push({
  fn: "sawndPath",
  out: [0, 1, 9, 10, 15, 16, 0xd5, 0xff, 0x100, 0xfff, 0x1000, 70000].map((g) => [g, sawndPath(g)]),
});
for (let i = 0; i < 40; i++) {
  const n = r.below(4);
  const ids = Array.from({ length: n }, () => r.below(12));
  const files = ids.map((fileId) => {
    const spec = rwsdSpec();
    const header: Node = { rwsd: spec, part: "header" };
    const kind = r.below(6);
    return {
      fileId,
      header:
        kind === 0
          ? ({ gen: [3, r.below(60), seed()] } as Node)
          : kind === 1
          ? ({ concat: [header, { gen: [0, r.below(40), seed()] }] } as Node)
          : header,
      waveData: { rwsd: spec, part: "waveData" } as Node,
    };
  });
  const groupIndex = r.below(300);
  const node = fixture({ sawnd: groupIndex, files });
  // The group of the archive the file is read against: mostly the files it has, sometimes others.
  const items = r.below(5) === 0 ? ids.map(() => r.below(12)) : r.below(8) === 0 ? ids.slice(1) : ids;
  const group: BrsarGroup = {
    id: groupIndex,
    name: null,
    headerOffset: 0,
    headerLength: 0,
    waveDataOffset: 0,
    waveDataLength: 0,
    items: items.map((fileId) => ({ fileId, headerOffset: 0, headerLength: 0, dataOffset: 0, dataLength: 0 })),
  };
  const read = (b: Buffer) => {
    const sawnd = parseSawnd(b, group);
    return { sawnd, files: [0, 3, 7, 11].map((id) => sawndFile(sawnd, groupIndex, id)) };
  };
  const b = build(node);
  cases.push({ fn: "sawnd", in: node, items, groupIndex, built: digest(b), out: attempt(() => read(b)) });
  for (let k = 0; k < 8; k++) {
    const bad = damage(r, node, b.length, 0x80);
    cases.push({ fn: "sawnd", in: bad, items, groupIndex, out: attempt(() => read(build(bad))) });
  }
}

// --- wav -------------------------------------------------------------------------------------------------------
for (let i = 0; i < 60; i++) {
  const channels = Array.from({ length: r.below(4) }, () =>
    Array.from({ length: r.below(5) === 0 ? 0 : r.below(40) }, () => r.below(65536) - 32768),
  );
  const rate = r.pick([
    8000, 22050, 44100, 48000, 0, 1, 65535, 4294967295, 4294967296, -1, 1073741824, 22050.5, 2147483648,
  ]);
  cases.push({
    fn: "encodeWav",
    rate,
    channels,
    out: attempt(() =>
      encodeWav(
        rate,
        channels.map((c) => Int16Array.from(c)),
      ),
    ),
  });
  if (channels.length && rate >= 0 && rate <= 65535) {
    const node = fixture({ wav: rate, channels });
    const b = build(node);
    cases.push({ fn: "decodeWav", in: node, out: attempt(() => decodeWav(b)) });
    for (let k = 0; k < 6; k++) {
      const bad = damage(r, node, b.length, 48);
      const d = build(bad);
      // Not asked: a file of no channels with data, whose frames the original counts without end.
      if (d.length >= 24 && d.readUInt16LE(22) === 0) {
        continue;
      }
      cases.push({ fn: "decodeWav", in: bad, out: attempt(() => decodeWav(d)) });
    }
  }
}

emit(cases);
