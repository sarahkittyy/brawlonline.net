"""The input delay during a match (delay_tuner.h): one more where pictures keep coming late, one less where it is calm."""
from pathlib import Path
import subprocess
import tempfile

with tempfile.TemporaryDirectory() as tmp:
    cpp = Path(tmp) / "check.cpp"
    cpp.write_text(r"""
#include <cassert>
#include "wii/delay_tuner.h"
using T=wii::DelayTuner;
// Frames [from,to): a late picture every `every` frames (0: none), `hand` inputs in hand. The sum of the changes.
static int play(T& t,unsigned from,unsigned to,unsigned every,int hand) {
    int sum=0;
    for(unsigned f=from;f<to;++f) { const unsigned was=t.now; const int by=t.step(f,every && f%every==0,hand);
        assert(by>=-1 && by<=1 && int(t.now)==int(was)+by && t.now>=t.low && t.now<=t.high); sum+=by; }
    return sum;
}
int main() {
    T t;
    t.begin(3,2,false);                                                 // a player's own number, or no rollback
    assert(play(t,0,20000,5,0)==0 && play(t,20000,40000,0,9)==0 && t.now==3 && t.lates);
    t.begin(3,2,true); assert(play(t,0,1000,0,0)==0);                   // even, nothing to spare: as it is
    t.begin(3,2,true); assert(play(t,0,1000,400,2)==0);                 // a late one now and then
    t.begin(3,2,true); assert(play(t,0,100,5,0)==0);                    // the countdown
    t.begin(3,2,true); assert(play(t,120,150,1,0)==0);                  // one hole of half a second
    t.begin(3,2,true); assert(play(t,120,2000,60,0)==2 && t.now==5);    // again and again: two at most
    t.begin(2,2,true); assert(play(t,120,9000,0,9)==0);                 // never below the PC's own
    t.begin(4,2,true); assert(play(t,120,9000,0,9)==-2 && t.now==2);    // calm: back to it, one at a time
    t.begin(4,2,true); assert(play(t,120,9000,0,1)==0);                 // calm, but only just in time
    // One given back too early comes again, and then it takes longer before the next try.
    t.begin(4,2,true); assert(play(t,120,1500,0,3)==-1); const unsigned calm=t.calm;
    assert(play(t,1500,2400,60,0)>=1 && t.calm>=2*calm);
    t.begin(7,3,true); assert(t.high==7); t.begin(5,3,true); assert(t.high==6); t.begin(2,3,true); assert(t.low==2 && t.high==4);
}
""")
    exe = cpp.with_suffix(".exe")
    subprocess.run(["g++", "-std=c++17", "-O2", "-Wall", "-Iinclude", cpp, "-o", exe], check=True)
    subprocess.run([exe], check=True)
print("PASS the delay during a match")
