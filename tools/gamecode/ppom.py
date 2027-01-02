#!/usr/bin/env python3
"""Harness side of the PPOM game<->Dolphin channel (mirror of game-code/PPOnline/include/ppom.h).

Dolphin services the mailbox itself (Source/Core/Core/Online/GameBridge.cpp, at the frame-end
boundary). `serve` here and `drive.py mbx-serve` play Dolphin's part with `read_mem` / `write_mem`
for experiments without a server: turn Dolphin's servicing off first
(`python -m ppharness cmd --port P game_bridge_config enabled=false`).

    python tools/gamecode/ppom.py --port P find
    python tools/gamecode/ppom.py --port P dump               # header, mailbox, debug counters
    python tools/gamecode/ppom.py --port P log                 # MuMsg::printIndex call log
    python tools/gamecode/ppom.py --port P cfg 0x7             # set feature flags
    python tools/gamecode/ppom.py --port P serve [--peer-name N --peer-code C --state 4]
          [--codes ABCD#123,EFGH#456]
          answer every request once (FIND_OPPONENT -> GET_MATCH_STATE response;
          FETCH_CODE_SUGGESTION from --codes, newest first, with Dolphin's search)
"""

from __future__ import annotations

import argparse
import struct
import sys
import time
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "harness"))
from ppharness.client import HarnessClient  # noqa: E402

MAGIC = b"PPOM"
SYRINGE_HEAP = (0x817BA5A0, 0x10000)   # P+ v3.2 Syringe.asm: heap 60 start, size 0x10000

CMD = {0xB3: "GET_MATCH_STATE", 0xB4: "FIND_OPPONENT", 0xB6: "OPEN_LOGIN", 0xB8: "UPDATE",
       0xB9: "GET_ONLINE_STATUS", 0xBA: "CLEANUP_CONNECTION", 0xBE: "FETCH_CODE_SUGGESTION",
       0xE3: "GET_RANK", 0xD0: "ROOM"}
MODES = {0: "ranked", 1: "unranked", 2: "direct", 3: "teams", 5: "twos"}

SCROLL = {0: "none", 1: "older", 2: "newer", 3: "reset"}   # Slippi AutoComplete.s

REQ_SLOTS, REQ_SIZE, REQ_PAYLOAD = 4, 0x80, 0x78
RESP_PAYLOAD = 0x1F8
CODE_LEN, NAME_LEN, ERROR_LEN = 9, 16, 120

# Mailbox offsets (relative to the mailbox start)
MB_REQ_WRITE, MB_REQ_READ, MB_RESP_COUNT, MB_RESP_SEEN = 0x0, 0x4, 0x8, 0xC
MB_REQ = 0x10
MB_RESP = MB_REQ + REQ_SLOTS * REQ_SIZE          # 0x210


@dataclass
class Block:
    addr: int
    version: int
    size: int
    mailbox: int
    mailbox_size: int
    debug: int
    debug_size: int
    session: int = 0
    session_size: int = 0
    local: int = 0
    local_size: int = 0


def u16s(s: str, n: int) -> bytes:
    s = s[: n - 1]
    return b"".join(struct.pack(">H", ord(c)) for c in s).ljust(2 * n, b"\0")


def from_u16s(b: bytes) -> str:
    out = []
    for i in range(0, len(b), 2):
        c = struct.unpack_from(">H", b, i)[0]
        if c == 0:
            break
        out.append("#" if c == 0xFF03 else chr(c))
    return "".join(out)


PPOM_MODULE_ID = 20560          # the plugin's REL id (game-code/PPOnline/Makefile RELID)
OS_MODULE_LIST = 0x800030C8


def _is_mem(a: int, n: int = 4) -> bool:
    return (0x80000000 <= a and a + n <= 0x81800000) or (0x90000000 <= a and a + n <= 0x94000000)


def _module_data_ranges(c: HarnessClient) -> list[tuple[int, int]]:
    """The data sections of the plugin's module (REL id 20560) from the OS module list, as
    Dolphin's GameBridge finds the block. The plugin is linked into the Network heap by its
    loader since 2026-10-10 (docs/game-code.md section 2); older builds sit in the Syringe heap."""
    out = []
    m = c.read_u32(OS_MODULE_LIST)
    for _ in range(64):
        if not m or not _is_mem(m, 0x40):
            break
        mid, nxt, _prv, nsec, secoff = struct.unpack_from(">5I", c.read_mem(m, 0x14), 0)
        if mid == PPOM_MODULE_ID and 0 < nsec <= 64 and _is_mem(secoff, 8 * nsec):
            secs = c.read_mem(secoff, 8 * nsec)
            for i in range(nsec):
                off, size = struct.unpack_from(">II", secs, 8 * i)
                if off and not off & 1 and 0x100 < size < 0x40000 and _is_mem(off, size):
                    out.append((off, size))
            break
        m = nxt
    return out


def _parse_block(c: HarnessClient, a: int):
    hdr = c.read_mem(a, 0x24)
    if hdr[:4] != MAGIC:
        return None
    ver, sz, mbo, mbs, so, ss, lo, ls, dbo, dbs = struct.unpack_from(">HHHHHHHHHH", hdr, 4)
    if 1 <= ver <= 14 and 0x100 < sz < 0x4000 and mbo and dbo:
        return Block(a, ver, sz, a + mbo, mbs, a + dbo, dbs, a + so if ss else 0, ss,
                     a + lo if ls else 0, ls)
    return None


def find_block(c: HarnessClient) -> Block:
    """Where Dolphin's GameBridge found the block, else the plugin module's data sections (the
    loader links the plugin into the Network heap since 2026-10-10), else the Syringe heap."""
    try:
        st = c.call("game_bridge_status")
        if st.get("found"):
            b = _parse_block(c, int(st["block"]))
            if b:
                return b
    except Exception:  # noqa: BLE001 - an older Dolphin, or GameBridge not there yet
        pass
    for start, size in _module_data_ranges(c) + [SYRINGE_HEAP]:
        mem = c.read_mem(start, size)
        i = 0
        while True:
            i = mem.find(MAGIC, i)
            if i < 0:
                break
            b = _parse_block(c, start + i) if i % 4 == 0 else None
            if b:
                return b
            i += 4
    raise SystemExit("PPOM block not found (plugin not loaded?)")


def read_requests(c: HarnessClient, b: Block):
    mb = c.read_mem(b.mailbox, MB_RESP)
    wr, rd, rc, rs = struct.unpack_from(">4I", mb, 0)
    reqs = []
    for k in range(REQ_SLOTS):
        o = MB_REQ + k * REQ_SIZE
        seq, cmd = struct.unpack_from(">IB", mb, o)
        reqs.append((seq, cmd, mb[o + 8:o + 8 + REQ_PAYLOAD]))
    return (wr, rd, rc, rs), reqs


