"""Differential test against Sarahkittyy's P+ Code Menu reader."""
from pathlib import Path
import subprocess
import tempfile

core=Path("../../core/src/Rollback/GameplaySession.cpp").read_text(encoding="utf8")
peer=Path("../../core/src/Rollback/PeerData.cpp").read_text(encoding="utf8")
with tempfile.TemporaryDirectory() as tmp:
    source=Path(tmp)/"compare.cpp"
    source.write_text("""
#include <algorithm>
#include <cassert>
#include <cctype>
#include <cstring>
#include <random>
#include <string>
#include <vector>
#include "wii/menu_key.h"
using u8=unsigned char;
using u32=unsigned;
struct Guest {
    u8 m[65536]={};
    const u8* Ptr(u32 p,u32 n) const {
        p-=0x804e0000;
        return p<=65536 && n<=65536-p ? m+p : nullptr;
    }
};
namespace PeerData {
constexpr unsigned MAX_PORTS=4;
"""+peer[peer.index("std::vector<u8> DamageGaugeSetupKey("):peer.index("\n}",peer.index("std::vector<u8> DamageGaugeSetupKey("))+2]+"""
constexpr unsigned LOCAL_CODE_MENU_KEY_VALUE=0x42480000;
"""+peer[peer.index("bool CodeMenuLineIsLocal("):peer.index("ReplayCodeMenuLine ClassifyReplayCodeMenuLine(")]+"""
}
"""+core[core.index("constexpr u32 CODE_MENU ="):core.index("constexpr u32 SLOT_COLOUR_LINES")]+"""
int main() {
    std::mt19937 r(33);
    for(unsigned flags=0;flags<256;++flags) {
        for(unsigned gauge=0;gauge<256;++gauge) {
            u8 key[133];
            for(auto& x:key) x=r();
            key[3]=flags; key[11]=0; key[112]=gauge;
            auto expected=PeerData::DamageGaugeSetupKey({key,key+133});
            wii::MenuKey::normalizeSingles(key);
            assert(std::equal(expected.begin(),expected.end(),key));
        }
    }
    Guest g;
    unsigned char out[1024];
    for(unsigned pass=0;pass<4096;pass++) {
        memset(g.m,0,sizeof g.m);
        g.m[4]=128; g.m[5]=78; g.m[7]=64;
        const char* names[]={"Volume Ratio: %d","Autoskip Results Screen: %d",
            "Main Character Select: %d","No percent","Speed: %f","%d"};
        for(int j=0;j<64;++j) {
            auto p=g.m+84+80*j;
            p[1]=80;p[2]=r()%3;p[6]=32;
            p[24]=128;p[25]=78;
            for(int k=8;k<20;k++) p[k]=r();
            strcpy((char*)p+32,names[r()%6]);
        }
        for(unsigned k=0;k<pass%64;k++) g.m[r()%5204]=r();
        std::vector<u8> expected;
        AppendCodeMenuValues(g,expected);
        int n=wii::MenuKey::read(g.m,out,sizeof out);
        assert(n==int(expected.size()) && std::equal(expected.begin(),expected.end(),out));
        if(n) assert(wii::MenuKey::read(g.m,out,n-1)==-1);
    }
}
""")
    exe=source.with_suffix(".exe")
    subprocess.run(["g++","-std=c++20","-O2","-Iinclude",source,"-o",exe],check=True)
    subprocess.run([exe],check=True)
print("PASS 4096 generated Code Menu layouts against upstream reader")
