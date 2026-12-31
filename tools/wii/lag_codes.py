#!/usr/bin/env python3
"""The less-input-lag codes for Project+ on a real Wii, in assembly: what each does, and why, is in low_lag_card.py.

    python tools/wii/lag_codes.py            assemble and compare with low_lag_card.py, wii/app/lag_codes.h,
                                             website/wii/PPlus-Wii-Less-Lag.zip and the launcher's lag_codes.rs
    python tools/wii/lag_codes.py --write    write the last three: the codes the Wii app adds for online play, Project+'s
                                             RSBE01.GCT with the others in it, and the ones the launcher puts in it

Two forms of the same codes:
  - the card's (low_lag_card.py, for a card without Brawl Online);
  - the online one, in which `start` and `end` first look at a byte of the game's frame buffer object that
    the rollback module sets for as long as it runs (OURS). Then they leave the picture to the module
    (game-code/PPOnline/source/wii/rb_replay.cpp): a frame that is played again must show nothing, wait for nothing,
    and leave no drawing behind. The module cannot patch these places itself, as it does the others: Project+'s
    code handler writes the codes' branches again in every frame.

Needs toolchains/ (tools/gamecode/setup_toolchain.py). The toolchain has no objcopy, so .text is read from the object.
"""
import hashlib
import io
import struct
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HEADER = ROOT / "wii" / "app" / "lag_codes.h"
# Project+ 3.2.1's RSBE01.GCT.
STOCK_SIZE = 102112
STOCK_SHA256 = "bd3ecff31f6e44e94d191dd8d6e4ea8c15736234f038872b60bdf7c81dbfe525"
WEBSITE = ROOT / "website" / "wii" / "PPlus-Wii-Less-Lag.zip"
LAUNCHER = ROOT / "launcher" / "src-tauri" / "crates" / "wii_card" / "src" / "lag_codes.rs"
NOP = 0x60000000

# The frame buffer object (gfFrameBuffer, 0x805B5030, *(r13-0x4424)). Its last three bytes, which nothing of the game uses.
# (The byte before them, +0x74, is the game's: 0x80 the colours are drawn, 0x40 the depth, 0x08 the picture is copied.)
#   +0x75  1: the next copy clears the frame buffer
#   +0x76  what the picture start (0x80023AE4) does: 2 copy this frame's picture, 1 only clear, else as the game has it
#   +0x77 = 0xA5: the rollback module has the picture (OURS)
# Nothing clears them when the game starts: they hold what the program before left there. So a key and not "not 0", and
# the Wii launcher clears the word at 0x805B50A4 before the game (gc.txt), which sets its own byte in there itself.
OURS = 0xA5
CHECK = f"lbz 12,0x77(3)\ncmplwi 12,{OURS:#x}\nbne 5f\n"
# Words behind the OS's own code in the exception vectors, which nothing runs. The module puts its jumps there.
RENDER_STUB = 0x800008E0  # rb_replay.h RenderStub
END_STUB = 0x800004F0     # rb_replay.h EndStub


def call(a: int) -> str:
    return f"lis 12,{a >> 16:#x}\nori 12,12,{a & 0xffff:#x}\nmtctr 12\nbctrl\n"


# Brawl's pad alarm, 0.8 ms after each retrace instead of on a timer of its own.
PAD = "stw 31,0xc(1)\nlwz 3,-0x43e0(13)\ncmpwi 3,0\nbeq 1f\nlwz 0,0(3)\ncmpwi 0,0\nbne 1f\n" \
      "li 5,0\nli 6,0\nori 6,6,0xbdd8\nlis 7,0x8002\nori 7,7,0x8b20\n" + call(0x801D68F8) + "1:"

START = """lbz 12,0x76(3)
li 0,1
cmpwi 12,2
bne 2f
li 0,0
2: stb 0,0x75(3)
cmpwi 12,1
bne 9f
lbz 12,6(3)
cmplwi 12,0xf1
beqlr
stwu 1,-0x10(1)
mflr 0
stw 0,0x14(1)
stw 3,8(1)
lbz 0,7(3)
stw 0,0xc(1)
stb 12,7(3)
""" + call(0x80023ECC) + """lwz 3,8(1)
lwz 0,0xc(1)
stb 0,7(3)
lwz 0,0x14(1)
mtlr 0
addi 1,1,0x10
blr
9: stwu 1,-0x10(1)"""

