"""Two pads are alike on the Wii (rb_same.cpp) exactly when they are on the PC (core InputEquivalence.cpp).

A frame the PC plays again and the Wii does not, or the other way round, is no desync: both rules only skip
what changes nothing. A rule that is wrong is one, so there is one rule, checked here against the PC's own code.
"""
from pathlib import Path
import os
import re
import subprocess
import tempfile

os.chdir(Path(__file__).resolve().parent.parent)
root=Path("../..")
pc=root/"core/src/Rollback/InputEquivalence.cpp"
wii=Path("source/wii/rb_same.cpp")

# The code each knows, by address and CRC. The PC's list of tested mods is not the Wii's: it plays Project+ only.
def numbers(path):
    text=re.sub(r"//.*","",path.read_text(encoding="utf8"))
    return {int(n,16) for n in re.findall(r"\b0x([0-9a-fA-F]{5,8})u?\b",text)}
assert numbers(pc)-{0x805a0000,0x80500000}<=numbers(wii)|{0x03fffffc,0x02000000},numbers(pc)-numbers(wii)

def test():
    with tempfile.TemporaryDirectory() as tmp:
        d=Path(tmp)
        for name,text in {
            "Common/Hash.h":"#pragma once\n#include <cstdint>\n#include <cstddef>\nnamespace Common { inline uint32_t ComputeCRC32(const uint8_t*,size_t) { return 0; } }\n",
            "BrawlOnline/Rollback/GameplayRollback.h":"""#pragma once
#include <array>
#include <optional>
#include <string_view>
#include <utility>
#include "Common/CommonTypes.h"
namespace Gprb {
namespace Addr { constexpr u32 PAD_STRIDE=0x40,PAD_ERROR_OFF=0x38,PAD_TYPE_OFF=0x3F,PAD_CONFIG=0x805B7480; constexpr u8 PAD_ACTION_SHIELD=3; }
using PadSlots=std::array<u8,256>;
struct Guest { const u8* Ptr(u32,u32) const { return nullptr; } std::optional<u32> U32(u32) const { return {}; } };
}
""",
            "compare.cpp":r"""
#include <cstdio>
#include <cstring>
#include <map>
#include <random>
#include "BrawlOnline/Rollback/InputEquivalence.h"
#include "Common/FloatUtils.h"
#include "wii/rb_same.h"
namespace wii { namespace rb { namespace { double rootEstimate(double v) { return Common::ApproximateReciprocalSquareRoot(v); } } } }
#define WII_ROLLBACK_MODULE
#include "source/wii/rb_same.cpp"
int main() {
    std::mt19937 rng(7);
    long pairs=0,alike=0;
    unsigned char actions[48];
    for(auto& a:actions) a=rng()%2?3:rng()%8;
    for(int known=0;known<8;++known) {
        Gprb::InputEquivalence::Reader r{bool(known&1),bool(known&2),bool(known&4)};
        for(int p=0;p<4;++p) r.actions[p]={actions[12*p],actions[12*p+1]};
        const wii::rb::PadReader w={bool(known&1),bool(known&2),bool(known&4),actions};
        auto check=[&](const u8* a,const u8* b,int port) {
            Gprb::PadSlots p{},q{};
            memcpy(&p[port*64],a,64); memcpy(&q[port*64],b,64);
            const bool x=Gprb::InputEquivalence::Same(r,p,q),y=w.same(a,b,port);
            ++pairs; alike+=x;
            if(x!=y) { printf("port %d: PC %d, Wii %d:",port,x,y); for(int i=0;i<64;++i) if(a[i]!=b[i]) printf(" +%x %02x/%02x",i,a[i],b[i]); puts(""); exit(1); }
        };
        // Every position of the main stick, against the first that the game takes for the same and against its neighbours.
        std::map<int,int> first;
        for(int i=0;i<65536;++i) { u8 a[64]={}; a[0x30]=i>>8; a[0x31]=i; first.emplace(wii::rb::mainStick(a),i); }
        for(int i=0;i<65536;++i) {
            u8 a[64]={},b[64]={};
            a[0x30]=i>>8; a[0x31]=i;
            const int c=first[wii::rb::mainStick(a)];
            b[0x30]=c>>8; b[0x31]=c; check(a,b,0);
            for(int k=0;k<4;++k) { b[0x30]=a[0x30]+int(rng()%5)-2; b[0x31]=a[0x31]+int(rng()%5)-2; check(a,b,0); }
        }
        for(int i=0;i<65536;++i) for(int k=0;k<4;++k) { // the C-stick and its neighbours
            u8 a[64]={},b[64]={};
            a[0x32]=i>>8; a[0x33]=i; b[0x32]=a[0x32]+int(rng()%5)-2; b[0x33]=a[0x33]+int(rng()%5)-2; check(a,b,1);
        }
        for(int i=0;i<65536;++i) for(int t=0;t<2;++t) for(int p=0;p<4;++p) { // L and R, each pair of depths
            u8 a[64]={},b[64]={};
            a[0x34+t]=i>>8; b[0x34+t]=i; check(a,b,p);
        }
        for(int i=0;i<500000;++i) { // all of it at once, and now and then a button, an error or the controller's kind
            u8 a[64]={},b[64];
            for(int k=0x30;k<0x36;++k) a[k]=rng()%3?0:rng();
            memcpy(b,a,64);
            for(int k=0;k<3;++k) b[0x30+rng()%6]+=int(rng()%7)-3;
            if(!(rng()%20)) { const int o=rng()%64; b[o]^=1; if(rng()&1) a[o]^=1; }
            check(a,b,rng()%4);
        }
    }
    if(alike<1000000 || pairs-alike<1000000) return 2;
    printf("PASS %ld pairs, %ld of them alike, as on the PC\n",pairs,alike);
}
"""}.items():
            (d/name).parent.mkdir(parents=True,exist_ok=True)
            (d/name).write_text(text)
        exe=d/"compare.exe"
        subprocess.run(["g++","-std=c++20","-O2","-DWII_HOST_TEST","-I"+str(d),"-Iinclude","-I.",
                        "-I"+str(root/"core/include"),"-I"+str(root/"dolphin/Source/Core"),
                        d/"compare.cpp",pc,root/"dolphin/Source/Core/Common/FloatUtils.cpp","-o",exe],check=True)
        subprocess.run([exe],check=True)

if __name__=="__main__":
    test()
