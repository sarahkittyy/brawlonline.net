/**
 * Reference answers of src/social/crypto.ts for crates/social (tests/golden.rs), keys, nonces and texts fixed:
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/social/tests/golden/crypto.golden.ts > src-tauri/crates/social/tests/golden/crypto.json
 */
import { ed25519 } from "@noble/curves/ed25519";
import { sha512 } from "@noble/hashes/sha512";

import {
  boxAd,
  dmGroup,
  encodePlaintext,
  fromHex,
  identityPublic,
  isValidIdentityKey,
  kxPublic,
  open,
  pairKey,
  parsePlaintext,
  seal,
  sessionGroup,
  signKx,
  signMessage,
  toHex,
  verifyKx,
  verifyMessage,
} from "../../../../../src/social/crypto";

let seed = 20261213;
const rand = (n: number) => {
  seed = (seed * 1103515245 + 12345) % 2 ** 31;
  return Math.floor(seed / 65536) % n;
};
const bytes = (n: number) => new Uint8Array(Array.from({ length: n }, () => rand(256)));
const hexOf = (b: Uint8Array | undefined) => (b ? toHex(b) : null);
const utf8 = new TextEncoder();
const uid = () => {
  const h = toHex(bytes(16));
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
};
const TEXTS = ["a", "hello", "hello ｗｏｒｌｄ ねこ", "\u{1f600}".repeat(75), "x".repeat(300), "é"];

// Whole exchanges: everything one message goes through, both sides.
const exchanges = Array.from({ length: 24 }, (_, i) => {
  const senderSeed = bytes(32);
  const recipientSeed = bytes(32);
  const senderKxSecret = bytes(32);
  const recipientKxSecret = bytes(32);
  const from = uid();
  const to = uid();
  const group = i % 3 === 0 ? `room-KFQB-${i}` : dmGroup(from, to);
  const seq = i === 5 ? 2n ** 64n - 1n : i === 6 ? 2n ** 53n + 1n : BigInt(1 + rand(100000));
  const text = utf8.encode(TEXTS[i % TEXTS.length]);
  const nonce = bytes(24);
  const senderKx = kxPublic(senderKxSecret);
  const recipientKx = kxPublic(recipientKxSecret);
  const senderIdKey = identityPublic(senderSeed);
  const kxSig = signKx(senderSeed, sessionGroup(from), senderKx);
  const key = pairKey(group, senderKxSecret, recipientKx)!;
  const sig = signMessage(senderSeed, group, from, seq, text);
  const plaintext = encodePlaintext(seq, sig, text);
  const ad = boxAd(group, from, to);
  const box = seal(key, nonce, ad, plaintext);
  const opened = open(pairKey(group, recipientKxSecret, senderKx)!, ad, box)!;
  const parsed = parsePlaintext(opened);
  return {
    senderSeed: toHex(senderSeed),
    recipientSeed: toHex(recipientSeed),
    senderKxSecret: toHex(senderKxSecret),
    recipientKxSecret: toHex(recipientKxSecret),
    from,
    to,
    group,
    seq: seq.toString(),
    text: toHex(text),
    nonce: toHex(nonce),
    senderIdKey: toHex(senderIdKey),
    recipientIdKey: toHex(identityPublic(recipientSeed)),
    senderKx: toHex(senderKx),
    recipientKx: toHex(recipientKx),
    sessionGroup: sessionGroup(from),
    kxSig: toHex(kxSig),
    kxSigVerifies: verifyKx(senderIdKey, sessionGroup(from), senderKx, kxSig),
    pairKey: toHex(key),
    sig: toHex(sig),
    plaintext: toHex(plaintext),
    ad: toHex(ad),
    box: toHex(box),
    opened: toHex(opened),
    // null for a text parsePlaintext refuses (none here), else its parts.
    parsed: parsed ? { seq: parsed.seq.toString(), sig: toHex(parsed.sig), text: toHex(parsed.text) } : null,
    verifies: parsed ? verifyMessage(senderIdKey, group, from, parsed.seq, parsed.text, parsed.sig) : false,
  };
});

// Signatures at the edges of what `verify` takes: the message is signKx's, `label ‖ 0 ‖ group ‖ 0 ‖ kx`.
const L = ed25519.CURVE.n;
const le = (b: Uint8Array) => b.reduceRight((n, x) => (n << 8n) | BigInt(x), 0n);
const toLe = (n: bigint, len: number) =>
  new Uint8Array(Array.from({ length: len }, (_, i) => Number((n >> BigInt(8 * i)) & 0xffn)));
const kxMessage = (group: string, kx: Uint8Array) =>
  new Uint8Array([...utf8.encode("brawlonline-chat-kx-v1"), 0, ...utf8.encode(group), 0, ...kx]);
