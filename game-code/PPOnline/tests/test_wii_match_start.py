"""Exercise the actual player setup branch on the two frame-one events from Wii.

The first event happens before stage construction. A diagnostic plugin used
to ignore the failed attempt while WII_PLAYER tore down the connection.
The CPU timebase, IOS and network are outside this focused regression test.
"""
from pathlib import Path
import os
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
source = (root / "source/wii/staging.cpp").read_text(encoding="utf8")
start = source.index("    if(desktop && mm && room.barrier.countdown)")
end = source.index("#ifdef WII_PREDICT_TEST", start)
body = source[start:end].replace("*(volatile unsigned*)0x901812b4", "persistentFrame")
program = r"""
#include <cassert>
#include <cstring>
#define WII_PLAYER 1
#define OSReport(...) ((void)0)
struct { bool needsClose; } menu;
struct {
    struct { bool countdown, mismatch; } barrier;
    struct { bool host; } match;
    bool haveInit;
    unsigned char init[32];
} room;
unsigned attempts, persistentFrame, last;
bool failed;
enum Result { Ok, Mismatch, NoReply } result;

void inspectSetup(const unsigned char*, const unsigned char*, unsigned p = 0) {
    ++attempts;
    if (p <= 1) return;
    room.barrier.countdown = result == Ok;
    room.barrier.mismatch = result == Mismatch;
}
void step(unsigned game, unsigned persistent) {
    unsigned char data[64] = {}, rules[16] = {};
    unsigned char *mm = data;
    bool desktop = true;
    persistentFrame = persistent;
""" + body + r"""
}
void begin(bool host, Result expected) {
    room = {};
    room.match.host = host;
    result = expected;
    last = ~0u;
    attempts = 0;
    failed = menu.needsClose = false;
}
int main() {
    for (int host = 0; host <= 1; ++host) {
        for (int expected = Ok; expected <= NoReply; ++expected) {
            for (int which = 0; which < 4; ++which) {
                begin(host, Result(expected));
                if (which != 0) {
                    if (which == 2) step(1, 0);
                    step(1, 1);
                    if (which == 3) { step(2, 2); step(3, 3); step(0, 70); }
                    assert(!failed && !menu.needsClose && attempts == 0);
                }
                step(1, 71);
                assert(attempts == 1);
                assert(failed == (expected != Ok));
                assert(menu.needsClose == failed);
                if (expected == Ok) {
                    step(1, 72);
                    step(2, 73);
                    assert(attempts == 1 && room.barrier.countdown);
                }
            }
        }
    }
}
"""
with tempfile.TemporaryDirectory() as tmp:
    f = Path(tmp) / "match_start.cpp"
    f.write_text(program, encoding="utf8")
    exe = f.with_suffix(".exe")
    subprocess.run([os.environ.get("CXX", "g++"), "-std=c++17", "-O2", f, "-o", exe], check=True)
    subprocess.run([exe], check=True)
print("24 player setup cases passed for both seats, early frames, matching setups, mismatches and timeouts")
