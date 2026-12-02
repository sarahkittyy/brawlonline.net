// Deflate64 ("enhanced deflate", zip method 9), which neither Node's zlib nor the zip tools the launcher has can
// unpack. Some mods ship their zips packed with it (7-Zip and Windows Explorer write it for large files): REX
// Raturdays TE's official download is one (docs/design/play-anything.md section 0.3).
//
// It is deflate (RFC 1951) with three changes: a 64 KiB window instead of 32 KiB, length code 285 taking 16 extra
// bits (lengths 3..65538) instead of meaning 258, and distance codes 30 and 31 (32769..65536) in use. Written after
// zlib's contrib/infback9 and Mark Adler's puff.c.
//
// The decoder is a generator so it can stop wherever its input runs out and go on with the next piece: the stream
// comes in pieces from a file or the network, and a card is gigabytes.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { Transform } from "stream";

const MAX_BITS = 15;
const FAST_BITS = 10;
const WINDOW = 65536;
/** What is unpacked between two hand-overs: far more than the longest match (65,538 bytes, length code 285). */
const OUT_BYTES = 4 * 1024 * 1024;

const LENGTH_BASE = [
  3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 3,
];
const LENGTH_EXTRA = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 16];
const DIST_BASE = [
  1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
  8193, 12289, 16385, 24577, 32769, 49153,
];
const DIST_EXTRA = [
  0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14,
];
/** The order the code length code's lengths come in. */
const CLEN_ORDER = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

export class Inflate64Error extends Error {}

/**
 * A Huffman code: `fast` decodes codes of up to FAST_BITS bits in one look-up (symbol << 4 | length; 0: a longer
 * code), `count` and `symbol` the rest bit by bit, as puff.c does.
 */
type Huffman = { fast: Int32Array; count: Uint16Array; symbol: Uint16Array };

function buildHuffman(lengths: Uint8Array, n: number): Huffman {
  const count = new Uint16Array(MAX_BITS + 1);
  for (let s = 0; s < n; s++) {
    count[lengths[s]]++;
  }
  count[0] = 0;
  let left = 1;
  for (let len = 1; len <= MAX_BITS; len++) {
    left = (left << 1) - count[len];
    if (left < 0) {
      throw new Inflate64Error("The packed data is damaged (a code is over-subscribed).");
    }
  }
  const offsets = new Uint16Array(MAX_BITS + 2);
  for (let len = 1; len <= MAX_BITS; len++) {
    offsets[len + 1] = offsets[len] + count[len];
  }
  const symbol = new Uint16Array(n);
  const fast = new Int32Array(1 << FAST_BITS);
  const nextCode = new Uint32Array(MAX_BITS + 1);
  let code = 0;
  for (let len = 1; len <= MAX_BITS; len++) {
    nextCode[len] = code;
    code = (code + count[len]) << 1;
  }
  for (let s = 0; s < n; s++) {
    const len = lengths[s];
    if (len === 0) {
      continue;
    }
    symbol[offsets[len]++] = s;
    const c = nextCode[len]++;
    if (len <= FAST_BITS) {
      // The stream holds a code's bits first bit first from the low end: the table is indexed by them reversed.
      let reversed = 0;
      for (let i = 0; i < len; i++) {
        reversed |= ((c >> i) & 1) << (len - 1 - i);
      }
      for (let i = reversed; i < 1 << FAST_BITS; i += 1 << len) {
        fast[i] = (s << 4) | len;
      }
    }
  }
  return { fast, count, symbol };
}

const FIXED = (() => {
  const lengths = new Uint8Array(288);
  lengths.fill(8, 0, 144);
  lengths.fill(9, 144, 256);
  lengths.fill(7, 256, 280);
  lengths.fill(8, 280, 288);
  const dist = new Uint8Array(32).fill(5);
  return { lit: buildHuffman(lengths, 288), dist: buildHuffman(dist, 32) };
})();

const EMPTY = Buffer.alloc(0);

/**
 * The decoder: `next(piece)` hands it input (null: there is no more) and runs it until it needs more or the
 * stream ends; what it unpacked meanwhile goes to `emit`. Returns true at the end of the stream.
 */