END = "lwz 3,-0x4424(13)\nli 0,2\nstb 0,0x76(3)\n" + call(0x80023AE4) + """lwz 3,-0x4424(13)
li 0,1
stb 0,0x76(3)
lwz 12,-0x43e0(13)
cmpwi 12,0
beq 4f
.long 0x7d6c42e6
3: lwz 0,0(12)
cmpwi 0,0
beq 4f
.long 0x7c0c42e6
subf 0,11,0
srwi 0,0,16
cmpwi 0,0
beq 3b
4: lwz 0,0x14(1)"""


def jump(a: int) -> str:
    return f"lis 12,{a >> 16:#x}\nori 12,12,{a & 0xffff:#x}\nmtctr 12\n"


# The module's own picture start answers for it (jumped to: it returns to the caller itself).
START_ONLINE = CHECK + jump(RENDER_STUB) + "bctr\n5: " + START
# A frame played again (the module says so in r3) ends here: no picture, no wait.
END_ONLINE = "lwz 3,-0x4424(13)\n" + CHECK + jump(END_STUB) + \
             "bctrl\ncmpwi 3,0\nbne 4f\n5: " + END


def assemble(source: str) -> bytes:
    clang = next((ROOT / "toolchains").glob("kuribo-llvm-*/bin/clang*"))
    with tempfile.TemporaryDirectory() as tmp:
        s, o = Path(tmp) / "a.s", Path(tmp) / "a.o"
        s.write_text(source + "\n")
        subprocess.run([clang, "-target", "powerpc-unknown-elf", "-c", s, "-o", o], check=True)
        d = o.read_bytes()
    shoff, entsize, count, names = struct.unpack_from(">I", d, 32)[0], *struct.unpack_from(">HHH", d, 46)
    head = [struct.unpack_from(">10I", d, shoff + i * entsize) for i in range(count)]
    for h in head:
        name = head[names][4] + h[0]
        if d[name:d.index(b"\0", name)] == b".text":
            return d[h[4]:h[4] + h[5]]
    raise SystemExit("no .text")


