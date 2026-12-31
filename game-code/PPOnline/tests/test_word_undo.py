"""Wrap, branch, replay and overflow a seven-frame word journal."""
from pathlib import Path
import subprocess
import tempfile

with tempfile.TemporaryDirectory() as tmp:
    src=Path(tmp)/"exercise.cpp"
    src.write_text("""
#include "wii/word_undo.h"
#include <cassert>
#include <array>
#include <random>
#include <cstdio>
using namespace wii;
int main() {
    WordUndo u{};
    using Buffer=std::array<unsigned,256>;
    Buffer mirror{}, gold[8]{}, live{};
    unsigned pool[7*16*18];
    assert(!u.init(nullptr,256,pool,3));
    assert(!u.init(mirror.data(),0,pool,3));
    assert(!u.init(mirror.data(),255,pool,3));
    assert(!u.init(mirror.data(),256,pool,2));
    assert(u.init(mirror.data(),256,pool,3));
    live[0]=1;
    assert(!u.begin(1) && u.begin(0) && !u.begin(0));
    assert(!u.scan(nullptr,16) && !u.scan(live.data(),0));
    assert(!u.scan(live.data(),15) && u.scan(live.data(),16));
    assert(!u.finish() && !u.restore(0) && !u.scan(live.data(),256));
    assert(u.scan(live.data()+16,240) && u.finish() && u.used==3);
    assert(u.restore(0) && !u.used && mirror==gold[0]);
    live[15]=1;
    assert(u.begin(0) && !u.scan(live.data(),256) && u.failed);
    assert(!u.finish() && !u.restore(0) && !u.begin(0));
    mirror={};
    assert(u.init(mirror.data(),256,pool,7*16*18));
    std::mt19937 rng(123);
    unsigned id=0;
    for(unsigned test=0;test<10000;++test) {
        for(unsigned i=0;i<9;++i) {
            live=mirror;
            for(auto& w:live) if(test%11==0 || rng()%4==0) w=rng();
            assert(u.begin(id));
            assert(u.scan(live.data(),32) && u.scan(live.data()+32,224));
            assert(u.finish() && mirror==live && u.used<=u.capacity);
            gold[++id%8]=live;
        }
        assert(!u.restore(id-8) && !u.restore(id));
        id-=1+rng()%7;
        assert(u.restore(id) && mirror==gold[id%8]);
    }
    std::puts("90000 transitions and 10000 randomized reverse branches passed");
}
""")
    exe=src.with_suffix(".exe")
    subprocess.run(["g++","-std=c++17","-O2","-Iinclude",src,"-o",exe],check=True)
    subprocess.run([exe],check=True)
