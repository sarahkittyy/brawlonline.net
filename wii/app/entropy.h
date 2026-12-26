#pragma once
// Random numbers for the HTTPS keys. A Wii has no source a program can read, so: a 32-byte secret on the card
// (seed.bin, random from the launcher that made the card, else from the first run), renewed at every start, mixed
// with the clock, the console's id, leftover memory and the timing of a few hundred screen lines.
#include <ogc/es.h>
namespace entropy {
static Byte pool[32];
static bool ready=false;
static uint32_t used=0;
static void stir(const void* data,unsigned n) {
    Byte next[32];
    if(wire::mac(pool,(const Byte*)data,n,next)) memcpy(pool,next,sizeof pool);
    memset(next,0,sizeof next);
}
// In the app's folder.
static void start() {
    Byte old[32]={};
    if(readExact("seed.bin",old,sizeof old)) stir(old,sizeof old);
    memset(old,0,sizeof old);
    uint64_t clock[2]={gettime(),uint64_t(time(nullptr))};
    stir(clock,sizeof clock);
    u32 console=0;
    if(ES_GetDeviceID(&console)>=0) stir(&console,sizeof console);
    stir((const void*)0x90000000,0x4000);                  // what the last program left
    uint32_t jitter[256];
    for(unsigned round=0;round<2;++round) {
        for(auto& j:jitter) {
            const u32 line=VIDEO_GetCurrentLine();
            unsigned turns=0;
            while(VIDEO_GetCurrentLine()==line && turns<200000) ++turns;
            j=uint32_t(gettime())^turns<<16;
        }
        stir(jitter,sizeof jitter);
    }
    ready=true;
    Byte keep[32];
    if(wire::mac(pool,(const Byte*)"seed.bin",8,keep)) writeExact("seed.bin",keep,sizeof keep);
    memset(keep,0,sizeof keep);
}
static bool seed(Byte* out) {
    if(!ready) start();
    uint64_t now[2]={gettime(),++used};
    stir(now,sizeof now);
    return wire::mac(pool,(const Byte*)"https",5,out);
}
}