def code_suggestion_request(payload: bytes) -> dict:
    """0xBE request: {mode u8, scroll u8, inputLen u8, pad, index u32, input u16[9]}."""
    mode, scroll, n = payload[0], payload[1], payload[2]
    index = struct.unpack_from(">I", payload, 4)[0]
    text = from_u16s(payload[8:8 + 2 * CODE_LEN])
    text = "".join(chr(ord(ch) - 0xFEE0) if 0xFF01 <= ord(ch) <= 0xFF5E else ch for ch in text)
    return {"mode": mode, "scroll": scroll, "input": text[:n], "index": index}


def code_suggestion_payload(found: bool, code: str, index: int) -> bytes:
    """0xBE response: {found u8, len u8, pad[2], index u32, code u16[9]}; not found: the input."""
    return struct.pack(">BBxxI", 1 if found else 0, len(code), index) + u16s(code, CODE_LEN)


def decode_code_suggestion(payload: bytes) -> dict:
    found, n = payload[0], payload[1]
    index = struct.unpack_from(">I", payload, 4)[0]
    return {"found": bool(found), "len": n, "index": index,
            "code": from_u16s(payload[8:8 + 2 * CODE_LEN])}


def suggest(codes: list[str], prefix: str, index: int, scroll: int) -> tuple[bool, int, str]:
    """Slippi's handleNameEntryLoad (and Dolphin's RecentCodes::SuggestFrom) over `codes`, newest
    first: (found, index, code)."""
    prefix = prefix.upper()

    def match(i: int) -> bool:
        return 0 <= i < len(codes) and codes[i].upper().startswith(prefix)

    cur = {1: index + 1, 2: max(index - 1, 0) if index > 0 else index, 3: 0}.get(scroll, index)
    step = -1 if scroll == 2 else 1
    while 0 <= cur < len(codes) and not match(cur):
        cur += step
    if match(cur):
        return True, cur, codes[cur].upper()
    if match(index):
        return True, index, codes[index].upper()
    return False, index, prefix


def describe_request(cmd: int, payload: bytes) -> str:
    if cmd == 0xBE:
        r = code_suggestion_request(payload)
        return (f"FETCH_CODE_SUGGESTION mode={MODES.get(r['mode'], r['mode'])} "
                f"scroll={SCROLL.get(r['scroll'], r['scroll'])} input={r['input']!r} index={r['index']}")
    if cmd == 0xB4:
        mode, ch, cos, team = payload[:4]
        code = from_u16s(payload[4:4 + 2 * CODE_LEN])
        return f"FIND_OPPONENT mode={MODES.get(mode, mode)} code={code!r} char={ch:#x} costume={cos} team={team}"
    return f"{CMD.get(cmd, hex(cmd))} {payload[:16].hex()}"


def match_state_payload(mm_state: int, peer_name: str = "", peer_code: str = "", error: str = "",
                        role: int = 0, phase: int = 0, percent: int = 0) -> bytes:
    p = struct.pack(">BBBB", mm_state, role, phase, percent)
    p += u16s(peer_name, NAME_LEN) + u16s(peer_code, CODE_LEN) + b"\0\0" + u16s(error, ERROR_LEN)
    return p


def write_response(c: HarnessClient, b: Block, seq: int, cmd: int, payload: bytes, status: int = 0) -> None:
    body = struct.pack(">IBBxx", seq, cmd, status) + payload.ljust(RESP_PAYLOAD, b"\0")
    c.write_mem(b.mailbox + MB_RESP, body)
    rc = struct.unpack(">I", c.read_mem(b.mailbox + MB_RESP_COUNT, 4))[0]
    c.write_mem(b.mailbox + MB_RESP_COUNT, struct.pack(">I", rc + 1))   # publish last


def post(c: HarnessClient, b: Block, cmd: int, payload: bytes = b"") -> int:
    """Tests: post a request as the game does (ppom.cpp post): the slot first, its seq word, then
    reqWrite. Only while the plugin itself posts nothing (its own counter would reuse the seq)."""
    wr = struct.unpack(">I", c.read_mem(b.mailbox + MB_REQ_WRITE, 4))[0]
    seq = wr + 1
    slot = b.mailbox + MB_REQ + ((seq - 1) % REQ_SLOTS) * REQ_SIZE
    c.write_mem(slot + 4, bytes([cmd, 0, 0, 0]) + payload[:REQ_PAYLOAD].ljust(REQ_PAYLOAD, b"\0"))
    c.write_mem(slot, struct.pack(">I", seq))
    c.write_mem(b.mailbox + MB_REQ_WRITE, struct.pack(">I", seq))
    return seq


def read_response(c: HarnessClient, b: Block) -> dict:
    """The response in the mailbox now: {seq, cmd, status, payload}."""
    raw = c.read_mem(b.mailbox + MB_RESP, 8 + RESP_PAYLOAD)
    seq, cmd, status = struct.unpack_from(">IBB", raw, 0)
    return {"seq": seq, "cmd": cmd, "status": status, "payload": raw[8:]}


def consume(c: HarnessClient, b: Block, upto: int) -> None:
    c.write_mem(b.mailbox + MB_REQ_READ, struct.pack(">I", upto))


DEBUG_LOG = 16   # ppom.h DEBUG_LOG: entries in the Debug print ring
DEBUG_FIELDS = ("frames", "printCount", "overrides", "lastError", "cfg", "menuState")

CFG_TEST_RULES = 1 << 6   # ppom.h Cfg: the online ruleset keeps the set rule's stocks and times
CFG_TEST_OPEN_RULES = 1 << 8   # ppom.h Cfg: open the room's rules menu, as the RULES button does
CFG_TEST_HOLD_ROOM_LEAVE = 1 << 9   # ppom.h Cfg: the search's CSS waits instead of leaving for the room


def set_cfg_bits(c: HarnessClient, bits: int, on: bool = True) -> int:
    """Set (or clear) DEBUG cfg feature bits; returns the new cfg."""
    b = find_block(c)
    cfg = struct.unpack(">I", c.read_mem(b.debug + 0x10, 4))[0]
    cfg = (cfg | bits) if on else (cfg & ~bits)
    c.write_mem(b.debug + 0x10, struct.pack(">I", cfg))
    return cfg


def allow_test_rules(c: HarnessClient) -> None:
    """Tests that write short rules (brawl.write_rules) into an online CSS: the plugin forces the
    online ruleset at every match setup, and with this flag keeps the written stocks and times
    (both machines must write the same). Items, pause and hazards are still forced."""
    set_cfg_bits(c, CFG_TEST_RULES)