// Points of small order (the eight of them, by their encodings).
const SMALL = [
  "0100000000000000000000000000000000000000000000000000000000000000",
  "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
  "0000000000000000000000000000000000000000000000000000000000000080",
  "0000000000000000000000000000000000000000000000000000000000000000",
  "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
  "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03fa",
  "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05",
  "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc85",
];
const verifyCases: { name: string; idKey: string; group: string; kx: string; sig: string; ok: boolean }[] = [];
for (let i = 0; i < 6; i++) {
  const idSeed = bytes(32);
  const group = sessionGroup(uid());
  const kx = bytes(32);
  const msg = kxMessage(group, kx);
  const idKey = identityPublic(idSeed);
  const good = signKx(idSeed, group, kx);
  const add = (name: string, key: Uint8Array, sig: Uint8Array) =>
    verifyCases.push({
      name,
      idKey: toHex(key),
      group,
      kx: toHex(kx),
      sig: toHex(sig),
      ok: verifyKx(key, group, kx, sig),
    });
  add("valid", idKey, good);
  const flipped = good.slice();
  flipped[rand(64)] ^= 1 << rand(8);
  add("one bit flipped", idKey, flipped);
  // s + L: the same signature with a scalar out of range.
  const big = good.slice();
  big.set(toLe(le(good.slice(32)) + L, 32), 32);
  add("s + L", idKey, big);
  // R with a part of small order: [8]sB = [8]R + [8]kA still holds, sB = R + kA does not.
  const ext = ed25519.utils.getExtendedPublicKey(idSeed);
  const r = le(sha512(new Uint8Array([...ext.prefix, ...msg]))) % L;
  for (const t of [SMALL[1], SMALL[5], SMALL[7]]) {
    const R = ed25519.ExtendedPoint.BASE.multiply(r).add(ed25519.ExtendedPoint.fromHex(t)).toRawBytes();
    const k = le(sha512(new Uint8Array([...R, ...idKey, ...msg]))) % L;
    const s = (r + k * ext.scalar) % L;
    add(`R plus the small point ${t.slice(0, 8)}`, idKey, new Uint8Array([...R, ...toLe(s, 32)]));
  }
  // R of small order alone, with s = 0: holds only for a key of small order, which is refused.
  for (const t of [SMALL[0], SMALL[5]]) {
    add(
      `small R, s = 0, small key ${t.slice(0, 8)}`,
      fromHex(SMALL[i % 8])!,
      new Uint8Array([...fromHex(t)!, ...new Uint8Array(32)]),
    );
  }
  // A key with a part of small order (not of small order itself): signed with its scalar as usual.
  const mixed = ext.point.add(ed25519.ExtendedPoint.fromHex(SMALL[5])).toRawBytes();
  {
    const R = ed25519.ExtendedPoint.BASE.multiply(r).toRawBytes();
    const k = le(sha512(new Uint8Array([...R, ...mixed, ...msg]))) % L;
    const s = (r + k * ext.scalar) % L;
    add("key plus a small point", mixed, new Uint8Array([...R, ...toLe(s, 32)]));
  }
  // R written with y + p (not canonical) where that fits: R = identity is y = 1, so y = p + 1.
  add(
    "R = the identity, not canonical",
    idKey,
    new Uint8Array([
      ...fromHex("eeffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f")!,
      ...good.slice(32),
    ]),
  );
  add("signature of zeros", idKey, new Uint8Array(64));
  add("another key", identityPublic(bytes(32)), good);
}
// The protocol's own vector (crypto.test.ts).
verifyCases.push({
  name: "the protocol's vector",
  idKey: "03a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8",
  group: "room-KFQB-12",
  kx: "79a631eede1bf9c98f12032cdeadd0e7a079398fc786b88cc846ec89af85a51a",
  sig: "47ec39ad5b0e785b3ad40d3afb9d876439e9cbfc6ccc4c36bc8e0e2778b11581ff51f27cce788697fdf08e404a897a7a4fff7b0b2f084cbfab00288ce939250d",
  ok: verifyKx(
    fromHex("03a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8")!,
    "room-KFQB-12",
    fromHex("79a631eede1bf9c98f12032cdeadd0e7a079398fc786b88cc846ec89af85a51a")!,
    fromHex(
      "47ec39ad5b0e785b3ad40d3afb9d876439e9cbfc6ccc4c36bc8e0e2778b11581ff51f27cce788697fdf08e404a897a7a4fff7b0b2f084cbfab00288ce939250d",
    )!,
  ),
});

