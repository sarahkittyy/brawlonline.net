"""The input delay of a match (delay_tuner.h): settled once, in the first seconds, so that 99 of 100 frames need no more
played again than the console can do within a refresh."""
from pathlib import Path
import subprocess
import tempfile

with tempfile.TemporaryDirectory() as tmp:
    cpp = Path(tmp) / "check.cpp"
    cpp.write_text(r"""
#include <cassert>
#include <initializer_list>
#include <random>
#include "wii/delay_tuner.h"
using T=wii::DelayTuner;
enum { Field=1013513, Ms=60750 };
static int total(const T& t) { return int(t.now)+t.shift; }
// Frames [from,to): a connection whose inputs are `usual` frames late with no delay at all, and `rare` every `every`.
static void play(T& t,unsigned from,unsigned to,int usual,unsigned every=0,int rare=0,unsigned lateEvery=0) {
    for(unsigned f=from;f<to;++f) {
        const int was=int(t.now),late=every && f%every==0?rare:usual;
        const int by=t.step(f,lateEvery && f%lateEvery==0,late-total(t));
        assert(int(t.now)==was+by && t.now<=t.top && t.now>=1);
        assert(!by || f==T::Settled-1);           // once, and early
    }
}
static T begun(unsigned frames,unsigned fits,bool sure=false) { T t; t.begin(frames,fits,true,sure); return t; }
// A real match on the console: how many of its frames asked for 0, 1, 2.. frames of delay (bench_match.py, levels), mixed
// up. The share of matches like it that settle at each delay, in percent.
static void settled(std::initializer_list<int> level,unsigned guess,unsigned (&share)[8]) {
    std::mt19937 dice(1); std::discrete_distribution<int> next(level.begin(),level.end());
    for(auto& n:share) n=0;
    for(int i=0;i<2000;++i) { T t=begun(guess,1); for(unsigned f=0;f<4000;++f) t.step(f,false,next(dice)-total(t)); ++share[t.now]; }
    for(auto& n:share) n/=20;
}
int main() {
    T t;
    // A player's own number, or no rollback: nothing changes, and the late pictures are counted all the same.
    t.begin(3,1,false); play(t,0,20000,9,0,0,5); assert(t.now==3 && !t.shift && t.lates && !t.ups && !t.downs);
    t.begin(0,1,false); assert(t.now==0);
    // The start: the ping's frames, less those that fit; from two on the other side gives one.
    assert(begun(1,1).now==1 && !begun(1,1).shift && begun(2,1).now==1 && !begun(2,1).shift);
    assert(begun(3,1).now==1 && begun(3,1).shift && begun(6,1).now==4 && begun(3,0).now==2);
    // It ends at what the connection asks for less what fits, from above and from below.
    for(unsigned fits:{0u,1u,2u}) for(int usual:{0,1,2,4,6}) for(unsigned guess:{1u,4u,7u}) {
        t=begun(guess,fits); play(t,0,30000,usual);
        assert(total(t)==(usual-int(fits)<1?1:usual-int(fits)));
        assert(int(t.now)==int(t.start)+int(t.ups)-int(t.downs));
    }
    // Never past the top, however late they are.
    t=begun(3,0); play(t,0,60000,14); assert(t.now==t.top);
    // More than one frame in a hundred counts, fewer don't.
    t=begun(2,1); play(t,0,6000,2,50,5); assert(total(t)==4);
    t=begun(2,1); play(t,0,6000,2,150,5); assert(total(t)==1);
    // One long hole asks for nothing, and neither does whatever comes once the delay is settled.
    t=begun(2,1); for(unsigned f=0;f<4000;++f) t.step(f,false,(f>300 && f<325?9:2)-total(t)); assert(!t.ups);
    t=begun(2,1); play(t,0,600,2); play(t,600,20000,6); assert(!t.ups && !t.downs);
    // Our clock three frames ahead, as a match can begin: no matter of the connection, late pictures or not. Behind: neither.
    t=begun(2,1); for(unsigned f=0;f<4000;++f) { const int off=f<1500?3:0; t.step(f,off && !(f%20),2+off-total(t),off*16+5); } assert(!t.ups);
    t=begun(3,1); for(unsigned f=0;f<4000;++f) t.step(f,false,3-2-total(t),-2*16); assert(!t.downs && !t.ups);
    // Pictures that come late though the costs say they should fit: a frame more.
    t=begun(2,1); play(t,0,2000,2,0,0,50); assert(total(t)==2);
    // The next game against the same players starts from what this one's whole length showed, and stays there, whatever
    // its own first seconds are like. Only what fits can still change it: another fighter, another stage.
    t=begun(2,1); play(t,0,600,2); play(t,600,10000,4); assert(total(t)==1 && t.asks()==4);
    t=begun(t.asks(),1,true); assert(total(t)==3); play(t,0,10000,6); assert(!t.ups && !t.downs && t.asks()==6);
    t=begun(4,1,true); t.fits=0; play(t,0,10000,4); assert(total(t)==4 && t.ups);
    // Four real matches, 80 and 100 ms: the delay before was 4, 5, 4 and 3 at their ends.
    unsigned n[8];
    settled({0,0,147,870,541,5},3,n); assert(n[2]>=95);
    settled({0,0,12,656,1475,243,3,1},4,n); assert(n[3]>=95);
    settled({0,0,92,997,737,14,3},3,n); assert(n[2]>=65 && n[2]+n[3]>=99);      // 0.9 in a hundred: at the edge
    settled({0,0,10,310,538,135,5,1},5,n); assert(n[3]>=80 && n[3]+n[4]>=99);
    // What fits, from the costs: 5.8 ms a frame, 3.5 again, 1.8 a save, 2.8 back leaves time for one; four fighters none.
    t=begun(3,0); for(int i=0;i<400;++i) t.cost(Field,58*Ms/10,35*Ms/10,18*Ms/10,28*Ms/10,7); assert(t.fits==1);
    for(int i=0;i<2000;++i) t.cost(Field,58*Ms/10,35*Ms/10,18*Ms/10,28*Ms/10,7); assert(t.fits==1);
    for(int i=0;i<400;++i) t.cost(Field,11*Ms,8*Ms,3*Ms,4*Ms,1); assert(t.fits==0);
    t=begun(3,1); for(int i=0;i<4000;++i) t.cost(Field,2*Ms,Ms,Ms/4,Ms/4,1); assert(t.fits==1); // no more than may be guessed
    // One frame again may take a twentieth more than a refresh, all together: 17.4 ms do, 17.8 don't. Two need the twentieth
    // free: 15.7 ms do, 16.3 don't.
    t=begun(3,0); for(int i=0;i<400;++i) t.cost(Field,64*Ms/10,42*Ms/10,24*Ms/10,42*Ms/10,7); assert(t.fits==0);
    t=begun(3,0); for(int i=0;i<400;++i) t.cost(Field,64*Ms/10,42*Ms/10,24*Ms/10,37*Ms/10,7); assert(t.fits==1);
    t=begun(3,1); for(int i=0;i<400;++i) t.cost(Field,64*Ms/10,42*Ms/10,24*Ms/10,44*Ms/10,7); assert(t.fits==1);
    for(int i=0;i<400;++i) t.cost(Field,64*Ms/10,42*Ms/10,24*Ms/10,48*Ms/10,7); assert(t.fits==0);
    t=begun(3,2); for(int i=0;i<400;++i) t.cost(Field,51*Ms/10,35*Ms/10,16*Ms/10,20*Ms/10,7); assert(t.fits==2);
    for(int i=0;i<400;++i) t.cost(Field,51*Ms/10,35*Ms/10,16*Ms/10,26*Ms/10,7); assert(t.fits==1);
    // A cost at the edge doesn't go back and forth.
    t=begun(3,1); unsigned changes=0; for(int i=0;i<20000;++i) { const unsigned was=t.fits; t.cost(Field,(62+i/50%2*2)*Ms/10,36*Ms/10,18*Ms/10,29*Ms/10,7); changes+=t.fits!=was; } assert(changes<=1);
}
""")
    exe = cpp.with_suffix(".exe")
    subprocess.run(["g++", "-std=c++17", "-O2", "-Wall", "-Iinclude", cpp, "-o", exe], check=True)
    subprocess.run([exe], check=True)
print("PASS the delay during a match")
