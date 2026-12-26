// Input suggestions: include/wii/suggest.h. A port of the PC's InputSuggest.cpp (0.2.64) rules: the same
// datagram, the same "meaningful" lines (P+'s input map), the same judge, the frame of a look from its time.
#include "wii/suggest.h"
#include "wii/udp.h"
#include <gf/gf_file_io_handle.h>
#include <memory.h>

extern "C" wii::suggest::Stats boSuggest={};

namespace wii { namespace suggest {
namespace {
using U=unsigned; using Byte=unsigned char;
inline U irqOff() { return ((U(*)())0x801dcf10)(); }                    // OSDisableInterrupts
inline void irqOn(U e) { ((void(*)(U))0x801dcf38)(e); }                 // OSRestoreInterrupts
inline U now() { U t; asm volatile("mftb %0":"=r"(t)); return t; }
inline U word(U a) { return *(const volatile U*)a; }

// Brawl's SDK (RSBE01 rev 2), checked word by word before use: SIInterruptHandler calls the polling
// handlers (RDSTHandler, 4 slots) after it copied each channel's poll into InputBuffer; PADRead's
// MakeStatus clamps the sticks and triggers with Origin. SIRegisterPollingHandler is not in the game:
// its body (a free slot, then SIEnablePollingInterrupt(TRUE)) is done here; SIUnregisterPollingHandler is.
constexpr U RdstHandler=0x804de4f0, InputBuffer=0x804de4b0, Origin=0x804f6760, SamplingRate=0x805a0790;
constexpr U SiEnablePolling=0x801e667c, SiUnregister=0x801e66f4, SiSetSamplingRate=0x801e74c8;
constexpr U Known[][2]={{SiUnregister,0x9421fff0},{0x801e6720,0x3884e4f0},{SiEnablePolling,0x9421fff0},{0x801e66b0,0x9404e4e0},
    {0x801e62b8,0x3b7be330},{0x801e64a4,0x3afb0180},{0x801e6624,0x3a3b01c0},{0x8021659c,0x3fe0804f},{0x802165a0,0x3bff6760},
    {SiSetSamplingRate,0x9421ffe0},{0x801e74fc,0x93adc370}};
constexpr U FieldTicks=1013513;          // 60.75 MHz at 60000/1001 Hz
constexpr U FastPoll=2;                  // ms: Melee Unlocked's EARLY_POLL_MS

// ---- the PC's lines (InputSuggest.cpp ZonesOf). The main stick capped to 100 and a line at l crossed
// when the capped value reaches it: x*100/sqrt(r2) >= l, here as x*x*10000 >= l*l*r2, without a root.
const Byte XLines[]={28,30,32,34,37,47,59,61,68,71,73,78,83,92};
const Byte YUp[]={28,30,54,59,62,68,71};
const Byte YDown[]={28,37,54,59,61,64,65,66,68,69,71,73,78};
int zone(int v,int r2,const Byte* up,U nUp,const Byte* down,U nDown) {
    const int a=v<0?-v:v; const Byte* l=v<0?down:up; const U n=v<0?nDown:nUp;
    int k=0;
    for(U i=0;i<n;++i) k+=a*a*10000>=int(l[i])*l[i]*r2;
    return v<0?-k:k;
}
struct Zones { signed char x,y,c,cx,cy,cax,cay,l,r; };
Zones zonesOf(const Byte* pad) {
    Zones z={};
    const int x=(signed char)pad[0x30],y=(signed char)pad[0x31];
    int r2=x*x+y*y; if(r2<10000) r2=10000;
    z.x=zone(x,r2,XLines,14,XLines,14); z.y=zone(y,r2,YUp,7,YDown,13);
    const int cx=(signed char)pad[0x32],cy=(signed char)pad[0x33],c2=cx*cx+cy*cy;
    if(c2>2500) {                         // an attack: cx*100/|c|*0.32 against the first lines (28)
        z.c=1;
        if(cx*cx*1024>=784*c2) z.cx=cx>0?1:-1;
        if(cy*cy*1024>=784*c2) z.cy=cy>0?1:-1;
    }
    z.cax=cx>=51?1:cx<=-51?-1:0;
    z.cay=cy>=51?1:cy<=-51?-1:0;
    z.l=pad[0x34]>=45; z.r=pad[0x35]>=45;
    return z;
}
U buttons(const Byte* p) { return ((p[2]&0x1F)<<8)|(p[3]&0x7F); }
bool meaningful(const Byte* a,const Byte* b) {
    if(buttons(a)!=buttons(b)) return true;
    const Zones p=zonesOf(a),q=zonesOf(b);
    for(U i=0;i<sizeof p;++i) if((&p.x)[i]!=(&q.x)[i]) return true;
    return false;
}

// ---- the SI's looks: the polling handler (interrupt) writes, the network worker reads ----
struct Raw { U at,w0,w1,seq; };
enum { Ring=16 };
Raw ring[Ring];
volatile U written;                      // samples written (the newest is ring[(written-1)%Ring])
volatile int pollChan=-1;                // the controller's SI channel while polled, else -1
U taken;                                 // worker: samples handled
void onPoll(short,void*) {
    const int c=pollChan;
    if(c<0) return;
    const U w=written;
    Raw& r=ring[w%Ring];
    r.seq=~0u;                           // being written
    r.w0=word(InputBuffer+8*U(c)); r.w1=word(InputBuffer+8*U(c)+4); r.at=now();
    r.seq=w;
    written=w+1;
    ++boSuggest.polls;
}

// ---- the sender (InputSuggest.cpp Sender, OnReport, NoteLocalInput); under irqOff ----
struct Sender {
    Transport* net;
    bool armed,peers,useSi,polled;
    Byte light;                          // P+'s light presses on this channel: 0x40 L, 0x20 R
    int chan,lastFrame,suggFrame,firstLive;
    U lastAt,seq;
    Byte last[64],known[64];
} x={nullptr,false,false,false,false,0,-1,-1,-1};
// The game's read of a raw poll (PADRead mode 3, MakeStatus's clamps; P+'s light presses), on top of the
// newest real input (`tmpl`: the bytes a poll does not carry, START too: P+'s hold to pause takes it).
bool decode(U w0,U w1,const Byte* tmpl,Byte* out) {
    if(w0&0x80000000u) return false;                        // ERRSTAT: no controller answered
    const auto org=(const volatile signed char*)(Origin+12*U(x.chan));
    memcpy(out,tmpl,64);
    U b=((w0>>16)&0xF7F)|((tmpl[2]&0x10)<<8);
    const U raw[6]={w0>>8,w0,w1>>24,w1>>16,w1>>8,w1};
    for(U i=0;i<6;++i) {
        const int o=org[2+i];
        if(i<4) {
            int s=int(raw[i]&255)-128;
            if(o>0 && s<o-128) s=o-128;
            else if(o<0 && s>o+127) s=o+127;
            out[0x30+i]=Byte(s-o);
        } else {
            const U u=raw[i]&255,g=U(o)&255;
            out[0x30+i]=Byte((u<g?g:u)-g);
            if(out[0x30+i]>=45) b|=x.light&(i==4?0x40:0x20);
        }
    }
    out[2]=out[6]=Byte(b>>8); out[3]=out[7]=Byte(b);
    return true;
}
bool sameInput(const Byte* a,const Byte* b) {
    for(U i=0;i<64;++i) if(a[i]!=b[i] && (i<0x39 || i>=0x3c)) return false;
    return true;
}
// A look at `at` that makes `in`: InputSuggest.cpp OnReport with the P+ format's rule (cross).
void report(const Byte* in,U at) {
    if(!x.armed || x.lastFrame<0 || !x.peers) return;
    ++boSuggest.reports;
    const int after=int(at-x.lastAt);
    if(after<=0) return;                                     // the read of a frame GekkoNet has took it
    const int k=1+(after-1)/int(FieldTicks);
    if(k>2) { ++boSuggest.tooLate; return; }
    const int frame=x.lastFrame+k;
    if(sameInput(in,x.known) || frame<x.firstLive) return;   // the countdown's inputs are neutral
    if(!meaningful(x.known,in)) { ++boSuggest.heldBack; return; }
    ++boSuggest.crossings;
    Byte d[74]={'S',1};
    for(U i=0;i<4;++i) { d[2+i]=Byte(U(frame)>>(8*i)); d[6+i]=Byte(x.seq>>(8*i)); }
    memcpy(d+10,in,64); d[10+0x39]=d[10+0x3a]=d[10+0x3b]=0;
    if(!x.net || !x.net->queueHint(d)) { ++boSuggest.busy; return; }  // the last one still going: the next look tries again
    ++x.seq;
    memcpy(x.known,d+10,64);
    x.suggFrame=frame;
    ++boSuggest.sent;
}
}

bool enabled() { return !boSuggest.off; }
void readSwitch() {
    gfFileIOHandle file;
    file.read("plugins/bo-nosg.bin",Heaps::MenuInstance,0);
    if(void* p=file.getBuffer()) { boSuggest.off=1; free(p); }
    file.release();
}
unsigned worseCost(const Byte* previous,const Byte* suggested,const Byte* real) {
    const U pw=buttons(previous)^buttons(real),sw=buttons(suggested)^buttons(real);
    if(sw&~pw) return 3;
    if(sw!=pw) return 0;
    const Zones p=zonesOf(previous),s=zonesOf(suggested),r=zonesOf(real);
    const signed char *a=&p.x,*b=&s.x,*c=&r.x;
    for(U i=0;i<sizeof p;++i) {                              // AxisWorse on each
        if(b[i]==c[i]) continue;
        if(a[i]==c[i] || (b[i]>c[i])!=(a[i]>c[i])) return 1;
        const int sd=b[i]>c[i]?b[i]-c[i]:c[i]-b[i],pd=a[i]>c[i]?a[i]-c[i]:c[i]-a[i];
        if(sd>pd) return 1;
    }
    return 0;
}
void arm(Transport* net,int chan,bool peerTakes,unsigned firstLive) {
    disarm();
    if(!enabled() || chan<0 || chan>3 || !net) return;
    const U e=irqOff();
    x.net=net; x.chan=chan; x.peers=peerTakes; x.firstLive=int(firstLive);
    x.lastFrame=x.suggFrame=-1; x.seq=0;
    // P+'s light presses (HostDecodeLightPresses): its hooks in updateLowGC (branches), and a trigger
    // that is not Shield (3) in this channel's layout.
    const auto layout=(const volatile Byte*)(0x805b7480+0xC*U(chan));
    x.light=(layout[0]!=3 && word(0x80029700)>>26==18?0x40:0)|(layout[1]!=3 && word(0x80029708)>>26==18?0x20:0);
    x.armed=true;
    irqOn(e);
    ++boSuggest.armed;
    bool sdk=peerTakes && !boSuggest.decodeOff;
    for(const auto& k:Known) sdk=sdk && word(k[0])==k[1];
    if(!sdk) return;
    taken=written;
    boSuggest.rate=word(SamplingRate);
    pollChan=chan;
    const U f=irqOff();
    auto h=(void* volatile*)RdstHandler;
    for(int i=0;i<4;++i) x.polled=x.polled || h[i]==(void*)onPoll;
    for(int i=0;i<4 && !x.polled;++i) if(!h[i]) { h[i]=(void*)onPoll; x.polled=true; }
    if(x.polled) ((int(*)(int))SiEnablePolling)(1);
    irqOn(f);
    if(!x.polled) { pollChan=-1; return; }
    x.useSi=true;
    ((void(*)(U))SiSetSamplingRate)(FastPoll);
}
void disarm() {
    if(!x.armed) return;
    pollChan=-1;
    if(x.polled) {
        ((int(*)(void*))SiUnregister)((void*)onPoll);
        ((void(*)(U))SiSetSamplingRate)(boSuggest.rate);
    }
    const U e=irqOff();
    x.armed=x.useSi=x.polled=false; x.net=nullptr;
    irqOn(e);
}
void noteLocalInput(unsigned frame,unsigned at,const unsigned char* pad) {
    const U e=irqOff();
    if(x.armed && int(frame)>x.lastFrame) {
        if(x.lastFrame>=0) {
            if(!sameInput(x.last,pad)) ++boSuggest.localChanges;
            const U d=at-x.lastAt;
            if(!d) ++boSuggest.reused; else if(d>FieldTicks*3/2) ++boSuggest.skipped;
        }
        x.lastFrame=int(frame); x.lastAt=at;
        memcpy(x.last,pad,64);
        if(x.suggFrame<=int(frame)) memcpy(x.known,pad,64);  // the peers know it, unless a later suggestion went
    }
    irqOn(e);
}
void padPass(const unsigned char* pad,unsigned at) {
    if(!x.armed) return;
    const U e=irqOff();
    // The decode against the game's own read: one of the newest looks at or before it must make it.
    if(x.useSi && pad[0x38]==0) {
        const U w=written;
        int ok=-1;
        for(U i=1;i<=3 && i<=w && ok<1;++i) {
            const Raw& r=ring[(w-i)%Ring];
            Byte d[64];
            if(r.seq==w-i && int(at-r.at)>=0 && decode(r.w0,r.w1,pad,d)) ok=sameInput(d,pad);
        }
        if(ok>0) ++boSuggest.decodeOk;
        else if(!ok && ++boSuggest.decodeBad>=10) { boSuggest.decodeOff=1; x.useSi=false; }   // HOST_DECODE_MAX_MISMATCHES
    }
    report(pad,at);
    irqOn(e);
}
void pump() {
    if(!x.useSi) return;
    const U w=written;
    if(w-taken>Ring) taken=w-Ring;
    for(;taken!=w;++taken) {
        const Raw r=ring[taken%Ring];
        if(r.seq!=taken) continue;                           // overwritten meanwhile
        ++boSuggest.samples;
        const U e=irqOff();
        Byte d[64];
        if(x.useSi && x.lastFrame>=0 && decode(r.w0,r.w1,x.last,d)) report(d,r.at);
        irqOn(e);
    }
}
}}