def read_debug(c: HarnessClient, b: Block) -> dict:
    d = c.read_mem(b.debug, b.debug_size)
    vals = dict(zip(DEBUG_FIELDS, struct.unpack_from(">6I", d, 0)))
    nscratch = 16 if b.version >= 2 else 10
    vals["scratch"] = list(struct.unpack_from(f">{nscratch}I", d, 0x18))
    # scratch[0] 0xBE requests sent; [1] CSS lock | phase << 4; [2] Z accepts << 24 |
    # found << 16 | suggestion index; [3] rules applied; [4] keypad 1 open / 2 OK / 3 closed;
    # [5] hand mode (8 = keypad), or the waiting room's flow (training_room.cpp, in the room and
    # after it); [6], [8], [9] menu hooks (netmenu.cpp); [7] the ONLINE page lock:
    # GET_ONLINE_STATUS state + 1 (0 = no answer yet) | A presses refused << 8
    log = []
    for k in range(DEBUG_LOG):
        lr, msg, win, line, data = struct.unpack_from(">IIHhI", d, 0x18 + 4 * nscratch + 16 * k)
        log.append((lr, msg, win, line, data))
    vals["log"] = log
    return vals


PORT_VALUES_SIZE = 0x3C
LAYOUT_SIZE = 0x2D
PV_STOCKS = 0x39   # (still v8) the count picked on the STOCKS box under stock control, 0 none
PV_SLOT_COLOUR = 0x3A   # (still v8) P+'s slot colour picked on the CSS + 1, 0 none
PV_CONTROLLER = 0x3B    # (still v8) 1: the player locked in with a Wii Remote (PV_WII)


def port_values(d: bytes) -> dict:
    """PortValues (v3): a player's name tag and its controls (ppom.h)."""
    flags, rumble = d[0], d[1]
    return {"tag": bool(flags & 1), "shown_red": bool(flags & 2), "rumble": rumble, "tag_name": from_u16s(d[2:12]),
            "layout": d[12:12 + LAYOUT_SIZE].hex(), "tap_jump": bool(d[12 + 11] & 0x80),
            "stocks": d[PV_STOCKS], "slot_colour": d[PV_SLOT_COLOUR], "wii": bool(d[PV_CONTROLLER] & 1)}


# v15: the alternate-stage buttons above the asl byte (ppom.h aslWord: A, B, X, Y, START), the
# lock-in's in LOCAL and SESSION's in its Special block.
L_LOCK_ASL_HIGH = 0x1A0
S_ASL_HIGH = 0x2C0 + 0x25
ASL_SECRET, ASL_HIGH = 0x80, 0x1F


def asl_word(low: int, high: int) -> int:
    """ppom.h aslWord: the asl byte, and the buttons above it (none with a secret list's entry)."""
    return low if low & ASL_SECRET else ((high & ASL_HIGH) << 8) | low


def read_local(c: HarnessClient, b: Block) -> dict:
    """LOCAL (v3): Dolphin's view of this player's session and the game's lock-in (with the
    player's port values)."""
    d = c.read_mem(b.local, b.local_size or 0x40)
    seq, state, port, rready, disc = struct.unpack_from(">IBBBB", d, 0)
    lseq, ready, css, kind, costume, stage, asl, game = struct.unpack_from(">IBBBBHBB", d, 0x28)
    asl = asl_word(asl, d[L_LOCK_ASL_HIGH] if len(d) > L_LOCK_ASL_HIGH else 0)
    return {"seq": seq, "state": state, "local_port": port, "remote_ready": rready,
            "disconnected": disc, "peer_name": from_u16s(d[8:8 + 2 * NAME_LEN]),
            "lock": {"seq": lseq, "ready": ready, "css": css, "char_kind": kind, "costume": costume,
                     "stage_pick": stage, "asl": asl, "game": game,
                     **({"team": d[0x34]} if b.version >= 4 else {})},
            "lock_pad": d[0x35],   # the controller whose START locked in: GameCube 0-3, Wii Remotes 4-7
            **({"own": port_values(d[0x40:0x40 + PORT_VALUES_SIZE]),
                "hud_disconnected": d[0x7C], "desynced": d[0x7D], "quit_left": d[0x7F]}
               if len(d) >= 0x80 else {}),
            **({"own_cursor": sss_cursor(d[L_OWN_CURSOR:L_OWN_CURSOR + 8]),
                "cursors": [sss_cursor(d[L_CURSORS + 8 * i:L_CURSORS + 8 * (i + 1)]) for i in range(4)]}
               if len(d) >= L_CURSORS + 32 else {}),
            **({"potato": d[L_POTATO]} if len(d) > L_POTATO else {}),
            **({"codes": d[L_CODES]} if len(d) > L_CODES else {}),
            **({"aspect": struct.unpack_from(">f", d, L_ASPECT)[0]} if len(d) >= L_ASPECT + 4 else {})}


# ---- v10: the stage select's cursors (LOCAL; docs/game-code.md §11) ----
L_OWN_CURSOR, L_CURSORS = 0xC8, 0xD0
# v11: potato mode (LOCAL; docs/game-code.md, Potato mode): Dolphin's [Online] PotatoMode, every frame.
L_POTATO = 0xF0
# (still v11) a 2v2 session between games (docs/design/2v2.md): seconds left to ready up, ports ready.
L_READY_SECONDS, L_READY_PORTS = 0xF1, 0xF2
# (still v13) the launcher's Gecko Codes that are on (docs/game-code.md, Gecko Codes), one bit each.
L_CODES = 0xF3
CODE_NO_SCREEN_SHAKE, CODE_RED_FLASH_L_CANCEL, CODE_HOLD_TO_PAUSE, CODE_RESULTS_SCREEN = 1 << 0, 1 << 1, 1 << 2, 1 << 3
# v12: any screen shape (LOCAL; docs/game-code.md, Any screen shape): the shape this machine shows
# the picture at (width / height, f32), Dolphin's every frame; 0 = as the game draws it.
L_ASPECT = 0xF4
# (still v15) the results screen after an online match (docs/game-code.md, Results screen): this player
# is on it; the other players who are on theirs (bits).
L_RESULTS, L_RESULTS_PORTS = 0x1A2, 0x1A3
# (still v15) 1: that shape is Options > Screen > Standard's picture (a match is drawn as Brawl's 4:3).
L_STANDARD = 0x1A1


# BUILD (ppom.h Build; docs/game-code.md, "The build's own tables"): what the build of the game can
# produce, game-written. The header names it at +0x18 (offset) / +0x1A (size), words that were
# reserved: 0 in a plugin from before 2026-11-14.
H_BUILD_OFF = 0x18