function* decode(emit: (data: Buffer) => void): Generator<void, void, Buffer | null> {
  let input: Buffer = EMPTY;
  let at = 0;
  let last = false;
  /** Zero bytes put in past the input's end, so the last code can be looked at whole. */
  let padding = 0;
  let bits = 0;
  let bitCount = 0;
  const out = Buffer.alloc(WINDOW + OUT_BYTES);
  let op = 0;
  let emitted = 0;
  /** Bytes unpacked so far: no match reaches further back than this. */
  let total = 0;

  const flush = () => {
    if (op > emitted) {
      emit(Buffer.from(out.subarray(emitted, op)));
      emitted = op;
    }
  };
  /** Room for `n` more bytes after the window. */
  const room = (n: number) => {
    if (op + n > out.length) {
      flush();
      const keep = Math.min(op, WINDOW);
      out.copy(out, 0, op - keep, op);
      op = keep;
      emitted = keep;
    }
  };

  for (;;) {
    // ---- the block's header: 3 bits ----
    while (bitCount < 3) {
      if (at < input.length) {
        bits |= input[at++] << bitCount;
        bitCount += 8;
      } else if (last) {
        padding++;
        bitCount += 8;
      } else {
        flush();
        const piece = yield;
        if (piece === null) {
          last = true;
        } else {
          input = piece;
          at = 0;
        }
      }
    }
    const final = bits & 1;
    const type = (bits >>> 1) & 3;
    bits >>>= 3;
    bitCount -= 3;

    if (type === 0) {
      // ---- stored: to a byte's boundary, LEN and NLEN, then LEN bytes as they are ----
      bits >>>= bitCount & 7;
      bitCount -= bitCount & 7;
      while (bitCount < 16) {
        if (at < input.length) {
          bits |= input[at++] << bitCount;
          bitCount += 8;
        } else if (last) {
          throw new Inflate64Error("The packed data ended early.");
        } else {
          flush();
          const piece = yield;
          if (piece === null) {
            last = true;
          } else {
            input = piece;
            at = 0;
          }
        }
      }
      const length = bits & 0xffff;
      bits >>>= 16;
      bitCount -= 16;
      while (bitCount < 16) {
        if (at < input.length) {
          bits |= input[at++] << bitCount;
          bitCount += 8;
        } else if (last) {
          throw new Inflate64Error("The packed data ended early.");
        } else {
          flush();
          const piece = yield;
          if (piece === null) {
            last = true;
          } else {
            input = piece;
            at = 0;
          }
        }
      }
      const inverse = bits & 0xffff;
      bits >>>= 16;
      bitCount -= 16;
      if (length !== (~inverse & 0xffff)) {
        throw new Inflate64Error("The packed data is damaged (a stored block's length).");
      }
      let left = length;
      // Whole bytes still in the bit buffer come first.
      while (left > 0 && bitCount >= 8) {
        room(1);
        out[op++] = bits & 0xff;
        bits >>>= 8;
        bitCount -= 8;
        left--;
      }
      while (left > 0) {
        if (at >= input.length) {
          if (last) {
            throw new Inflate64Error("The packed data ended early.");
          }
          flush();
          const piece = yield;
          if (piece === null) {
            last = true;
          } else {
            input = piece;
            at = 0;
          }
          continue;
        }
        const take = Math.min(left, input.length - at, OUT_BYTES);
        room(take);
        input.copy(out, op, at, at + take);
        op += take;
        at += take;
        left -= take;
      }
      total += length;
    } else if (type === 3) {
      throw new Inflate64Error("The packed data is damaged (a block of an unknown type).");
    } else {
      let lit = FIXED.lit;
      let dist = FIXED.dist;
      if (type === 2) {
        // ---- dynamic: the codes first ----
        while (bitCount < 14) {
          if (at < input.length) {
            bits |= input[at++] << bitCount;
            bitCount += 8;
          } else if (last) {
            padding++;
            bitCount += 8;
          } else {
            flush();
            const piece = yield;
            if (piece === null) {
              last = true;
            } else {
              input = piece;
              at = 0;
            }
          }
        }
        const nlen = (bits & 31) + 257;
        const ndist = ((bits >>> 5) & 31) + 1;
        const ncode = ((bits >>> 10) & 15) + 4;
        bits >>>= 14;
        bitCount -= 14;
        if (nlen > 286) {
          throw new Inflate64Error("The packed data is damaged (too many length codes).");
        }
        const lengths = new Uint8Array(286 + 32);
        for (let i = 0; i < ncode; i++) {
          while (bitCount < 3) {
            if (at < input.length) {
              bits |= input[at++] << bitCount;
              bitCount += 8;
            } else if (last) {
              padding++;
              bitCount += 8;
            } else {
              flush();
              const piece = yield;
              if (piece === null) {
                last = true;
              } else {
                input = piece;
                at = 0;
              }
            }
          }
          lengths[CLEN_ORDER[i]] = bits & 7;
          bits >>>= 3;
          bitCount -= 3;
        }
        const clen = buildHuffman(lengths, 19);
        lengths.fill(0, 0, 19);
        let index = 0;
        while (index < nlen + ndist) {
          // A code length code (up to 7 bits) and its extra bits (up to 7).
          while (bitCount < 14) {
            if (at < input.length) {
              bits |= input[at++] << bitCount;
              bitCount += 8;
            } else if (last) {
              padding++;
              bitCount += 8;
            } else {
              flush();
              const piece = yield;
              if (piece === null) {
                last = true;
              } else {
                input = piece;
                at = 0;
              }
            }
          }
          const symbol = slowDecode(clen, bits);
          if (symbol < 0) {
            throw new Inflate64Error("The packed data is damaged (a code length code).");
          }
          bits >>>= symbol & 15;
          bitCount -= symbol & 15;
          const sym = symbol >> 4;
          if (sym < 16) {
            lengths[index++] = sym;
            continue;
          }
          let value = 0;
          let repeat: number;
          if (sym === 16) {
            if (index === 0) {
              throw new Inflate64Error("The packed data is damaged (a repeat with nothing before it).");
            }
            value = lengths[index - 1];
            repeat = 3 + (bits & 3);
            bits >>>= 2;
            bitCount -= 2;
          } else if (sym === 17) {
            repeat = 3 + (bits & 7);
            bits >>>= 3;
            bitCount -= 3;
          } else {
            repeat = 11 + (bits & 127);
            bits >>>= 7;
            bitCount -= 7;
          }
          if (index + repeat > nlen + ndist) {
            throw new Inflate64Error("The packed data is damaged (too many code lengths).");
          }
          lengths.fill(value, index, index + repeat);
          index += repeat;
        }
        if (lengths[256] === 0) {
          throw new Inflate64Error("The packed data is damaged (no end-of-block code).");
        }
        lit = buildHuffman(lengths.subarray(0, nlen), nlen);
        dist = buildHuffman(lengths.slice(nlen, nlen + ndist), ndist);
      }

      // ---- the block's data ----
      const litFast = lit.fast;
      const distFast = dist.fast;
      for (;;) {
        while (bitCount < MAX_BITS) {
          if (at < input.length) {
            bits |= input[at++] << bitCount;
            bitCount += 8;
          } else if (last) {
            padding++;
            bitCount += 8;
          } else {
            flush();
            const piece = yield;
            if (piece === null) {
              last = true;
            } else {
              input = piece;
              at = 0;
            }
          }
        }
        let entry = litFast[bits & ((1 << FAST_BITS) - 1)];
        if (entry === 0) {
          entry = slowDecode(lit, bits);
          if (entry < 0) {
            throw new Inflate64Error("The packed data is damaged (a literal/length code).");
          }
        }
        bits >>>= entry & 15;
        bitCount -= entry & 15;
        const sym = entry >> 4;
        if (sym < 256) {
          if (op >= out.length) {
            room(1);
          }
          out[op++] = sym;
          total++;
          continue;
        }
        if (sym === 256) {
          break;
        }
        const lcode = sym - 257;
        if (lcode >= 29) {
          throw new Inflate64Error("The packed data is damaged (a length code past the last).");
        }
        let length = LENGTH_BASE[lcode];
        const lextra = LENGTH_EXTRA[lcode];
        if (lextra > 0) {
          while (bitCount < lextra) {
            if (at < input.length) {
              bits |= input[at++] << bitCount;
              bitCount += 8;
            } else if (last) {
              padding++;
              bitCount += 8;
            } else {
              flush();
              const piece = yield;
              if (piece === null) {
                last = true;
              } else {
                input = piece;
                at = 0;
              }
            }
          }
          length += bits & ((1 << lextra) - 1);
          bits >>>= lextra;
          bitCount -= lextra;
        }
        while (bitCount < MAX_BITS) {
          if (at < input.length) {
            bits |= input[at++] << bitCount;
            bitCount += 8;
          } else if (last) {
            padding++;
            bitCount += 8;
          } else {
            flush();
            const piece = yield;
            if (piece === null) {
              last = true;
            } else {
              input = piece;
              at = 0;
            }
          }
        }
        let dentry = distFast[bits & ((1 << FAST_BITS) - 1)];
        if (dentry === 0) {
          dentry = slowDecode(dist, bits);
          if (dentry < 0) {
            throw new Inflate64Error("The packed data is damaged (a distance code).");
          }
        }
        bits >>>= dentry & 15;
        bitCount -= dentry & 15;
        const dcode = dentry >> 4;
        let distance = DIST_BASE[dcode];
        const dextra = DIST_EXTRA[dcode];
        if (dextra > 0) {
          while (bitCount < dextra) {
            if (at < input.length) {
              bits |= input[at++] << bitCount;
              bitCount += 8;
            } else if (last) {
              padding++;
              bitCount += 8;
            } else {
              flush();
              const piece = yield;
              if (piece === null) {
                last = true;
              } else {
                input = piece;
                at = 0;
              }
            }
          }
          distance += bits & ((1 << dextra) - 1);
          bits >>>= dextra;
          bitCount -= dextra;
        }
        if (distance > total) {
          throw new Inflate64Error("The packed data is damaged (a distance too far back).");
        }
        if (op + length > out.length) {
          room(length);
        }
        let from = op - distance;
        if (distance >= length) {
          out.copy(out, op, from, from + length);
          op += length;
        } else {
          // The match overlaps what it writes: byte by byte.
          const end = op + length;
          while (op < end) {
            out[op++] = out[from++];
          }
        }
        total += length;
      }
    }
    if (padding * 8 > bitCount) {
      throw new Inflate64Error("The packed data ended early.");
    }
    if (final) {
      flush();
      return;
    }
  }
}