def hook(address: int, source: str) -> bytes:
    b = assemble(source)
    if len(b) // 4 % 2 == 0:
        b += struct.pack(">I", NOP)
    b += bytes(4)
    return struct.pack(">II", 0xC2000000 | address & 0x1FFFFFF, len(b) // 8) + b


def word(address: int, value: int) -> bytes:
    return struct.pack(">II", 0x04000000 | address & 0x1FFFFFF, value)


def codes(online: bool) -> dict:
    return {
        "pad": word(0x8002BA70, NOP) + hook(0x80023CB4, PAD),
        "nodone": word(0x80023AFC, NOP),
        "clear": word(0x80023FD0, 0x889E0075),
        "start": hook(0x80023AE4, START_ONLINE if online else START),
        "end": hook(0x80023C98, END_ONLINE if online else END),
    }


def header() -> str:
    data = b"".join(codes(True).values())
    rows = ["    " + ",".join(f"0x{b:02x}" for b in data[i:i + 16]) + "," for i in range(0, len(data), 16)]
    return ("// Less input lag, for a card with Brawl Online. Written by tools/wii/lag_codes.py --write: the source is there.\n"
            "#pragma once\nstatic const unsigned char lagCodes[] = {\n" + "\n".join(rows) + "\n};\n")


def less_lag_zip() -> bytes:
    """Project+ 3.2.1's RSBE01.GCT with the codes, to unpack over its SD card. Project+'s part is read from the zip
    itself: the codes are behind it."""
    import low_lag_card
    name = "Project+/RSBE01.GCT"
    with zipfile.ZipFile(WEBSITE) as z:
        stock = z.read(name)[:STOCK_SIZE - len(low_lag_card.END)] + low_lag_card.END
    if hashlib.sha256(stock).hexdigest() != STOCK_SHA256:
        raise SystemExit(f"{WEBSITE.name} does not have Project+ 3.2.1's RSBE01.GCT")
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:      # stored: the same bytes with every zlib
        info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
        info.create_system, info.external_attr = 3, 0o644 << 16
        z.writestr(info, low_lag_card.build(stock))
    return buf.getvalue()


def rust() -> str:
    import low_lag_card
    data = b"".join(bytes.fromhex(c) for c in low_lag_card.CODES.values())
    rows = ["    " + ", ".join(f"0x{b:02x}" for b in data[i:i + 16]) + ",\n" for i in range(0, len(data), 16)]
    places = ", ".join(f"0x{a & 0xFFFFFF:06x}" for a in sorted(low_lag_card.OURS))
    return RUST.replace("LIMIT_", str(low_lag_card.LIMIT)).replace("PLACES_", places).replace("LENGTH_", str(len(data))) \
        .replace("ROWS_", "".join(rows))


RUST = """//! Less input lag for Project+ on a real Wii: the codes of tools/wii/low_lag_card.py, put in RSBE01.GCT as it does.
//! Written by tools/wii/lag_codes.py --write.

/// The largest file that is known to load.
const LIMIT: usize = LIMIT_;
/// The places the codes change.
const PLACES: [u32; 6] = [PLACES_];
const HEADER: [u8; 8] = [0x00, 0xd0, 0xc0, 0xde, 0x00, 0xd0, 0xc0, 0xde];
const END: [u8; 8] = [0xf0, 0, 0, 0, 0, 0, 0, 0];

/// `stock` (RSBE01.GCT) with the codes before its end mark.
pub fn add_to(stock: &[u8]) -> Result<Vec<u8>, String> {
    if !stock.len().is_multiple_of(8) || !stock.starts_with(&HEADER) {
        return Err("RSBE01.GCT is not a code file".into());
    }
    let Some(list) = stock.strip_suffix(&END) else { return Err("RSBE01.GCT has no end".into()) };
    let changed = |w: &[u8]| matches!(w[0], 0x04 | 0xc2) && PLACES.contains(&u32::from_be_bytes([0, w[1], w[2], w[3]]));
    if list.chunks_exact(4).any(changed) {
        return Err("RSBE01.GCT has less input lag already".into());
    }
    let out = [list, &CODES, &END].concat();
    if out.len() > LIMIT {
        return Err("RSBE01.GCT has no room for the codes".into());
    }
    Ok(out)
}

#[rustfmt::skip]
const CODES: [u8; LENGTH_] = [
ROWS_];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codes_go_before_the_end_once() {
        let stock = [&HEADER[..], &[0x04, 0, 0, 1, 0, 0, 0, 0], &END].concat();
        let out = add_to(&stock).unwrap();
        assert_eq!((out.len(), &out[..16], &out[out.len() - 8..]), (stock.len() + CODES.len(), &stock[..16], &END[..]));
        assert!(add_to(&out).is_err() && add_to(&stock[..16]).is_err() && add_to(&stock[8..]).is_err());
    }
}
"""


def main() -> None:
    import low_lag_card
    for name, code in codes(False).items():
        if code.hex() != low_lag_card.CODES[name]:
            raise SystemExit(f"{name}: low_lag_card.py has other bytes\n{code.hex()}")
    for path, text in (HEADER, header()), (WEBSITE, less_lag_zip()), (LAUNCHER, rust()):
        data = text if isinstance(text, bytes) else text.encode()
        if "--write" in sys.argv:
            path.write_bytes(data)
        elif not path.is_file() or path.read_bytes().replace(b"\r\n", b"\n") != data.replace(b"\r\n", b"\n"):
            raise SystemExit(f"{path.name} is out of date: --write")
    print("same as low_lag_card.py;", len(b"".join(codes(True).values())), "bytes for online play,",
          len(b"".join(codes(False).values())), "without")


if __name__ == "__main__":
    main()
