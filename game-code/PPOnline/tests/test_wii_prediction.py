"""Run the same stream against the native predictor and the desktop's real InputBuffer."""
from pathlib import Path
import tempfile
import subprocess

g=Path("../../dolphin/Source/Core/Core/Brawlback/include/gekkonet/GekkoLib")
with tempfile.TemporaryDirectory() as tmp:
    d=Path(tmp)
    log=d/"Common/Logging/Log.h"
    log.parent.mkdir(parents=True)
    log.write_text("#define WARN_LOG_FMT(...)\n")
    src=d/"compare.cpp"
    src.write_text("""
#include <cassert>
#include <cstring>
#include <random>
#include <cstdio>
#include "input.h"
#include "wii/prediction.h"
unsigned judge(const u8* prev,const u8* hint,const u8* real) {
    return prev[2]==real[2] && hint[2]!=real[2]?3:0;
}
int main() {
    std::mt19937 rng(500);
    int corrections=0;
    for(int run=0;run<100;++run) {
        Gekko::InputBuffer peer;
        peer.Init(0,7,64);
        wii::Prediction w;
        auto cost=run%2?judge:nullptr;
        gekko_set_suggestion_judge(cost);
        w.reset(cost);
        u8 pad[64]={};
        assert(!w.predict(2) && w.confirm(1,pad)==-2);
        for(int f=0;f<10000;++f) {
            for(unsigned n=0;n<3;++n) {
                int t=f+int(rng()%10)-1;
                unsigned seq=f*3+(rng()%3);
                pad[2]=rng()%5;
                peer.AddSuggestion(t,seq,pad);
                w.suggest(t,seq,pad);
            }
            for(int p=f;p<f+6;++p) {
                auto ref=peer.GetInput(p,true);
                auto ours=w.predict(p);
                assert(ref->frame==p && ours && !memcmp(ref->input.get(),ours,64));
            }
            pad[2]=rng()%5;
            peer.AddInput(f,pad);
            int fix=w.confirm(f,pad);
            assert(fix==peer.GetIncorrectPredictionFrame());
            corrections+=fix>=0;
            assert(!memcmp(w.predict(f),pad,64));
            peer.ClearIncorrectFrames(f);
        }
    }
    assert(corrections>0);
    printf("PASS 1000000 confirmations, 6000000 predicted pads, %d corrections vs GekkoNet",corrections);
}
""")
    exe=d/"compare.exe"
    subprocess.run(["g++","-std=c++17","-O2","-DGEKKONET_STATIC","-Iinclude","-I"+str(d),
                    "-I"+str(g/"include"),"-I"+str(g/"include/private"),src,g/"src/input.cpp",
                    "source/wii/prediction.cpp","-o",exe],check=True)
    subprocess.run([exe],check=True)
