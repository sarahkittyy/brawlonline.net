"""Exercise the bounded journal with online deltas, errors and forks."""
from pathlib import Path
import subprocess
import tempfile

with tempfile.TemporaryDirectory() as tmp:
    src=Path(tmp)/"sparse.cpp"
    src.write_text(r"""
#include "wii/sparse_undo.h"
#include "wii/sparse_layout.h"
#include <cassert>
#include <cstdio>
#include <random>
#include <vector>
using Undo=wii::SparseUndo;
using Image=std::vector<unsigned>;
constexpr unsigned P=Undo::Page;
int main() {
    std::mt19937 rng(31337);
    Image pool(736*256,0), live(48*P,0), prev[8], warm=live;
    Image bits(P,0);
    auto blank=Undo::tag(bits.data());
    for(unsigned k=0;k<P*32;++k) {
        bits[k/32]=1u<<(k%32);
        assert(Undo::tag(bits.data())!=blank);
        bits[k/32]=0;
    }
    Undo u{};
    assert(!u.start(live.data()) && !u.capture(live.data()));
    assert(!u.warm(nullptr,P,pool.data(),pool.size()));
    assert(!u.warm(live.data(),P-1,pool.data(),pool.size()));
    assert(!u.warm(live.data(),P,pool.data(),8));
    for(unsigned p=0;p<12;++p) warm[p*P]=5;
    assert(u.warm(warm.data(),live.size(),pool.data(),pool.size()));
    assert(u.start(live.data()) && u.hot==12 && !u.start(live.data()));
    for(unsigned round=0;round<256;++round) {
        Image actual=live;
        actual[rng()%actual.size()]^=rng();
        assert(u.checkpoint(actual.data()));
        for(unsigned repeat=0;repeat<2;++repeat) {
            Image guess=actual;
            guess[rng()%(12*P)]^=rng();
            guess[(12+rng()%36)*P+rng()%P]^=rng();
            assert(u.cancelEndpoint(guess.data()) && guess==actual);
        }
    }
    assert(u.warm(warm.data(),live.size(),pool.data(),pool.size()));
    assert(u.start(live.data()));
    unsigned id=0;
    prev[0]=live;
    for(unsigned round=0;round<160;++round) {
        for(unsigned tick=0;tick<11;++tick) {
            for(unsigned i=0;i<12*P;++i) {
                unsigned mode=(tick+round)%5;
                if(mode==0) live[i]^=rng();
                if(mode==1) live[i]^=i%9;
                if(mode==2) live[i]^=i%3?0:0x1000000;
                if(mode==3) live[i]^=i%2?0x80000000:0x13;
            }
            for(unsigned k=0;k<4;++k) {
                unsigned offset=(12+rng()%36)*P;
                for(unsigned j=0;j<51;++j)
                    live[offset+rng()%P]^=rng()>>(8*(k%4));
            }
            assert(u.capture(live.data()));
            prev[++id%8]=live;
        }
        assert(!u.restore(live.data(),id-8));
        assert(!u.restore(live.data(),id));
        live[0]^=1;
        assert(!u.restore(live.data(),id-1));
        live[0]^=1;
        id-=1+rng()%7;
        assert(u.restore(live.data(),id));
        assert(live==prev[id%8]);
    }
    // A correction arrives one tick beyond the last committed image.
    // Verify every target, then continue on the corrected branch.
    for(unsigned round=0;round<350;++round) {
        for(unsigned i=0;i<7;++i) {
            live[rng()%(12*P)]^=rng();
            live[12*P+rng()%(36*P)]^=rng();
            assert(u.capture(live.data()));
            prev[++id%8]=live;
        }
        for(unsigned j=0;j<12*P;++j) live[j]^=rng();
        for(unsigned j=0;j<4;++j) live[12*P+rng()%(36*P)]^=rng();
        assert(!u.restorePending(live.data(),id-7));
        assert(!u.restorePending(live.data(),id+1));
        id-=round%7;
        assert(u.restorePending(live.data(),id));
        assert(!u.failed && u.next==id && live==prev[id%8]);
    }
    std::puts("350 pending corrections with continued capture passed");
    // Both a fully hot and a fully cold image can be stationary.
    for(unsigned kind=0;kind<2;++kind) {
        warm=live;
        if(kind) for(unsigned p=0;p<48;++p) warm[p*P]^=1;
        assert(u.warm(warm.data(),live.size(),pool.data(),pool.size()));
        assert(u.start(live.data()) && u.hot==kind*48);
        for(unsigned i=0;i<8;++i) assert(u.capture(live.data()));
        assert(u.restore(live.data(),1) && live==prev[id%8]);
    }
    // Split pages, nonmonotonic backing addresses and guard words.
    using Layout=wii::SparseLayout;
    Layout layout;
    constexpr unsigned L=Layout::Page;
    for(unsigned cut=1;cut<=L;++cut) {
        Image buf(5*L,0xfeedface);
        Layout::Span spans[]={{buf.data()+3*L,cut},{buf.data()+1,2*L-cut},
                              {buf.data()+2*L+1,L-1},{buf.data()+4*L,1}};
        auto* space=pool.data();
        unsigned left=0;
        assert(!layout.build(spans,4,3*L,space,left));
        space=pool.data(); left=pool.size();
        assert(layout.build(spans,4,3*L,space,left));
        Undo mapped{};
        mapped.mapped=layout.pages;
        layout.transfer(false);
        assert(mapped.warm(buf.data(),3*L,space,left));
        spans[0].data[0]^=1;
        layout.transfer(false);
        assert(mapped.start(buf.data()));
        Image start=buf;
        for(unsigned t=0;t<7;++t) {
            for(auto& s:spans) {
                s.data[0]^=rng();
                s.data[s.words-1]^=rng();
            }
            layout.transfer(false);
            assert(mapped.capture(buf.data()));
        }
        assert(mapped.restore(buf.data(),0));
        layout.transfer(true);
        assert(buf==start);
    }
    std::puts("256 split layouts with seven-frame rewind and guards passed");
    // Too little space for even a single dense log. Never allow a
    // partial journal to roll back.
    assert(u.warm(warm.data(),live.size(),pool.data(),Undo::Buckets*P+48+live.size()+4));
    assert(u.start(live.data()));
    for(auto& v:live) v=rng();
    assert(!u.capture(live.data()) && u.failed);
    assert(!u.start(live.data()) && !u.restore(live.data(),0));

#ifdef WII_SPARSE_AUDIT
    // Both bank orientations at the switch, then seven-frame restore
    // after repeated wraps. Guard both ends of the arena.
    for(unsigned empty:{0u,1u}) {
        constexpr unsigned N=80,Hot=24;
        unsigned words=N+(Undo::Buckets*2+Hot)*P+8192;
        Image arena(words+2,0xdeadbeef),buf(N*P),mark=buf,saved[8];
        for(unsigned j=0;j<Hot;++j) mark[j*P]=1;
        assert(u.warm(mark.data(),buf.size(),arena.data()+1,words));
        assert(u.start(buf.data()) && u.fresh && u.capacity==32768);
        saved[0]=buf;
        for(unsigned i=1;i<=64;++i) {
            if(i>empty) for(unsigned j=0;j<Hot*P;++j) buf[j]=rng();
            buf[(Hot+i%32)*P]^=i;
            assert(u.capture(buf.data()));
            saved[i%8]=buf;
            if(i==empty+1) assert(u.fresh);
            if(i==empty+2) {
                assert(!u.fresh && u.capacity==32768+Undo::Buckets*P*4);
                assert(u.restore(buf.data(),0) && buf==saved[0]);
                for(unsigned k=1;k<=i;++k) assert(u.capture(saved[k].data()));
            }
        }
        assert(u.restore(buf.data(),57) && buf==saved[57%8]);
        assert(arena.front()==0xdeadbeef && arena.back()==0xdeadbeef);
    }
    for(unsigned firstBurst:{10u,11u}) {
        constexpr unsigned N=100,Hot=56;
        unsigned words=N+(Undo::Buckets*2+Hot)*P+32768;
        Image arena(words+2,0xdecafbad),buf(N*P),mark=buf,saved[8];
        for(unsigned j=0;j<Hot;++j) mark[j*P]=1;
        assert(u.warm(mark.data(),buf.size(),arena.data()+1,words));
        assert(u.start(buf.data()) && u.fresh && u.capacity==131072);
        bool expanded=false;
        for(unsigned i=1;i<=48;++i) {
            for(unsigned j=0;j<(i<=firstBurst?3000u:6000u);++j) buf[j]=rng();
            bool dual=u.fresh;
            bool wrapped=u.head>0 && u.head<u.used;
            assert(u.capture(buf.data()));
            saved[i%8]=buf;
            if(dual && !u.fresh) {
                assert(i>firstBurst && wrapped);
                expanded=true;
                assert(u.restore(buf.data(),i-7) && buf==saved[(i-7)%8]);
                for(unsigned k=i-6;k<=i;++k) assert(u.capture(saved[k%8].data()));
                buf=saved[i%8];
            }
        }
        assert(expanded && u.restore(buf.data(),41) && buf==saved[41%8]);
        assert(arena.front()==0xdecafbad && arena.back()==0xdecafbad);
    }
    // Force both parity widths repeatedly with the same object and arena.
    // Verify the entire image after many physical and logical wraps.
    for(unsigned hot:{0u,216u,215u,320u,200u,216u}) {
        Image buf(2700*P),first=buf,ref[8];
        for(unsigned p=0;p<hot;++p) first[p*P]=1;
        assert(u.warm(first.data(),buf.size(),pool.data(),pool.size()));
        assert(u.start(buf.data()));
        assert(u.active==(hot<216?unsigned(Undo::Wide):unsigned(Undo::Buckets)));
        ref[0]=buf;
        for(unsigned t=1;t<=64;++t) {
            for(unsigned i=0;i<hot*P;i+=8) buf[i]^=rng();
            for(unsigned j=0;j<9;++j) buf[(400+rng()%2299)*P+t]^=rng();
            assert(u.capture(buf.data()));
            ref[t%8]=buf;
        }
        assert(!u.restore(buf.data(),56));
        assert(u.restore(buf.data(),57) && buf==ref[57%8]);
        buf.back()^=1;
        assert(u.restorePending(buf.data(),57) && buf==ref[57%8]);
    }
#endif
#ifdef WII_CORRECTION_TEST
    // Allocate a formerly dormant effect in every part of the expanded
    // layout. A correction must return each slot to its original bytes.
    {
        constexpr unsigned n=wii::SparseLayout::MaxPages*256;
        Image arena(n,0), initial(n,0);
        Undo endpoint{};
        assert(endpoint.warm(arena.data(),n,pool.data(),pool.size()));
        for(unsigned i=0;i<160;++i) arena[i*P]=i+1;
        assert(endpoint.start(arena.data()) && endpoint.fresh);
        initial=arena;
        for(unsigned i=0;i<32;++i) {
            arena[(160+i)*P]=21;
            arena[n-1-i*P]=33;
            arena[2*1024*1024/4+i*P]=42;
            arena[i*P]=0;
            assert(endpoint.cancelEndpoint(arena.data()) && arena==initial);
        }
    }
#endif
    // Find two independent pages that map to the same stripes.
    // Ambiguous recovery must invalidate the capture.
    unsigned keys=1;
    for(unsigned i=0;i<Undo::Banks;++i) keys*=Undo::Width;
    Image seen(keys,0);
    unsigned a=0,b=0;
    for(unsigned i=1;i<40000;++i) {
        unsigned key=0;
        for(unsigned j=0;j<Undo::Banks;++j) key=key*Undo::Width+(Undo::bucket(i,j)%Undo::Width);
        if(seen[key]) {a=seen[key]; b=i; break;}
        seen[key]=i;
    }
    assert(a && b);
#ifdef WII_SPARSE_AUDIT
    assert(b==32769);
#endif
    live.assign((b+1)*P,0);
    assert(u.warm(live.data(),live.size(),pool.data(),live.size()/P+Undo::Buckets*P+8192));
    assert(u.start(live.data()));
    live[a*P]=1; live[b*P]=2;
    assert(!u.capture(live.data()) && u.failed && !u.restore(live.data(),0));
    live[a*P]=0; live[b*P]=0;
    assert(u.warm(live.data(),live.size(),pool.data(),live.size()/P+Undo::Buckets*P+8192));
    assert(u.start(live.data()));
    live[a*P]=1; live[b*P]=2;
    assert(!u.restorePending(live.data(),0) && u.failed);
    std::puts("1760 captures, 160 forks, stationary rings, overflow and ambiguous parity passed");
}
""")
    exe=src.with_suffix(".exe")
    for flags in ([],["-DBO_SPARSE_SMALL"],["-DWII_SPARSE_AUDIT"],["-DWII_SPARSE_AUDIT","-DWII_CORRECTION_TEST"]):
        subprocess.run(["g++","-std=c++17","-O2","-Wall","-Wextra","-Iinclude",*flags,src,"-o",exe],check=True)
        subprocess.run([exe],check=True)
