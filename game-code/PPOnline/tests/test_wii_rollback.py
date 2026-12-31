"""Exercise snapshot/replay ordering and prediction corrections with a deterministic test simulation."""
from pathlib import Path
import subprocess
import tempfile
with tempfile.TemporaryDirectory() as tmp:
    src=Path(tmp)/"exercise.cpp"
    src.write_text("""
#include "wii/rollback.h"
#include "wii/journal.h"
#include <cassert>
#include <cstdio>
#include <random>
#include <cstring>
using namespace wii;
struct State { unsigned value; int frame; };
State game{},truth{};
Journal<4> journal;
Journal<4>::Entry pool[14];
unsigned char bits[1];
unsigned shown;
bool bad;
void apply(State& s,int f,unsigned a,unsigned b) {
    assert(s.frame==f);
    s.value=1664525*s.value+1013904223+(a*31+b);
    ++s.frame;
}
bool capture(void*,int i,int f) { assert(game.frame==f); return journal.begin(i,f); }
bool restore(void*,int i,int f) {
    return !bad && journal.restore(i,f) && game.frame==f;
}
bool simulate(void*,int f,const unsigned char* a,const unsigned char* b,bool replay) {
    assert(journal.before(1,4) && journal.before(0,sizeof(game)));
    apply(game,f,a[2],b[2]);
    shown+=!replay;
    return true;
}
void shared() {
    using Ring=Journal<4,true>;
    Ring ring{};
    Ring::Entry entries[31];
    unsigned char seen[2],mem[64]={},prior[7][64]={};
    assert(ring.init(mem,sizeof mem,entries,31,seen,2));
    std::mt19937 random(42);
    int n=0;
    for(int trial=0;trial<100000;++trial) {
        int batch=7+random()%14;
        while(batch--) {
            int slot=n%7;
            memcpy(prior[slot],mem,64);
            assert(ring.begin(slot,n));
            int count=slot==0?13:random()%4;
            for(int j=0;j<count;j++) {
                unsigned start=(j*5%16)*4;
                assert(ring.before(start,4));
                memset(mem+start,random()&255,4);
                assert(ring.before(start,4));
            }
            assert(ring.frames[slot].count==unsigned(count));
            ++n;
        }
        int back=1+random()%7;
        n-=back;
        assert(ring.restore(n%7,n) && !memcmp(mem,prior[n%7],64));
    }
    assert(ring.init(mem,sizeof mem,entries,31,seen,2));
    assert(ring.begin(0,0) && ring.before(0,64));
    assert(ring.begin(1,1) && ring.before(0,60) && ring.used==31);
    assert(!ring.before(60,4) && ring.failed && !ring.restore(0,0));
    puts("PASS 100000 shared ring burst, wrap and rewind scenarios, bounded overflow");
}
int main() {
    shared();
    auto bytes=reinterpret_cast<unsigned char*>(&game);
    assert(!journal.init(bytes,sizeof(game),pool,14,bits,0));
    assert(journal.init(bytes,sizeof(game),pool,7,bits,1));
    assert(!journal.before(0,1) && !journal.begin(1,0));
    assert(journal.begin(0,0) && !journal.before(1,~0u));
    assert(!journal.before(0,sizeof(game)) && journal.failed && !journal.restore(0,0));
    assert(journal.init(bytes,sizeof(game),pool,14,bits,1));
    assert(journal.begin(0,0) && journal.before(0,4));
    pool[0].block=~0u;
    assert(!journal.restore(0,0) && journal.failed);
    assert(journal.init(bytes,sizeof(game),pool,14,bits,1));
    Rollback r{};
    Simulation sim{nullptr,capture,restore,simulate};
    assert(!r.begin({}) && r.begin(sim));
    std::mt19937 gen(42);
    unsigned char a[64]={},b[7][64]={},hint[64]={};
    for(int base=0;base<700000;base+=7) {
        for(int i=0;i<7;++i) {
            a[2]=gen(); b[i][2]=gen();
            hint[2]=(gen()%2)?b[i][2]:gen();
            r.remote.suggest(base+i,base+i,hint);
            apply(truth,base+i,a[2],b[i][2]);
            assert(r.advance(a));
        }
        assert(!r.advance(a) && !r.fault);
        assert(!r.accept(base+1,b[1]));
        for(int i=0;i<7;++i) assert(r.accept(base+i,b[i]));
        assert(game.value==truth.value && game.frame==truth.frame);
        assert(shown==unsigned(base+7));
    }
    assert(r.maxDepth==7 && r.stalls==100000);
    printf("PASS 700000 fixture frames, %u corrections, %u replayed, depth %u",r.corrections,r.replayed,r.maxDepth);
    assert(!journal.restore(0,0));
    assert(journal.init(bytes,sizeof(game),pool,14,bits,1));
    bad=true;
    game={};
    assert(r.begin(sim) && r.advance(a));
    b[0][2]=1;
    assert(!r.accept(0,b[0]) && r.fault && !r.advance(a));
}
""")
    exe=src.with_suffix(".exe")
    subprocess.run(["g++","-std=c++17","-O2","-Iinclude",src,"source/wii/rollback.cpp",
                    "source/wii/prediction.cpp","-o",exe],check=True)
    subprocess.run([exe],check=True)
