"""The input delay a Wii picks for itself (delay.h): enough that an ordinary correction fits in one refresh."""
from pathlib import Path
import subprocess
import tempfile

with tempfile.TemporaryDirectory() as tmp:
    cpp = Path(tmp) / "check.cpp"
    cpp.write_text(r"""
#include <cassert>
#include <cstdio>
#include <initializer_list>
#include "wii/delay.h"
int main() {
    using D=wii::InputDelay;
    const unsigned field=1013513;
    assert(D::affords(field,0,0,0,0)==0);                       // no match yet
    assert(D::affords(field,field,100,0,0)==0);                 // too slow for any
    assert(D::affords(field,field/2,field/4,field/20,field/20)==1);
    assert(D::affords(field,field/2,0,field/20,0)==0);          // never corrected: a frame again costs as much as a new one
    assert(D::affords(field,field/20,field/50,field/100,0)==3);
    for(int ping=0;ping<=400;++ping) {
        D d{}; d.controlMs=ping; d.measured=true;
        const double way=(ping+1000.0*1001/60000)/(2*1000.0*1001/60000)-0.5; // frames an input is late without delay
        for(unsigned fits=0;fits<=3;++fits) {
            const unsigned n=d.frames(-2,fits);
            assert(n>=d.frames(-2) && n<=9);                    // never less than the PC's Smooth
            assert(n==9 || n+fits>=way);                        // what is left over can be played again in time
            if(fits) assert(n<=d.frames(-2,fits-1));
            if(!fits) assert(n==9 || n>=way+1);                 // too slow to play any again: a frame to spare
            for(int s:{-3,-1,0,1,5,9}) assert(d.frames(s,fits)==d.frames(s)); // a player's own choice stays
            assert(d.lead(-2,true,fits)+1==n && d.lead(-2,false,fits)==n);
        }
        assert(d.frames(-2,D::Unmeasured)>=d.frames(-2,1) && d.frames(-2,D::Unmeasured)<=d.frames(-2,0));
    }
    for(int ping:{20,40,60,80,100,120,150}) { D d{}; d.controlMs=ping; d.measured=true;
        std::printf("ping %3d: PC %u, Wii %u, measured %u %u %u\n",ping,d.frames(-2),d.frames(-2,D::Unmeasured),d.frames(-2,0),d.frames(-2,1),d.frames(-2,2)); }
}
""")
    exe = cpp.with_suffix(".exe")
    subprocess.run(["g++", "-std=c++17", "-O2", "-Iinclude", cpp, "-o", exe], check=True)
    subprocess.run([exe], check=True)
print("PASS the Wii's own delay")