def read_build(c: HarnessClient, b: Block) -> dict | None:
    """The game's own lists: {"seq", "char_kinds": [gmCharacterKind, ...], "slots",
    "stage_kinds": [srStageKind, ...] (None from a BUILD without them, before 0x48 bytes)}, or
    None when the plugin has no BUILD."""
    off, size = struct.unpack(">HH", c.read_mem(b.addr + H_BUILD_OFF, 4))
    if off < 0x24 or size < 0x28 or off + size > b.size:
        return None
    d = c.read_mem(b.addr + off, min(size, 0x48))
    kinds = [k for k in range(0x100) if d[4 + (k >> 3)] & (1 << (k & 7))]
    stages = [k for k in range(0x100) if d[0x28 + (k >> 3)] & (1 << (k & 7))] if len(d) >= 0x48 else None
    out = {"seq": struct.unpack_from(">I", d, 0)[0], "char_kinds": kinds,
           "slots": struct.unpack_from(">H", d, 0x24)[0], "stage_kinds": stages}
    if size >= 0x4C:
        # The build's profile (game-code build.h Build::profileWord).
        word = struct.unpack(">I", c.read_mem(b.addr + off + 0x48, 4))[0]
        out["profile"] = {"stage_design": ("none", "pplus-old", "pplus", "project-m")[word & 3],
                          "alt_costumes": ("none", "pplus", "hidden-sets", "?")[(word >> 2) & 3],
                          "code_menu": bool(word & 0x10), "stage_alternates": bool(word & 0x20),
                          "card_folder": bool(word & 0x40), "slot_table": bool(word & 0x80),
                          "plugin": ("pplus", "pex", "rex", "?")[(word >> 16) & 3],
                          "missing": [n for bit, n in ((0x100, "slot table"), (0x200, "stage select"),
                                                       (0x400, "card folder"), (0x800, "plugin"))
                                      if word & bit]}
    return out


# LAYOUT (ppom.h Layout): where the plugin's own things go on the build's screens, for a build
# whose menu art is not P+'s. Dolphin writes it from mm's hello-resp (`layout`, the build's entry
# of server/config/games.json). Named by the header's words at 0x1C (offset, size); the groups
# in its order: (name, the `set` bit, the index of its first value, how many).
H_LAYOUT_OFF = 0x1C
LAYOUT_GROUPS = (("sssLine", 1, 0, 5), ("cardPlates", 2, 5, 3), ("cssBar", 4, 8, 14), ("cssButtons", 8, 22, 28),
                 ("sssCards", 16, 50, 5), ("cssText", 32, 55, 5), ("hazards", 64, 60, 1), ("sssHint", 128, 61, 3),
                 ("autoLCancel", 256, 64, 1), ("cardRects", 512, 65, 12), ("mkClause", 1024, 77, 1),
                 ("finalSmashGuard", 2048, 78, 1))
LAYOUT_VALUES = 79
LAYOUT_MIN_VALUES = 50   # (a plugin before sssCards; each group after it is there when the LAYOUT is big enough)


def layout_of(folder: str) -> dict:
    """The `layout` of the build in card folder `folder` ("Cobalt") in server/config/games.json,
    {} for a build with P+'s art (or none listed), as mm sends it: with `autoLCancel` [1] when the
    build's Unranked rules have auto L-cancel on (mm engine.rs hello_layout)."""
    import json
    games = json.loads((Path(__file__).resolve().parents[2] / "server" / "config" / "games.json").read_text())
    g = next((g for g in games["games"] if g["folder"] == folder), {})
    layout = dict(g.get("layout") or {})
    if g.get("rulesets", {}).get("unranked", {}).get("rules", {}).get("autoLCancel"):
        layout["autoLCancel"] = [1.0]
    return layout


