"""The input delay during a match (delay_tuner.h): what the inputs' lateness asks for, less the frames that can be played
again within a refresh."""
from pathlib import Path
import subprocess
import tempfile

with tempfile.TemporaryDirectory() as tmp:
    cpp = Path(tmp) / "check.cpp"
    cpp.write_text(r"""
#include <cassert>
#include <initializer_list>
#include "wii/delay_tuner.h"
using T=wii::DelayTuner;
enum { Field=1013513, Ms=60750 };
static int total(const T& t) { return int(t.now)+t.shift; }
// Frames [from,to): a connection whose inputs are `usual` frames late with no delay at all, and `rare` every `every`.
static void play(T& t,unsigned from,unsigned to,int usual,unsigned every=0,int rare=0,unsigned lateEvery=0) {
    for(unsigned f=from;f<to;++f) {
        const int was=int(t.now),late=every && f%every==0?rare:usual;
        const int by=t.step(f,lateEvery && f%lateEvery==0,late-total(t));
        assert(int(t.now)==was+by && by>=-1 && by<=1 && t.now<=t.top && t.now>=1);
    }
}
static T begun(unsigned frames,unsigned fits) { T t; t.begin(frames,fits,true); return t; }
int main() {
    T t;
    // A player's own number, or no rollback: nothing changes, and the late pictures are counted all the same.
    t.begin(3,1,false); play(t,0,20000,9,0,0,5); assert(t.now==3 && !t.shift && t.lates && !t.ups && !t.downs);
    t.begin(0,1,false); assert(t.now==0);
    // The start: the ping's frames, less those that fit; from two on the other side gives one.
    assert(begun(1,1).now==1 && !begun(1,1).shift && begun(2,1).now==1 && !begun(2,1).shift);
    assert(begun(3,1).now==1 && begun(3,1).shift && begun(6,1).now==4 && begun(3,0).now==2);
    // It ends at what the connection asks for less what fits, from above and from below, and stays there.
    for(unsigned fits:{0u,1u,2u}) for(int usual:{0,1,2,4,6}) for(unsigned guess:{1u,4u,7u}) {
        t=begun(guess,fits); play(t,0,30000,usual);
        const int want=usual-int(fits)<1?1:usual-int(fits);
        assert(total(t)==want);
        const unsigned ups=t.ups,downs=t.downs; play(t,30000,60000,usual); assert(t.ups==ups && t.downs==downs);
    }
    // Never past the top, however late they are.
    t=begun(3,0); play(t,0,60000,14); assert(t.now==t.top);
    // One long hole, and one now and then, ask for nothing.
    t=begun(2,1); for(unsigned f=0;f<4000;++f) t.step(f,false,(f>600 && f<640?9:2)-total(t)); assert(!t.ups);
    t=begun(2,1); play(t,0,20000,2,1300,6); assert(!t.ups);
    // Our clock three frames ahead, as a match can begin: no matter of the connection, late pictures or not. Behind: neither.
    t=begun(2,1); for(unsigned f=0;f<4000;++f) { const int off=f<1500?3:0; t.step(f,off && !(f%100),2+off-total(t),off*16+5); } assert(!t.ups);
    t=begun(4,1); for(unsigned f=0;f<4000;++f) t.step(f,false,4-2-total(t),-2*16); assert(!t.downs && !t.ups);
    // Again and again they do: enough for the rare ones too.
    t=begun(2,1); play(t,0,6000,2,200,5); assert(total(t)==4);
    // Pictures that come late though the costs say they should fit: a frame more.
    t=begun(2,1); play(t,0,2000,2,0,0,100); assert(t.ups && total(t)>1);
    // One given back too early comes again, and the next try takes longer.
    t=begun(5,1); play(t,0,3000,2); assert(t.downs); const unsigned calm=t.calm;
    play(t,3000,9000,6); assert(t.ups && t.calm>calm);
    // What fits, from the costs: 5.8 ms a frame, 3.5 again, 1.8 a save, 2.8 back leaves time for one; four fighters none.
    t=begun(3,0); for(int i=0;i<400;++i) t.cost(Field,58*Ms/10,35*Ms/10,18*Ms/10,28*Ms/10,7); assert(t.fits==1);
    for(int i=0;i<2000;++i) t.cost(Field,58*Ms/10,35*Ms/10,18*Ms/10,28*Ms/10,7); assert(t.fits==1);
    for(int i=0;i<400;++i) t.cost(Field,11*Ms,8*Ms,3*Ms,4*Ms,1); assert(t.fits==0);
    t=begun(3,1); for(int i=0;i<4000;++i) t.cost(Field,2*Ms,Ms,Ms/4,Ms/4,1); assert(t.fits==1); // no more than may be guessed
    // A cost at the edge doesn't go back and forth.
    t=begun(3,1); unsigned changes=0; for(int i=0;i<20000;++i) { const unsigned was=t.fits; t.cost(Field,(62+i/50%2*2)*Ms/10,36*Ms/10,18*Ms/10,29*Ms/10,7); changes+=t.fits!=was; } assert(changes<=1);
}
""")
    exe = cpp.with_suffix(".exe")
    subprocess.run(["g++", "-std=c++17", "-O2", "-Wall", "-Iinclude", cpp, "-o", exe], check=True)
    subprocess.run([exe], check=True)
print("PASS the delay during a match")
