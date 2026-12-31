"""Compare the Wii wire format with the pinned Dolphin implementation."""
from pathlib import Path
import subprocess
import tempfile

src=Path("../../dolphin/Source/Core/Core/Rollback/InputSuggest.cpp").read_text(encoding="utf8")
def function(signature):
    start=src.index(signature)
    return src[start:src.index("\n}",start)+2]
session=Path("../../core/include/BrawlOnline/Rollback/GameplaySession.h").read_text(encoding="utf8")
peer=Path("../../core/include/BrawlOnline/Rollback/PeerData.h").read_text(encoding="utf8")
pong=peer[peer.index("constexpr double MAX_RTT_MS"):peer.index("};",peer.index("class PongFilter"))+2]
profiles=session[session.index("constexpr int DEFAULT_INPUT_DELAY"):session.index("static_assert(ProfileInputDelay")]
with tempfile.TemporaryDirectory() as tmp:
    cpp=Path(tmp)/"check.cpp"
    cpp.write_text("""
#include <cstring>
#include <algorithm>
#include <optional>
#include "wii/delay.h"
#include "wii/substage.h"
namespace desktop {
using u32=unsigned;
""" + profiles + pong + """
}
#include <cassert>
#include <random>
#include "wii/inputs.h"
#include "wii/udp.h"
#include "wii/early.h"
using u8=unsigned char;
using u32=unsigned;
using s32=int;
constexpr u8 DATAGRAM='S', VERSION=1;
constexpr unsigned HEADER_SIZE=10;
""" + function("void Encode(s32 frame, u32 seq, const u8* input, std::size_t") + "\n" +
        function("bool Decode(const u8* data, std::size_t size, std::size_t input_bytes") + """
static wii::Transport net{};
static u8 pad[64], wire[74];
static int frame;
static unsigned seq,count;
static void check(int f,unsigned s,const u8* p) {
    assert(f==frame && s==seq && !memcmp(p,pad,64));
    ++count;
}
int main() {
    u8 table[0x98]={0,5,255}, init[21]={};
    init[19]=5;
    auto f=table+0x80;
    memcpy(f,"STEX",4);
    f[0x16]=1;
    f[0x17]=2;
    for(unsigned i=0;i<65536;i++){
        f[0x15]=i>>8;
        f[0x16]=i&255;
        table[2]=0xff;
        init[20]=9;
        bool random=!(i&0x2800) && (i&255) && (i&255)!=255;
        assert(wii::pinSubstage(table,init,i,true)==random);
        assert(init[20]==(random?((i>>8)%2):9));
        assert(table[2]==(random?init[20]:255));
    }
    f[0x15]=0; f[0x16]=1;
    for(unsigned range=1;range<256;++range){
        f[0x17]=range;
        unsigned seed=range*65537u+12345678u;
        assert(wii::pinSubstage(table,init,seed,true));
        assert(init[20]==(seed>>8)%range);
    }
    f[0x17]=2; table[2]=1;
    assert(wii::pinSubstage(table,init,0,false) && init[20]==1);
    assert(wii::pinSubstage(table,init,0,true) && init[20]==0);
    table[2]=255;
    assert(wii::pinSubstage(table,init,256,false) && init[20]==1);
    for(int j:{0,1,128,129,130,131,151}) {
        u8 saved=table[j]; table[j]=saved?0:1;
        assert(!wii::pinSubstage(table,init,0,true) && init[20]==1 && table[2]==1);
        table[j]=saved;
    }
    std::mt19937 rng(77);
    desktop::PongFilter reference;
    wii::InputDelay filtered{};
    double mean=-1;
    unsigned long long wall=0xfffffff0ull;
    for(int i=0;i<100000;++i) {
        wall+=i%4==0?49:i%4==1?50:rng()%500;
        unsigned ms=i%17==0?5001:rng()%1000;
        assert(filtered.pong(ms,unsigned(wall))==(ms<=desktop::MAX_RTT_MS));
        if(ms<=desktop::MAX_RTT_MS) {
            auto good=reference.Add(ms,double(wall));
            if(good) mean=mean<0?*good:mean*0.8+*good*0.2;
        }
        assert(filtered.held==reference.Held());
        assert(filtered.measured==(mean>=0));
        if(filtered.measured) assert(filtered.controlMs==mean);
    }
    wii::InputDelay timing{};
    double expected=-1;
    for(int n=-1;n<10000;++n) {
        if(n>=0) {
            unsigned ms=n<1000?n:rng()%500;
            if(n<1000) { timing={}; expected=-1; }
            timing.observe(ms);
            expected=expected<0?ms:0.8*expected+0.2*ms;
        }
        for(int setting=-3;setting<=9;++setting) {
            unsigned frames=desktop::DelayFramesFromSetting(setting).value_or(
                desktop::ProfileInputDelay(desktop::DelayLevel(setting),desktop::GameRoundTrip(expected)));
            assert(timing.lead(setting,false)==frames);
            unsigned lead=frames?frames-1:0;
            assert(timing.lead(setting,true)==lead);
            wii::EarlyPass window{};
            wii::Link::Pad sample{},out{};
            sample.data[63]=1;
            unsigned now=rng(),frame=0,first=120+lead;
            window.arm(first,now,frames);
            assert(window.capture(now+30,30,sample,frame) && frame==first);
            sample.data[2]=4;
            assert(window.capture(now+60,30,sample,frame) && frame==first+1);
            assert(window.take(first,out) && out.data[2]==0);
            window.arm(first+1,now+30,frames);
            assert(window.take(first+1,out) && out.data[2]==4);
        }
    }
    wii::InputLink link{};
    net.set(wii::Playing);
    assert(!link.send(net,0,pad));
    link.peerAccepts=true;
    link.hint=check;
    for(int i=0;i<100000;++i) {
        frame=rng()&0x7fffffff;
        link.sequence=seq=rng();
        for(auto& b:pad) b=rng();
        Encode(frame,seq,pad,64,wire);
        assert(link.receive(wire,74));
        assert(link.send(net,frame,pad));
        auto* p=net.tx.front();
        int f; unsigned s; const u8* in;
        assert(p && Decode(p->bytes,p->size,64,&f,&s,&in));
        assert(f==frame && s==seq && !memcmp(in,pad,64));
        net.tx.pop();
    }
    for(unsigned n=0;n<74;++n) assert(!link.receive(wire,n));
    assert(!link.receive(wire,75));
    wire[1]=2; assert(!link.receive(wire,74));
    wire[1]=1; wire[5]=255; assert(!link.receive(wire,74));
    assert(count==100000 && link.sent==count && link.received==count);
    link.clearGone=true;
    memset(pad+57,1,3);
    assert(link.send(net,frame,pad));
    for(int i=67;i<=69;++i) assert(net.tx.front()->bytes[i]==0);
    assert(link.send(net,frame,pad) && link.send(net,frame,pad));
    assert(!link.send(net,frame,pad) && net.send(pad,64));
    // The pad thread has its own slot, independent of the full game queue.
    wii::InputLink passes{};
    passes.peerAccepts=true;
    assert(passes.send(net,123,pad,true));
    assert(!passes.send(net,124,pad,true));
    assert(net.hintReady==1 && passes.sent==1);
    Encode(123,0,pad,64,wire);
    assert(!memcmp(net.hintBytes,wire,74));
    struct IO {
        int writes=0;
        bool bindPort(unsigned) {return false;}
        void closePort() {}
        unsigned clock() {return 0;}
        int read(wii::Endpoint&,unsigned char*,unsigned) {return 0;}
        int write(wii::Endpoint,const unsigned char* d,unsigned n) {
            if(++writes==5) assert(n==74 && !memcmp(d,wire,74));
            return n;
        }
    } io;
    // One pass sends up to four queued packets; the pad's own copy follows once the queue is empty.
    assert(net.step(io) && net.hintReady==1 && io.writes==4);
    assert(net.step(io) && net.hintReady==0 && io.writes==5);
    assert(passes.send(net,124,pad,true) && net.step(io) && io.writes==6);
    wii::Link receiver{};
    assert(receiver.begin(79,0));
    receiver.peer=11;
    receiver.syncs=4;
    receiver.submitted=receiver.acked=receiver.next=receiver.received=4;
    wii::EarlyPass early{};
    wii::Link::Pad sample{},booked{};
    sample.data[63]=1;
    sample.data[58]=77;
    for(unsigned f=4;f<10004;++f) {
        unsigned t=rng(),accepted=0;
        unsigned field=1013513;
        early.arm(f,t);
        assert(!early.capture(t,field,sample,accepted));
        assert(!early.capture(t+field+1,field,sample,accepted));
        sample.data[48]=rng();
        assert(early.capture(t+1+rng()%field,field,sample,accepted));
        assert(accepted==f && !early.capture(t+1,field,sample,accepted));
        assert(early.take(f,booked) && !early.take(f,booked));
        assert(booked.data[58]==0 && booked.data[48]==sample.data[48]);
        assert(net.queueEarly(79,f,booked.data));
        assert(!net.queueEarly(79,f+1,booked.data));
        assert(net.earlyBytes[2]==79 && net.earlyBytes[3]==0);
        assert(!memcmp(net.earlyBytes+18,booked.data,64));
        assert(receiver.submit(f,sample));
        assert(receiver.accept(net.earlyBytes,82,net));
        assert(receiver.accept(net.earlyBytes,82,net));
        wii::Link::Pad local{},remote{};
        assert(receiver.consume(f,local,remote));
        receiver.acked=receiver.next;
        assert(!memcmp(remote.data,booked.data,64));
        assert(net.step(io) && !net.earlyReady);
        early.arm(f,t);
        assert(!early.take(f,booked) && !early.capture(t+1,field,sample,accepted));
    }
    for(unsigned f=3;f<20003;f+=2) {
        unsigned t=rng(),accepted=0;
        const unsigned field=1013513;
        early.arm(f,t);
        sample.data[48]=1;
        assert(!early.capture(t+field+1,field,sample,accepted));
        assert(early.capture(t+field,field,sample,accepted) && accepted==f);
        sample.data[48]=2;
        assert(early.capture(t+2*field,field,sample,accepted) && accepted==f+1);
        assert(!early.capture(t+2*field,field,sample,accepted));
        assert(early.take(f,booked) && booked.data[48]==1);
        early.arm(f+1,t+field);
        assert(!early.capture(t+field+1,field,sample,accepted));
        assert(early.take(f+1,booked) && booked.data[48]==2);
        assert(!early.take(f+1,booked));
    }
    unsigned frameUnsigned=0;
    early.arm(12,0);
    sample.data[56]=255;
    assert(!early.capture(1,30,sample,frameUnsigned));
    sample.data[56]=0;
    sample.data[63]=0;
    assert(!early.capture(1,30,sample,frameUnsigned));
    net.set(wii::Closed);
    assert(!passes.send(net,125,pad,true));
    for(int delay=0;delay<=8;++delay) {
        int t=42+1+(delay>0?delay-1:0);
        for(int dt=-1;dt<=33335;++dt) {
            int k=dt<=0?0:(dt+16666)/16667;
            for(int last=t-2;last<=t+1;++last) {
                int expected=k>0 && k<=2 && last+1==t+k-1 ? last+1 : -1;
                assert(wii::earlyTarget(42,last,delay,dt,16667)==expected);
            }
        }
    }
}
""")
    exe=cpp.with_suffix(".exe")
    subprocess.run(["g++","-std=c++17","-O2","-Iinclude",cpp,"source/wii/inputs.cpp",
                    "source/wii/udp.cpp","source/wii/link.cpp","-o",exe],check=True)
    subprocess.run([exe],check=True)
    print("PASS 100000 filtered pongs and 130013 settings and RTT cases vs upstream profiles, both delay paths and two fields")
    print("PASS 100000 Dolphin wire round trips, 10000 early commits, 10000 two-field carry tests, queue reserve, malformed inputs and early timing boundaries")
