// Opt-in progress reports. The frame hook never performs a network operation.
// One producer, one network worker, no socket reads or remote commands.
#ifndef WII_STAGING
#include "wii/menu.h"
#include "online.h"
#include <gf/gf_file_io_handle.h>
#include <gf/gf_heap_manager.h>
#include <gf/gf_memory_pool.h>
#include <memory.h>
namespace wii {
unsigned liveCorrections,liveFailures,liveAuth;
namespace {
struct Config { unsigned magic,ip,tag[4]; };
struct Event {
    unsigned magic,tag[4],session,sequence,ms,frames,screen,status,room,flags,corrections,failures,auth;
};
static_assert(sizeof(Event)==64 && sizeof(Config)==24,"live log format");
Config cfg;
Event slots[4];
unsigned head,tail,serial,sessionId;
bool enabled() {
    gfFileIOHandle file;
    file.read("plugins/bo-live.bin",Heaps::MenuInstance,0);
    void* p=file.getBuffer();
    if(p && file.getSize()==sizeof cfg) memcpy(&cfg,p,sizeof cfg);
    if(p) free(p);
    file.release();
    if(cfg.magic!=0x424c4331) return false;
    unsigned ip=cfg.ip;
    return ip>>24==10 || ip>>20==0xac1 || ip>>16==0xc0a8;
}
}
// Only the IOS worker consumes these snapshots, after servicing gameplay.
bool takeLive(unsigned& ip,void* packet) {
    unsigned t=__atomic_load_n(&tail,__ATOMIC_RELAXED);
    if(t==__atomic_load_n(&head,__ATOMIC_ACQUIRE)) return false;
    ip=cfg.ip;
    memcpy(packet,&slots[t%4],sizeof(Event));
    __atomic_store_n(&tail,t+1,__ATOMIC_RELEASE);
    return true;
}
void startOfflineLog();
void liveTick(unsigned ms) {
    static bool checked,running;
    if(!checked && Online::inScene("muMenuMain")) {
        checked=true;
        if(!enabled()) return;
        asm volatile("mftb %0":"=r"(sessionId));
        running=true;
        // Without an account, there is no matchmaking thread to service logs.
#ifdef WII_PLAYER
        if(liveAuth==1) startOfflineLog();
#else
        startOfflineLog();
#endif
    }
    if(!running) return;
    static unsigned last,signature,lastFailures;
    unsigned screen=PPOM::g_block.local.screen;
    unsigned flags=unsigned(menu.net!=nullptr) | unsigned(menu.inRoom)<<1 | unsigned(menu.needsClose)<<2;
    unsigned r=menu.inRoom?unsigned(room.state):0;
    unsigned state=screen|(unsigned(menu.ticket)<<8)|(r<<16)|(flags<<20)|(liveAuth<<24);
    if(serial && liveFailures==lastFailures && (ms-last<100 || (state==signature && ms-last<2000))) return;
    unsigned h=__atomic_load_n(&head,__ATOMIC_RELAXED);
    if(h-__atomic_load_n(&tail,__ATOMIC_ACQUIRE)>=4) return;
    signature=state; last=ms; lastFailures=liveFailures;
    slots[h%4]={0x424c4731,{cfg.tag[0],cfg.tag[1],cfg.tag[2],cfg.tag[3]},sessionId,++serial,
        ms,PPOM::g_block.debug.frames,screen,unsigned(menu.ticket),r,flags,liveCorrections,liveFailures,liveAuth};
    __atomic_store_n(&head,h+1,__ATOMIC_RELEASE);
}
}
#endif
