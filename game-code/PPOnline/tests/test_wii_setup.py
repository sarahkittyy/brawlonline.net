"""Compare with the exact MatchSeeds function in the upstream checkout."""
from pathlib import Path
import subprocess,tempfile
core=Path("../../core/src/Rollback/GameplaySession.cpp").read_text(encoding="utf8")
peer=Path("../../core/src/Rollback/PeerData.cpp").read_text(encoding="utf8")
pad=peer.index("void SanitizePad(")
start=core.index("std::array<u32, 3> MatchSeeds(")
with tempfile.TemporaryDirectory() as tmp:
    src=Path(tmp)/"reference.cpp"
    src.write_text("""
#include <array>
#include <cstring>
#include <bit>
#include <cmath>
#include "wii/link.h"
using u8=unsigned char;
using u32=unsigned;
"""+peer[pad:peer.index("\n}",pad)+2]+"""
#include <random>
#include <cassert>
#include "wii/task_order.h"
struct Scheduler {
    unsigned ids[3]={1,2,3};
    bool head(unsigned l,unsigned& n) { n=l==0?1:0; return true; }
    bool next(unsigned,unsigned n,unsigned,unsigned& after) { after=n<3?n+1:0;return true; }
    bool matches(unsigned n,const char* p,unsigned len) { return len==1 && *p==(n==2?'B':'A'); }
    void setHead(unsigned l,unsigned n) {assert(!l && n==2);}
    void setLinks(unsigned l,unsigned n,unsigned prev,unsigned next) {
        assert(!l && (n==2?(!prev && next==1):n==1?(prev==2 && next==3):(prev==1 && !next)));
    }
};
using u32=unsigned;
"""+core[start:core.index("\n}",start)+2]+"""
int main() {
    wii::TaskOrder order;
    Scheduler scheduler;
    wii::StartData host{};
    host.count=3;
    for(char name: {'B','A','A'}) { host.names[host.used++]=1; host.names[host.used++]=name; }
    for(int i=0;i<71;++i) host.names[host.used++]=char(255);
    assert(order.plan(scheduler,host) && order.changed==1);
    order.commit(scheduler);
    host.names[5]='B';
    assert(!order.plan(scheduler,host));
    host.names[5]='A';
    --host.used;
    assert(!order.plan(scheduler,host));
    for(unsigned i=0;i<32;++i) for(unsigned v=0;v<256;++v) {
        unsigned char local[32]={},host[32]={};
        host[i]=v;
        bool valid=!v || (i==20 && v<16);
        assert(wii::mergeVariant(local,host)==valid);
        for(unsigned j=0;j<32;++j) assert(local[j]==(valid?host[j]:0));
    }
    std::mt19937 pads(20261212);
    for(unsigned i=0;i<100000;++i) {
        wii::Link::Pad local;
        for(auto& x:local.data) x=pads();
        if(i%2) { local.data[60]=local.data[61]=local.data[62]=0; local.data[63]=i%8; }
        local.data[56]=i;
        auto reference=local;
        SanitizePad(reference.data);
        wii::Link::sanitize(local);
        assert(!std::memcmp(local.data,reference.data,64));
    }
    std::mt19937 prng(42);
    for(unsigned i=0;i<10000;i++) {
        unsigned s=i==0?0:i==1?~0u:prng(), n=i<3?0:prng(), out[3];
        wii::matchSeeds(s,n,out);
        auto pc=MatchSeeds(s,n);
        for(int j=0;j<3;j++) assert(out[j]==pc[j]);
    }
    wii::Barrier h={},j={},bad={};
    assert(!h.enter(0,0,true));
    assert(h.enter(42,1,true) && j.enter(42,1,false) && bad.enter(42,2,false));
    assert(!bad.observe(h.local,false,0,20,true) && bad.mismatch);
    assert(!h.observe(j.local,true,0,20,true) && !h.countdown);
    j.local.applied=true;
    assert(!j.observe(h.local,false,0xfffffffbu,20,false) && !j.countdown);
    assert(!j.observe(h.local,false,5,20,false) && j.countdown);
    assert(!h.observe(j.local,true,5,20,false) && h.countdown);
    j.local.atStart=h.local.atStart=true;
    assert(!h.observe(j.local,true,10,20,false) && !h.local.go);
    assert(!h.observe(j.local,true,11,20,true) && h.local.go);
    assert(!j.observe(h.local,false,12,20,false));
    assert(j.observe(h.local,false,21,20,true));
    assert(h.observe(j.local,true,21,20,true));
}
""")
    exe=src.with_suffix(".exe")
    subprocess.run(["g++","-std=c++20","-O2","-Iinclude",src,"source/wii/setup.cpp","-o",exe],check=True)
    subprocess.run([exe],check=True)
print("PASS 100000 pad comparisons, 8192 variant cases, 10000 upstream MatchSeeds vectors, mismatch, apply, readiness, wrap and RTT")