def layout_values(c: HarnessClient, b: Block) -> tuple[int, int]:
    """The address of the plugin's LAYOUT and how many values it has; (0, 0) in a plugin without it."""
    off, size = struct.unpack(">HH", c.read_mem(b.addr + H_LAYOUT_OFF, 4))
    if off >= 0x24 and size >= 8 + 4 * LAYOUT_MIN_VALUES and off + size <= b.size:
        return b.addr + off, min(LAYOUT_VALUES, (size - 8) // 4)
    return 0, 0


def layout_section(c: HarnessClient, b: Block) -> int:
    """The address of the plugin's LAYOUT, 0 in a plugin without it."""
    return layout_values(c, b)[0]


def write_layout(c: HarnessClient, b: Block, layout: dict, seq: int = 1) -> bool:
    """A build's layout into the plugin's LAYOUT, as Dolphin writes it (GameBridge PutLayout): the
    groups the entry has over the plugin's own (P+'s), then which and `seq`. A group the plugin's
    LAYOUT has no room for is left out, as Dolphin leaves it."""
    at, have = layout_values(c, b)
    if not at:
        return False
    bits = 0
    for name, bit, first, count in LAYOUT_GROUPS:
        group = layout.get(name)
        if group is None or first + count > have:
            continue
        flat = [x for row in group for x in row] if name in ("cssButtons", "cardRects") else list(group)
        assert len(flat) == count, (name, len(flat))
        c.write_mem(at + 8 + 4 * first, struct.pack(f">{count}f", *flat))
        bits |= bit
    if bits:
        old = struct.unpack(">I", c.read_mem(at + 4, 4))[0]
        c.write_mem(at, struct.pack(">II", seq, old | bits))
    return True


def read_layout(c: HarnessClient, b: Block) -> dict | None:
    """The plugin's LAYOUT: {"seq", "set": the groups Dolphin wrote, and each group's values as
    the plugin places by them (P+'s where Dolphin wrote none)}; None in a plugin without it."""
    at, have = layout_values(c, b)
    if not at:
        return None
    seq, bits, *values = struct.unpack(f">II{have}f", c.read_mem(at, 8 + 4 * have))
    out: dict = {"seq": seq, "set": [name for name, bit, _, _ in LAYOUT_GROUPS if bits & bit]}
    for name, _bit, first, count in LAYOUT_GROUPS:
        if first + count <= have:
            out[name] = values[first:first + count]
    return out


def potato_state(c: HarnessClient, b: Block) -> dict:
    """Potato mode as this machine runs it (docs/game-code.md, Potato mode), read in a match:
    LOCAL.potato, the scene root's shadow bit (g_gfSceneRoot+0x464 & 0x40) and the stage pieces'
    models that don't draw (nw4r ScnObj flags +0xCC & 0x60), as "ground[i]", and of the others the
    objects that don't (ResShpData flags +0x34 & 2), as {"ground[i]": [object, ...]}. The grounds are
    gfTaskScheduler's render lists' Category_Ground tasks (potato.cpp walks the same)."""
    def is_ptr(p: int) -> bool:  # potato.cpp's isPtr: MEM1 or MEM2
        return 0x80000000 <= p < 0x81800000 or 0x90000000 <= p < 0x94000000

    root = c.read_u32(0x8059FF80)
    sched = c.read_u32(0x805A0068)
    hidden, objects = [], {}
    for lst in range(14):
        t, n = c.read_u32(sched + 0xF8 + 4 * lst), 0
        while is_ptr(t) and n < 512:
            task = c.read_mem(t, 0x48)
            if (struct.unpack_from(">I", task, 0x2C)[0] >> 7) & 0xFF == 0x06:
                name_ptr = struct.unpack_from(">I", task, 0)[0]
                name = c.read_mem(name_ptr, 48).split(b"\0")[0].decode("latin-1") if is_ptr(name_ptr) else "?"
                models = struct.unpack_from(">I", task, 0x44)[0]
                for i in range(8):
                    mdl = c.read_u32(models + 4 * i) if is_ptr(models) else 0
                    if not is_ptr(mdl) or c.read_u32(mdl) != 0x804663C8:
                        break
                    if c.read_u32(mdl + 0xCC) & 0x60 == 0x60:
                        hidden.append(f"{name}[{i}]")
                        continue
                    res = c.read_u32(mdl + 0xE8)
                    if not is_ptr(res) or c.read_u32(res) != 0x4D444C30:
                        continue
                    off = c.read_u32(res + 0x10 + 4 * (10 if c.read_u32(res + 8) >= 10 else 8))
                    grp = res + off
                    shapes = [grp + c.read_u32(grp + 8 + 16 * k + 12)
                              for k in range(1, c.read_u32(grp + 4) + 1)] if off else []
                    gone = [k for k, shp in enumerate(shapes) if c.read_u32(shp + 0x34) & 2]
                    if gone:
                        objects[f"{name}[{i}]"] = gone
            t, n = struct.unpack_from(">I", task, 0x18)[0], n + 1
    return {"potato": c.read_mem(b.local + L_POTATO, 1)[0] if b.local_size > L_POTATO else None,
            "shadow_bit": c.read_mem(root + 0x464, 1)[0] & 0x40 if is_ptr(root) else None,
            "no_draw_models": hidden, "no_draw_objects": objects}
CHOICE_ANYONE_PICKS = 4


def sss_cursor(d: bytes) -> dict | None:
    """ppom.h SssCursor: a player's cursor on an online stage select (x, y in stage select units),
    None when not on one."""
    state, page, turns, x, y = struct.unpack_from(">BBBxhh", d, 0)
    return {"page": page, "turns": turns, "x": x / 64.0, "y": y / 64.0} if state == 1 else None


def read_session(c: HarnessClient, b: Block) -> dict:
    """SESSION (v2/v3): the lobby and the next game's setup, the same on both machines."""
    d = c.read_mem(b.session, b.session_size or 0x110)
    stride = 0x80 if len(d) >= 0x210 else 0x40
    seq, state, mode, game, winner, stage, asl, n = struct.unpack_from(">IBBBBHBB", d, 0)
    asl = asl_word(asl, d[S_ASL_HIGH] if len(d) > S_ASL_HIGH else 0)
    players = []
    for i in range(4):
        o = 0x0C + stride * i
        present, kind, costume = d[o], d[o + 1], d[o + 2]
        pl = {"present": present, "char_kind": kind, "costume": costume,
              "name": from_u16s(d[o + 4:o + 4 + 2 * NAME_LEN]),
              "code": from_u16s(d[o + 0x24:o + 0x24 + 2 * CODE_LEN])}
        if stride == 0x80:
            pl["pv"] = port_values(d[o + 0x40:o + 0x40 + PORT_VALUES_SIZE])
        if len(d) >= 0x220:   # v4: 3-4 player matches
            pl.update(team=d[o + 3], picks_stage=d[o + 0x36], out=d[o + 0x37])
        players.append(pl)
    se = {"seq": seq, "state": state, "mode": mode, "game": game, "last_winner": winner,
          "stage": stage, "asl": asl, "num_players": n, "players": players[:max(n, 0)]}
    if len(d) >= 0x220:
        se.update(gone=list(d[0x20C:0x210]), teams=d[0x210], setup_error=d[0x211],
                  out_count=d[0x212], quit_ports=d[S_QUIT_PORTS], quit_stays=d[S_QUIT_STAYS])
    if len(d) >= S_RULES + RULES_SIZE:   # v6: the match's rules
        se["rules"] = read_rules(d[S_RULES:S_RULES + RULES_SIZE])
    if len(d) >= S_PLAY + 0x40:          # v6: the room's ruleset and set
        se["play"] = read_play(d[S_PLAY:S_PLAY + 0x40])
        # v10, outside a room too: every player picks every game's stage at once (Direct)
        se["anyone_picks"] = d[S_PLAY + 0x36] == 1
    if len(d) >= S_STAGES + 0x40:        # v7: the room's stages
        se["stages"] = read_room_stages(d[S_STAGES:S_STAGES + 0x40])
    if len(d) >= S_EXTRA + 4 * PORT_EXTRA_SIZE:   # v9: the special modes
        se["special"] = read_special(d[S_SPECIAL:S_SPECIAL + SPECIAL_SIZE])
        more = len(d) >= S_MORE + 4 * ROSTER_MORE_SIZE   # v13: rosters past 16
        se["extra"] = [read_port_extra(d[S_EXTRA + i * PORT_EXTRA_SIZE:S_EXTRA + (i + 1) * PORT_EXTRA_SIZE],
                                       d[S_MORE + i * ROSTER_MORE_SIZE:S_MORE + (i + 1) * ROSTER_MORE_SIZE]
                                       if more else b"")
                       for i in range(4)]
    return se


# ---- v9: P+'s special modes (docs/design/special-rules.md) ----
S_SPECIAL, SPECIAL_SIZE = 0x2C0, 0x40
S_EXTRA, PORT_EXTRA_SIZE = 0x300, 0x48
L_OWN_EXTRA = 0x80
# v13 (bug #351): a roster's entries 16-49 (ppom.h RosterMore), SESSION's by port and LOCAL's own.
ROSTER_BASE, ROSTER_MAX = 16, 50
S_MORE, ROSTER_MORE_SIZE = 0x420, 0x88
L_OWN_MORE = 0xF8
# The Special Versus rows in the set rule's order and their values as the server names them.
SPECIAL_ROWS = [("stamina", ("300", "stamina")), ("size", ("mega", "mini")), ("attack", ("element", "regen")),
                ("body", ("metal", "clear")), ("status", ("turbo", "bunny")), ("gravity", ("light", "heavy")),
                ("speed", ("wild", "fast")), ("other", ("meter", "all-star"))]


def read_special(d: bytes) -> dict:
    """SESSION's Special (v9): the rows as the server's `special` object (only those on), the
    stamina type, and the room's MATCH SETUP values and picked HP."""
    rows = {k: vals[d[i] - 1] for i, (k, vals) in enumerate(SPECIAL_ROWS) if d[i] in (1, 2)}
    return {"rows": list(d[0:8]), "special": rows, "stamina_type": d[8], "bans": d[9], "dsr": bool(d[0xA]),
            "strikes": list(d[0xC:0xC + d[0xB]]),
            "room_hp": list(struct.unpack_from(">4H", d, 0x1C)), "alternates": bool(d[0x24]),
            # Brawl's score display and damage gauge (vBrawl, Combo Mode: +0x26 1 on, +0x27 1 OFF)
            "score_display": bool(d[0x26]), "damage_gauge": not d[0x27],
            # the MK stage clause (vBrawl's DAMAGE GAUGE line: +0x28 1 on)
            "mk_clause": bool(d[0x28])}


def read_port_extra(d: bytes, more: bytes = b"") -> dict:
    """PortExtra (v9): a player's picked HP and All-Star roster, entries (character, P+'s colour,
    the CSS's costume, CSS id); with `more` (v13's RosterMore) entries 16-49 too."""
    r = d[8:PORT_EXTRA_SIZE] + more
    n = min(d[2], len(r) // 4)
    return {"hp": struct.unpack_from(">H", d, 0)[0],
            "roster": [tuple(r[4 * i:4 * i + 4]) for i in range(n)]}


def write_own_extra(c: HarnessClient, b: Block, hp: int = 0, roster: list | None = None) -> None:
    """Tests: LOCAL's PortExtra (v9) as the game writes it with the lock-in (the lock-in's seq is
    not bumped). Roster entries (character, colour, costume[, CSS id])."""
    d = bytearray(8 + 4 * ROSTER_MAX)
    struct.pack_into(">H", d, 0, hp)
    for i, e in enumerate(roster or []):
        d[8 + 4 * i:8 + 4 * i + len(e)] = bytes(e)
    d[2] = len(roster or [])
    c.write_mem(b.local + L_OWN_EXTRA, bytes(d[:PORT_EXTRA_SIZE]))
    if b.version >= 13:
        c.write_mem(b.local + L_OWN_MORE, bytes(d[PORT_EXTRA_SIZE:]))


# ---- v6: the match's rules (ppom.h Rules, docs/design/room-rules.md section 3) ----
S_RULES, RULES_SIZE = 0x220, 0x20
S_PLAY = 0x240
S_STAGES = 0x2C0 - 0x40   # v7: RoomStages (ppom.h)


def read_room_stages(r: bytes) -> dict:
    """SESSION's RoomStages (v7): the room's starters and counterpicks as stage id lists (bit k of
    each 32-byte mask is stage id k)."""
    ids = lambda m: [k for k in range(256) if m[k // 8] >> (k % 8) & 1]  # noqa: E731
    return {"starters": ids(r[0:0x20]), "counterpicks": ids(r[0x20:0x40])}


def read_play(p: bytes) -> dict | None:
    """SESSION's RoomPlay (ppom.h): what the room plays and its set; None outside a room."""
    if not p[0]:
        return None
    text = lambda b: b.split(b"\0")[0].decode("ascii", "replace")  # noqa: E731
    out = {"best_of": p[1], "stage_choice": p[2], "custom": bool(p[3]), "code": text(p[4:0xC]),
           "name": text(p[0xC:0x2C])}
    if p[0x2C]:
        out["set"] = {"game": p[0x2D], "score": [p[0x2E], p[0x2F]], "sides": [p[0x30], p[0x31]],
                      "paused": bool(p[0x32] & 1), "can_resume": bool(p[0x32] & 2), "finished": bool(p[0x32] & 4),
                      "side_slots": [p[0x33], p[0x34]], "winner": None if p[0x35] == 0xFF else p[0x35]}
    return out
STYLES = {0: "time", 1: "stock", 2: "coin"}


def read_rules(r: bytes) -> dict | None:
    """SESSION's Rules in the server's field names (server/crates/common/src/rules.rs), or None
    when Dolphin wrote none (`valid` 0: the game plays its built-in set)."""
    if not r[0]:
        return None
    return {"style": STYLES.get(r[1], r[1]), "stocks": r[2], "timeMinutes": r[3],
            "damageRatio": r[4] / 10, "teamAttack": bool(r[5]), "pause": "normal" if r[6] else "hold",
            "itemFrequency": r[7], "itemSwitch": list(r[8:0x10]), "hazards": bool(r[0x10]),
            "autoLCancel": bool(r[0x11]), "inputAssist": bool(r[0x12]),
            # (written only when on / not empty, as the server's JSON)
            **({"stockControl": True} if r[0x13] else {}),
            **({"hazardStages": hs} if (hs := list(r[0x18:0x20].split(b"\0")[0])) else {})}


# ---- v4: 3-4 player matches (docs/nplayer/setup.md) ----
S_GONE, S_TEAMS, S_SETUP_ERROR, S_OUT_COUNT = 0x20C, 0x210, 0x211, 0x212
# The pause screen's quit in a 3-4 player match (game-written, bit per port): who quit, and the
# quits that left one player or team in (that player stays until the game set).
S_QUIT_PORTS, S_QUIT_STAYS = 0x21B, 0x21C
SP_TEAM, SP_PICKS_STAGE, SP_OUT = 0x03, 0x36, 0x37
CFG_TEST_GONE = 1 << 7   # ppom.h Cfg: Debug.testGone* set gone flags; removal in local matches too
DEBUG_TEST_GONE = 0x18 + 4 * 16 + 16 * DEBUG_LOG   # Debug.testGoneFrame, then testGonePorts
TEST_GONE_KO_ONLY = 1 << 12   # ppom.h: Debug.testGonePorts, lose the last stock instead of gone


def write_session(c: HarnessClient, b: Block, *, game: int, stage: int, players: list,
                  teams: bool | int = False, mode: int = 2, last_winner: int = 0xFF, asl: int = 0,
                  state: int = 2, pickers: int = 0) -> None:
    """Tests (Dolphin's GameBridge off): write a SESSION as Dolphin would, with `players` by port:
    None for an empty port, else {"char_kind", "costume", "team" (0-2 / 0xFF)}. Bumps the seq."""
    d = bytearray(c.read_mem(b.session, b.session_size))
    seq = struct.unpack_from(">I", d, 0)[0]
    d[4:] = bytes(len(d) - 4)
    n = max((i + 1 for i, p in enumerate(players) if p), default=0)
    struct.pack_into(">BBBBHBB", d, 4, state, mode, game, last_winner, stage, asl & 0xFF, n)
    if len(d) > S_ASL_HIGH:   # (ppom.h aslWord: the buttons above the byte)
        d[S_ASL_HIGH] = 0 if asl & ASL_SECRET else (asl >> 8) & ASL_HIGH
    for i in range(4):
        o = 0x0C + 0x80 * i
        p = players[i] if i < len(players) else None
        d[o + SP_TEAM] = 0xFF
        d[o + 1] = 0xFF
        if p:
            d[o] = 1
            d[o + 1] = p["char_kind"]
            d[o + 2] = p.get("costume", 0)
            d[o + SP_TEAM] = p.get("team", 0xFF) if teams else 0xFF
            d[o + 4:o + 4 + 2 * NAME_LEN] = u16s(p.get("name", f"P{i + 1}"), NAME_LEN)
        d[o + SP_PICKS_STAGE] = (pickers >> i) & 1
    if len(d) > S_TEAMS:
        d[S_TEAMS] = int(teams)   # True: TEAMS_LEGACY; or a ppom.h TeamsKind
    c.write_mem(b.session + 4, bytes(d[4:]))
    c.write_mem(b.session, struct.pack(">I", seq + 1))


# ---- v5: rooms (docs/rooms-game-interface.md) ----
CMD_ROOM = 0xD0
CMD_RULESETS = 0xD1   # v6: the Ruleset line's list (RulesetList)
ROOM_OPS = {"poll": 0, "create": 1, "join": 2, "leave": 3, "slot": 4, "teams": 5, "public": 6,
            "team": 7, "rules": 8, "set": 9, "ruleset": 10, "best_of": 11, "stages": 12, "sit_out": 13,
            "format": 14}
L_SCREEN, L_ROOM_JOIN, L_ROOM = 0x36, 0x37, 0x38
# The launcher's Direct invite (still v5): counter, the code's letters (4, NUL-padded), its number.
L_DIRECT_JOIN, L_DIRECT_PREFIX, L_DIRECT_NUMBER = 0x39, 0x3A, 0x3E
# The launcher's create (still v5): bumped when Dolphin sent room-create for the launcher.
L_ROOM_CREATE = 0x7E
SCREENS = {"unknown": 0, "menus": 1, "online-css": 2, "room": 3, "online-busy": 4, "match": 5,
           "offline": 6, "other": 7}
S_ROOM_FLAGS, S_ROOM_CODE, S_ROOM_HOST, S_ROOM_STATUS, S_ROOM_MODE = 0x213, 0x214, 0x218, 0x219, 0x21A
SP_ROOM_SLOT, SP_ROOM_TEAM, SP_ROOM_CHAR, SP_ROOM_COSTUME = 0x38, 0x39, 0x3A, 0x3B
SP_ROOM_STOCKS = 0x3D   # (still v8) the stock count a ready player picked (stock control), 0 none
SP_ROOM_WINS = 0x3E     # (still v14) the games the player won in the room: their win stars (bug #196)
SLOT_OPEN, SLOT_TAKEN, SLOT_READY, SLOT_HOST, SLOT_IN_GAME, SLOT_SITTING_OUT = 1, 2, 4, 8, 0x10, 0x20
SLOT_WATCHING = 0x40   # 2026-10-19: watching the room's game from the room CSS
RF_IN, RF_PUBLIC, RF_TEAMS = 1, 2, 4
RF_WATCH = 8           # 2026-10-19: SESSION holds a room game this player watches
RF_TEAM_COLORS = 0x10  # 2026-10-21: with RF_TEAMS, every player in their team's costume
RF_TWOS = 0x20         # 2026-11-02: the room is a 2v2 party (docs/design/2v2.md)
RF_FRIENDS = 0x40      # 2026-11-14: without RF_PUBLIC friends only; with it (2026-12-17) invite only
RF_RANDOM_TEAMS = 0x80  # 2026-11-30: with RF_TEAMS, RANDOM (mm deals the teams; with RF_TEAM_COLORS in their costumes)
RS_SEARCHING = 3       # (SESSION roomStatus) the party searches for a 2v2 match
MODE_TWOS, QUEUE_TWOS = 5, 4   # the 2v2 queue; QUEUE_TWOS = LOCAL directNumber from the launcher
MODE_PAIR = 6   # 2026-11-03: SESSION while a 2v2 party's pair room is the session (docs/design/2v2.md)
# SESSION `teams` (2026-10-21): 0 FFA, 1 a team battle recorded before, 2 P+'s rainbow team battle
# (own costumes, the team glow), 3 its plain one (the teams' costumes)
TEAMS_LEGACY, TEAMS_RAINBOW, TEAMS_COLORS = 1, 2, 3


def room_request(op: str, arg: int = 0, arg2: int = 0, code: str = "") -> bytes:
    """A CMD_ROOM request payload (RoomRequest, 0x18 bytes)."""
    return bytes([ROOM_OPS[op], arg, arg2, 0]) + u16s(code, CODE_LEN) + bytes(2)


def decode_room_status(payload: bytes) -> dict:
    """A CMD_ROOM response payload (RoomStatus)."""
    phase, error, port = payload[0], payload[1], payload[2]
    serial = struct.unpack_from(">I", payload, 4)[0]
    return {"phase": phase, "error": error, "local_port": port, "serial": serial,
            "text": from_u16s(payload[8:8 + 128])}


def read_room(c: HarnessClient, b: Block) -> dict:
    """The room view (v5): SESSION's room bytes and LOCAL's room phase, screen and join counter,
    the launcher's Direct invite (counter and code, "" for none; or Play unranked / Play ranked:
    no code, `direct_queue` 1 / 2) and its create counter."""
    se = c.read_mem(b.session, b.session_size)
    lo = c.read_mem(b.local, b.local_size)
    prefix = lo[L_DIRECT_PREFIX:L_DIRECT_PREFIX + 4].rstrip(b"\0").decode("ascii", "replace")
    number = struct.unpack_from(">H", lo, L_DIRECT_NUMBER)[0]
    direct_code = f"{prefix}#{number}" if prefix and number else ""
    slots = []
    for i in range(4):
        o = 0x0C + 0x80 * i
        slots.append({"bits": se[o + SP_ROOM_SLOT], "team": se[o + SP_ROOM_TEAM],
                      "char": se[o + SP_ROOM_CHAR], "costume": se[o + SP_ROOM_COSTUME],
                      "stocks": se[o + SP_ROOM_STOCKS],
                      "wins": se[o + SP_ROOM_WINS],
                      "name": from_u16s(se[o + 4:o + 4 + 2 * NAME_LEN]),
                      "picks_stage": se[o + SP_PICKS_STAGE]})
    return {"flags": se[S_ROOM_FLAGS], "code": se[S_ROOM_CODE:S_ROOM_CODE + 4].decode("ascii", "replace"),
            "host": se[S_ROOM_HOST], "status": se[S_ROOM_STATUS], "mode": se[S_ROOM_MODE],
            "game": se[6], "session_state": se[4], "session_seq": struct.unpack_from(">I", se, 0)[0],
            "slots": slots, "phase": lo[L_ROOM], "join": lo[L_ROOM_JOIN], "screen": lo[L_SCREEN],
            "local_port": lo[5], "local_state": lo[4],
            "direct_join": lo[L_DIRECT_JOIN], "direct_code": direct_code,
            "direct_queue": number if not prefix else 0, "create": lo[L_ROOM_CREATE]}


def set_test_gone(c: HarnessClient, b: Block, frame: int, ports: int, later_ports: int = 0,
                  later_by: int = 0, ko_only: bool = False) -> None:
    """CFG_TEST_GONE: from game frame `frame` on (g_GameFrame +4), the ports in the bit mask
    `ports` are gone, and `later_by` frames after that also `later_ports`. `ko_only`
    (TEST_GONE_KO_ONLY): they lose their last stock instead, not gone, only while they have 2 or
    more (two ports at once: a double KO). Before the match only: the plugin's data is rolled back
    with it."""
    c.write_mem(b.debug + DEBUG_TEST_GONE,
                struct.pack(">II", frame, (ports & 0xF) | (later_ports & 0xF) << 8 | later_by << 16
                            | (TEST_GONE_KO_ONLY if ko_only else 0)))
    set_cfg_bits(c, CFG_TEST_GONE, True)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--port", type=int, required=True)
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("find")
    sub.add_parser("dump")
    sub.add_parser("log")
    p = sub.add_parser("cfg"); p.add_argument("value")
    p = sub.add_parser("serve")
    p.add_argument("--peer-name", default="Tester")
    p.add_argument("--peer-code", default="TEST#001")
    p.add_argument("--state", type=int, default=4, help="mmState to answer (4 = CONNECTION_SUCCESS)")
    p.add_argument("--error", default="")
    p.add_argument("--timeout", type=float, default=120.0)
    p.add_argument("--once", action="store_true")
    p.add_argument("--codes", default="", help="recent codes for FETCH_CODE_SUGGESTION, newest first")
    a = ap.parse_args()

    c = HarnessClient.connect(a.port, timeout=30)
    b = find_block(c)
    if a.cmd == "find":
        print(f"PPOM v{b.version} at {b.addr:#010x} size {b.size:#x}: mailbox {b.mailbox:#010x}, debug {b.debug:#010x}")
    elif a.cmd == "dump":
        (wr, rd, rc, rs), reqs = read_requests(c, b)
        print(f"block {b.addr:#010x}  reqWrite={wr} reqRead={rd} respCount={rc} respSeen={rs}")
        for seq, cmd, pl in reqs:
            if seq:
                print(f"  req seq={seq}: {describe_request(cmd, pl)}")
        resp = c.read_mem(b.mailbox + MB_RESP, 8 + 0x40)
        rseq, rcmd, rstatus = struct.unpack_from(">IBB", resp, 0)
        if rseq:
            extra = ""
            if rcmd == 0xBE and rstatus == 0:
                extra = f" {decode_code_suggestion(resp[8:])}"
            print(f"  last response seq={rseq} {CMD.get(rcmd, hex(rcmd))} status={rstatus:#x}{extra}")
        d = read_debug(c, b)
        print({k: (hex(v) if k == "cfg" else v) for k, v in d.items() if k != "log"})
        if b.local:
            print("local", read_local(c, b))
        if b.session:
            print("session", read_session(c, b))
    elif a.cmd == "log":
        d = read_debug(c, b)
        n = d["printCount"]
        for k in range(min(n, DEBUG_LOG)):
            lr, msg, win, line, data = d["log"][(n - 1 - k) % DEBUG_LOG]
            if line == -2:
                print(f"#{n - k}: printf  caller={lr:#010x} msg={msg:#010x} win={win}")
            elif line == -3:
                print(f"#{n - k}: create  caller={lr:#010x} msg={msg:#010x} windows={win} font={data}")
            else:
                print(f"#{n - k}: printIndex caller={lr:#010x} msg={msg:#010x} win={win} line={line} msbin={data:#010x}")
    elif a.cmd == "cfg":
        c.write_mem(b.debug + 0x10, struct.pack(">I", int(a.value, 0)))
    elif a.cmd == "serve":
        t0 = time.time()
        answered = 0
        while time.time() - t0 < a.timeout:
            (wr, rd, _rc, _rs), reqs = read_requests(c, b)
            for seq, cmd, pl in sorted(reqs):
                if seq and seq > rd:
                    print(f"request seq={seq}: {describe_request(cmd, pl)}")
                    if cmd == 0xB4:
                        code = from_u16s(pl[4:4 + 2 * CODE_LEN])
                        payload = match_state_payload(a.state, a.peer_name, a.peer_code or code, a.error,
                                                      role=1)
                        write_response(c, b, seq, 0xB3, payload)
                        print(f"  -> GET_MATCH_STATE mmState={a.state} peer={a.peer_name} ({a.peer_code or code})")
                    elif cmd == 0xBE:
                        r = code_suggestion_request(pl)
                        codes = [x for x in a.codes.split(",") if x]
                        found, idx, code = suggest(codes, r["input"], r["index"], r["scroll"])
                        write_response(c, b, seq, 0xBE, code_suggestion_payload(found, code, idx))
                        print(f"  -> FETCH_CODE_SUGGESTION found={found} {code!r} index={idx}")
                    elif cmd == 0xB9:
                        payload = struct.pack(">BB", 1, 0) + u16s("Sarah", NAME_LEN) + u16s("SARA#001", CODE_LEN)
                        write_response(c, b, seq, 0xB9, payload)
                        print("  -> GET_ONLINE_STATUS ok")
                    consume(c, b, seq)
                    answered += 1
            if a.once and answered:
                break
            time.sleep(0.05)
        print(f"answered {answered} request(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())


# SKINS (game-code ppom.h Skins): the player's own skins in the match. The header names it at +0x20
# (offset) / +0x22 (size), words that were reserved: 0 in a plugin from before.
H_SKINS_OFF = 0x20
# The waiting room's CPU (ppom.h Skins.roomCpu / roomCpuKind): 1 + its level, 0 the Sandbag; its
# gmCharacterKind, or random / the player's own.
SK_ROOM_CPU = 0x1C
ROOM_CPU_RANDOM, ROOM_CPU_SAME = 0xFF, 0xFE


def read_skins(c: HarnessClient, b: Block) -> dict | None:
    """{"seq", "panels" [4], "ports" [4] (other players' skins that are on here too: the CSS slot, the marker's),
    "looks" [4] (the skin each port shows here, 0 none),
    "own_slot", "map": [(kind, slot, base_slot, shown online)], "pics_base",
    "pics_want" [4], "pics_have" [4]}, or None when the plugin has no SKINS."""
    off, size = struct.unpack(">HH", c.read_mem(b.addr + H_SKINS_OFF, 4))
    if off < 0x24 or size < 0x244 or off + size > b.size:
        return None
    d = c.read_mem(b.addr + off, 0x244)
    return {"seq": struct.unpack_from(">I", d, 0)[0], "panels": list(d[4:8]), "ports": list(d[8:12]),
            "looks": list(d[12:16]), "own_slot": d[0x15],
            "map": [struct.unpack_from(">BBB?4x", d, 0x20 + 8 * i) for i in range(min(d[0x16], 64))],
            "pics_base": struct.unpack_from(">I", d, 0x220)[0],
            "pics_want": list(struct.unpack_from(">4I", d, 0x224)),
            "pics_have": list(struct.unpack_from(">4I", d, 0x234))}


SKIN_PICS_OWN = 0x80000000


def own_skin_hex(slot: int) -> str:
    """The `$<hex>` part of an own skin's costume path (Fit<Name>$<hex>.pac), by its CSS slot."""
    return f"E001{0xE000 | slot:04X}"