/** A code of `h` read bit by bit from `bits` (at least 15 there); symbol << 4 | its length, or -1. */
function slowDecode(h: Huffman, bits: number): number {
  let code = 0;
  let first = 0;
  let index = 0;
  for (let len = 1; len <= MAX_BITS; len++) {
    code |= (bits >>> (len - 1)) & 1;
    const count = h.count[len];
    if (code - count < first) {
      return (h.symbol[index + (code - first)] << 4) | len;
    }
    index += count;
    first += count;
    first <<= 1;
    code <<= 1;
  }
  return -1;
}

/** Unpacks a Deflate64 stream piece by piece. */
export class Inflate64 {
  private readonly outputs: Buffer[] = [];
  private readonly run = decode((data) => this.outputs.push(data));
  private done = false;

  constructor() {
    this.run.next();
  }

  /** Whether the stream's last block has been read. */
  get ended(): boolean {
    return this.done;
  }

  /** Hands it the next piece of the stream (null: the stream has no more); what that unpacked. */
  push(piece: Buffer | null): Buffer[] {
    if (!this.done) {
      if (piece === null || piece.length > 0) {
        this.done = this.run.next(piece).done === true;
      }
    }
    return this.outputs.splice(0);
  }
}

/** Unpacks a whole Deflate64 stream at once (tests, small entries). */
export function inflate64Sync(data: Buffer): Buffer {
  const inflater = new Inflate64();
  const out = [...inflater.push(data), ...inflater.push(null)];
  if (!inflater.ended) {
    throw new Inflate64Error("The packed data ended early.");
  }
  return Buffer.concat(out);
}

/** A stream that unpacks Deflate64, as zlib.createInflateRaw() does deflate. */
export function createInflate64(): Transform {
  const inflater = new Inflate64();
  return new Transform({
    transform(chunk: Buffer, _encoding, callback) {
      try {
        for (const out of inflater.push(chunk)) {
          this.push(out);
        }
        callback();
      } catch (err) {
        callback(err as Error);
      }
    },
    flush(callback) {
      try {
        for (const out of inflater.push(null)) {
          this.push(out);
        }
        callback(inflater.ended ? null : new Inflate64Error("The packed data ended early."));
      } catch (err) {
        callback(err as Error);
      }
    },
  });
}
