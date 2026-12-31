"""The input delay a Wii takes from the ping (delay.h): the PC's, and for a match that waits for every input all of the way."""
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
    for(int ping=0;ping<=400;++ping) {
        D d{}; d.controlMs=ping; d.measured=true;
        const double way=(ping+1000.0*1001/60000)/(2*1000.0*1001/60000)-0.5; // frames an input is late without delay
        assert(d.asked()>=1 && (d.asked()==9 || d.asked()>=way) && d.asked()<way+2);
        const unsigned n=d.frames(-2,true);
        assert(n>=d.frames(-2) && n<=9 && (n==9 || n>=way+1));  // a frame to spare
        for(int s:{-3,-1,0,1,5,9}) assert(d.frames(s,true)==d.frames(s)); // a player's own choice stays
        assert(d.lead(-2,true,true)+1==n && d.lead(-2,false,true)==n);
    }
    assert(D{}.asked()==3 && D{}.frames(-2,true)==2);           // no answer yet
}
""")
    exe = cpp.with_suffix(".exe")
    subprocess.run(["g++", "-std=c++17", "-O2", "-Iinclude", cpp, "-o", exe], check=True)
    subprocess.run([exe], check=True)
print("PASS the Wii's own delay")