// Identity keys: on the curve or not, canonical or not, of small order or not.
const idKeys = [
  ...SMALL,
  // y = p, p + 1, p + 2, p + 3 ... (not canonical), with and without the sign bit.
  ...[0xed, 0xee, 0xef, 0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xff].flatMap((b) => [
    `${b.toString(16)}${"ff".repeat(30)}7f`,
    `${b.toString(16)}${"ff".repeat(30)}ff`,
  ]),
  // y = 1 with the sign bit (x = 0, x_0 = 1).
  "0100000000000000000000000000000000000000000000000000000000000080",
  ...Array.from({ length: 12 }, () => toHex(identityPublic(bytes(32)))),
  ...Array.from({ length: 12 }, () =>
    toHex(
      ed25519.ExtendedPoint.fromHex(identityPublic(bytes(32)))
        .add(ed25519.ExtendedPoint.fromHex(SMALL[4 + rand(4)]))
        .toRawBytes(),
    ),
  ),
  ...Array.from({ length: 60 }, () => toHex(bytes(32))),
].map((key) => ({ key, valid: isValidIdentityKey(fromHex(key)!) }));

// Session keys a pair key is refused for (small order), or made from all the same (not canonical).
const X_SMALL = [
  "0000000000000000000000000000000000000000000000000000000000000000",
  "0100000000000000000000000000000000000000000000000000000000000000",
  "e0eb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b800",
  "5f9c95bca3508c24b1d0b1559c83ef5b04445cc4581c8e86d8224eddd09f1157",
  "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
  "edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
  "eeffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
  "cdeb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b880",
  "4c9c95bca3508c24b1d0b1559c83ef5b04445cc4581c8e86d8224eddd09f11d7",
  "d9ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
  "daffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
  "dbffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
  "efffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
  "f0ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
  "0900000000000000000000000000000000000000000000000000000000000080",
];
const pairKeys = [...X_SMALL, ...Array.from({ length: 20 }, () => toHex(bytes(32)))].map((theirKx) => {
  const secret = bytes(32);
  const a = uid();
  const b = uid();
  return {
    group: dmGroup(a, b),
    secret: toHex(secret),
    theirKx,
    key: hexOf(pairKey(dmGroup(a, b), secret, fromHex(theirKx)!)),
  };
});

// Boxes that do not open, plaintexts that do not parse.
const key = bytes(32);
const ad = boxAd("dm-a-b", "a", "b");
const sealed = seal(key, bytes(24), ad, encodePlaintext(7n, bytes(64), utf8.encode("hi")));
const opens = [
  { key, ad, box: sealed },
  { key, ad, box: sealed.subarray(0, 39) },
  { key, ad, box: sealed.subarray(0, 40) },
  { key, ad, box: new Uint8Array(0) },
  { key, ad: boxAd("dm-a-b", "b", "a"), box: sealed },
  { key: bytes(32), ad, box: sealed },
  { key, ad, box: seal(key, bytes(24), ad, new Uint8Array(0)) },
  ...[0, 23, 24, 39, 40, sealed.length - 1].map((i) => {
    const bad = sealed.slice();
    bad[i] ^= 0x80;
    return { key, ad, box: bad };
  }),
].map((c) => ({ key: toHex(c.key), ad: toHex(c.ad), box: toHex(c.box), opened: hexOf(open(c.key, c.ad, c.box)) }));

const plaintexts = [
  encodePlaintext(1n, new Uint8Array(64), new Uint8Array(0)),
  encodePlaintext(1n, new Uint8Array(64), new Uint8Array(1)),
  encodePlaintext(1n, new Uint8Array(64), new Uint8Array(300)),
  encodePlaintext(1n, new Uint8Array(64), new Uint8Array(301)),
  encodePlaintext(2n ** 64n - 1n, bytes(64), bytes(5)),
  new Uint8Array(0),
  new Uint8Array(73),
  (() => {
    const p = encodePlaintext(1n, bytes(64), bytes(3));
    p[0] = 2;
    return p;
  })(),
  (() => {
    const p = encodePlaintext(9n, bytes(64), bytes(3));
    p[0] = 0;
    return p;
  })(),
].map((p) => {
  const parsed = parsePlaintext(p);
  return {
    plaintext: toHex(p),
    parsed: parsed ? { seq: parsed.seq.toString(), sig: toHex(parsed.sig), text: toHex(parsed.text) } : null,
  };
});

const hexes: unknown[] = [
  "",
  "00",
  "0",
  "abc",
  "zz",
  "AbCdEf01",
  "00ff",
  " 00",
  "00 ",
  "0x00",
  "００",
  7,
  null,
  true,
  ["00"],
];
const fromHexes = hexes.flatMap((s) =>
  [undefined, 0, 1, 2, 4].map((n) => ({ s, bytes: n ?? null, out: hexOf(fromHex(s, n)) })),
);

const groups = [
  ["11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222"],
  ["22222222-2222-4222-8222-222222222222", "11111111-1111-4111-8111-111111111111"],
  ["a", "a"],
  ["a", "B"],
  ["", "a"],
  ["a-b", "a"],
  ["～", "\u{1f600}"],
].map(([a, b]) => ({ a, b, dm: dmGroup(a, b), session: sessionGroup(a) }));

// eslint-disable-next-line no-console
console.log(
  JSON.stringify({ exchanges, verifyCases, idKeys, pairKeys, opens, plaintexts, fromHexes, groups }, null, 1),
);
