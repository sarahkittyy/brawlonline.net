#include "wii/substage.h"
#ifdef WII_GC_AGE_TEST
#include "wii/gc_age.h"
#endif
#if defined(WII_STAGING) || defined(WII_PLAYER)
#ifdef WII_SPARSE_AUDIT
#include "wii/sparse_undo.h"
#include "wii/sparse_layout.h"
#include <stl/new>
#endif
#include "wii/menu.h"
#ifdef WII_PLAYER
#include "wii/rooms_api.h"
#include "wii/replay.h"
#include "wii/prefs.h"
#include "wii/network.h"
#endif
#include "wii/rb_check.h"
#ifdef WII_LOCAL
#include "wii/frame_audit.h"
#endif
#if defined(WII_TRAINING_TEST) || defined(WII_PLAYER)
#include "online.h"
#endif
#include "wii/journal.h"
#include "wii/static_regions.h"
#include "wii/word_undo.h"
#include "wii/menu_key.h"
#include "wii/setup_key.h"
#include "wii/task_order.h"
#include "wii/match_memory.h"
#include "wii/early.h"
#include "wii/suggest.h"
#include "wii/link.h"
#include "wii/play.h"
#include "wii/stage_session.h"
#ifdef WII_ROLLBACK
#include "wii/rb_api.h"
namespace OnlineMatch { unsigned rolledBack(unsigned char* at,bool restore); }
#include "wii/rb_stats.h"
#endif
#include <OS/OSError.h>
#include <OS/OSThread.h>
#include <gf/gf_file_io_handle.h>
#include <gf/gf_heap_manager.h>
#include <gf/gf_memory_pool.h>
#include <memory.h>
#define XXH_INLINE_ALL
#define XXH_NO_STDLIB
#define XXH_NO_STREAM
#define XXH_VECTOR 0
#include "wii_xxhash.h"


#ifdef WII_HAND_TEST
extern "C" void handDrawn(int x,int y) {
    static int lastX=-1,lastY=-1;
    if(x!=lastX || y!=lastY) {
        OSReport("[BO-Wii] CSS hand drawn x=%d y=%d\n",x,y);
        lastX=x; lastY=y;
    }
}
#endif
namespace wii {
#ifdef WII_PLAYER
extern unsigned liveCorrections,liveFailures;
extern bool unpackFour;                       // unpack.cpp
#endif
namespace {
#ifdef WII_PLAYER
// Production always uses the desktop protocol and the controller that
// locked the character. No test fixture or scripted pad is loaded.
struct PlayerProtocol { static constexpr unsigned version=19, variant=0; };
constexpr PlayerProtocol cfg{};
static unsigned padIndex,playerRound;
#ifdef WII_LOCAL
#define SAY(...) ((void(*)(const char*,...))0x801d8600)(__VA_ARGS__)   // the match's start, for harness/tests/test_wii_online.py
#else
#define SAY(...) ((void)0)
#endif
#define OSReport(...) ((void)0)
int delaySetting=-2;
Transport* udp;
#else
// Explicit emulator fixture. Never contacts a public server. No profile
// files, credentials or server addresses are baked into the build.
struct Fixture {
    unsigned version;
    unsigned seat;
    char uid[64],key[256],selfCode[9],peerCode[9],gameKey[64];
    unsigned char stage,variant; // zero selects the original fixture default
};
Fixture cfg;
// A separate, explicitly tagged private test card may route both phases
// through a known companion. Legacy fixtures stay on loopback.
unsigned bridgeIp;
int delaySetting;
bool rematch;
Transport* udp;
bool initialized,attached,requested;
unsigned startTime;
Identity id;
#endif
// Exercise real UDP and input correction with an independent test state.
// This does not use or modify fighter simulation or Brawl saves.
#if !defined(WII_SPARSE_AUDIT) && !defined(WII_PLAYER)
Play probe;
#endif
Prediction gameplayPrediction;
unsigned gameplayHints,changed,misses;
#if !defined(WII_SPARSE_AUDIT) && !defined(WII_PLAYER)
unsigned value,expected,saves[7],frame,hints;
bool save(void*,int slot,int) { saves[slot]=value; return true; }
bool load(void*,int slot,int) { value=saves[slot]; return true; }
bool step(void*,int,const unsigned char* a,const unsigned char* b,bool) {
    value=value*1664525+a[0]+b[0]+b[63]; return true;
}
#endif
void hint(int f,unsigned seq,const unsigned char* p) {
    if(cfg.version>=19 && f>=0 && gameplayPrediction.suggest(f,seq,p)) { ++gameplayHints; ++boSuggest.received; }
#if !defined(WII_SPARSE_AUDIT) && !defined(WII_PLAYER)
    if(cfg.version>=11 && cfg.version<19 && f>=601 && gameplayPrediction.suggest(f-601,seq,p))
        ++gameplayHints;
    if(cfg.version<19 && probe.link && f>=0 && f<600 && p[63]==1-cfg.seat &&
       probe.sim.remote.suggest(f,seq,p)) ++hints;
#endif
}
#ifndef WII_PLAYER
void publish(PPOM::Session& shadow) {
        auto& block=PPOM::g_block;
        shadow.lastWinner=255;
        shadow.rules.valid=1;
        shadow.rules.style=PPOM::STYLE_STOCK;
        shadow.rules.stocks=4;
        shadow.rules.timeMinutes=1;
        shadow.rules.damageRatio=10;
        if(cfg.version>=19) {
            // The server/config/rulesets.json for Project+.
            // Stage 31 inverts the default hazards-off rule in both queues.
            shadow.rules.hazardStages[0]=31;
            shadow.rules.teamAttack=1;
            shadow.rules.pause=shadow.mode==PPOM::MODE_DIRECT;
        }
        block.session=shadow;
#ifdef WII_TRAINING_TEST
        // Preserve the validated ready session. The game's own training
        // transition starts it. Do not request a replay or enter CSS again.
        return;
#endif
        // Let the CSS construct before asking it to leave (the first tick
        // has no panel yet on stock Dolphin with the MMU enabled).
        block.session.state=PPOM::SS_LOBBY;
        block.local.localPort=room.match.localPort-1;
        block.local.state=PPOM::LS_CONNECTED;
        block.local.directNumber=PPOM::QUEUE_PLAYBACK;
#ifdef WII_HAND_TEST
        if(block.local.screen!=PPOM::SCREEN_ONLINE_CSS)
#endif
        ++block.local.directJoin;
        ++block.local.seq;
}
// Installed desktop peer uses its own simulation, never the synthetic link.
void desktopSetup() {
    if(room.state!=BothLocked) return;
    if(!room.agreed.configured) {
        if(room.match.host) room.configure(0xfedcba98u,cfg.stage,0);
        return;
    }
#ifdef WII_TRAINING_TEST
    // The interactive grid acts on MATCH_READY immediately. A joiner
    // must see the host's init block before the grid leaves for battle.
    if(!room.match.host && !room.agreed.haveInit) return;
#endif
    static PPOM::Session shadow;
    if(!shadow.seq || shadow.game!=room.index+1) {
        memset(&shadow,0,sizeof(shadow));
        shadow.seq=PPOM::g_block.session.seq;
        shadow.state=PPOM::SS_LOBBY;
        shadow.mode=!(cfg.version&1)?PPOM::MODE_UNRANKED:PPOM::MODE_DIRECT;
        shadow.numPlayers=2; shadow.game=room.index+1;
        // The stage picker checks anyonePicks before it reads MATCH_READY.
        // Preserve the negotiated choice while replacing lobby player data.
        const auto& lobby=PPOM::g_block.session;
        if(shadow.mode==PPOM::MODE_DIRECT && lobby.mode==shadow.mode &&
           lobby.game==shadow.game && lobby.state==PPOM::SS_LOBBY) {
            shadow.play.anyonePicks=lobby.play.anyonePicks;
            for(unsigned i=0;i<2;++i) shadow.players[i].picksStage=lobby.players[i].picksStage;
        }
        shadow.players[0].present=shadow.players[1].present=1;
        if(!stageSession(room,shadow)) { shadow.seq=0; return; }
#ifdef WII_TRAINING_TEST
        OSReport("[BO-Wii] desktop lobby host=%d port=%u\n",room.match.host,room.match.localPort);
#endif
        publish(shadow);
        OSReport("[BO-Wii] desktop setup stage=%u small=%u hints=%u\n",shadow.stageKind,room.peerSmallPieces,room.inputs.peerAccepts);
    }
}
#ifndef WII_SPARSE_AUDIT
void exercise(unsigned now) {
    if(room.state==Present && !room.local.ready) {
        static PPOM::Local local;
        static unsigned seen;
        auto& p=local.lockIn;
        p.seq=1; p.ready=1; p.game=1; p.charKind=p.cssChar=cfg.seat?7:3;
        p.stagePick=cfg.version>=7?1:65; p.asl=cfg.version>=7?0:4; local.lockAslHigh=cfg.version>=7?0:1; p.costume=2;
        local.lockPad=(cfg.version<7 || cfg.version>=15) && cfg.seat?4:0;
        room.inputs.hint=hint;
        selectFromGame(room,local,seen);
    }
    if(room.state!=BothLocked) return;
    bool host=room.match.host;
    if(!room.agreed.configured) {
        if(host) room.configure(0xfedcba98u,cfg.version>=7?1:65,cfg.version>=7?0:0x104);
        return;
    }
    // Only the explicit scene fixture publishes the validated session.
    static PPOM::Session shadow;
    if(!shadow.seq) {
        shadow.state=PPOM::SS_LOBBY;
        shadow.mode=!(cfg.version&1)?PPOM::MODE_UNRANKED:PPOM::MODE_DIRECT;
        shadow.numPlayers=2; shadow.game=1;
        shadow.players[0].present=shadow.players[1].present=1;
        if(!stageSession(room,shadow)) return;
    }
    if(shadow.stageKind!=(cfg.version>=7?1:65) || shadow.special.aslHigh!=(cfg.version>=7?0:1) ||
       shadow.players[room.match.remotePort-1].pv.controller!=(cfg.version>=7 && cfg.version<15?0:1-cfg.seat)) return;
    if(!room.inputsActive && !room.connectInputs(cfg.seat?55:99,now)) return;
    Barrier& b=room.barrier;
    if(!b.local.atS) b.enter(0xabcdef12,0x33445566,host);
    if(!host && room.peerStatus.atS) b.local.applied=true;
    if(b.countdown) b.local.atStart=true;
    Link& link=link1v1;
    if(!b.observe(room.peerStatus,host,now,10,link.ready()) || frame>=600) return;
    if(!probe.link && !probe.start(link,{nullptr,save,load,step})) return;
    if(!probe.reconcile()) return;
    unsigned next=probe.sim.next;
    if(next<600 && link.submitted==next) {
        Link::Pad p={};
        p.data[0]=next; p.data[63]=cfg.seat;
        if(!link.submit(next,p)) return;
        // A synthetic advance sample, deliberately stale every 13th frame.
        if(next+1<600) {
            p.data[0]=next+(next%13!=0);
            room.suggest(next+1,p.data);
        }
    }
    if(next<600) probe.advance();
    // Compare the state before the first outstanding speculative frame.
    while(frame<link.next) {
        expected=expected*1664525+2*(frame&255)+1-cfg.seat;
        ++frame;
    }
    unsigned confirmed=frame==unsigned(probe.sim.next)?value:saves[frame%7];
    if(confirmed!=expected || probe.sim.fault) {
        OSReport("[BO-Wii] mismatch frame=%u\n",frame); frame=601; return;
    }
    if(frame==600 && cfg.version>=5) {
        publish(shadow);
    }
    if(frame==600)
        OSReport("[BO-Wii] verified=%u corrections=%u hints=%u depth=%u stalls=%u\n",
                 frame,probe.sim.corrections,hints,probe.sim.maxDepth,probe.sim.stalls);
}
#endif

#endif
static bool fullAudit;
#ifndef WII_PLAYER
bool loadFixture() {
    gfFileIOHandle h;
    h.read("plugins/bo-test.bin",Heaps::MenuInstance,0);
    void* p=h.getBuffer();
    bool bridged=p && h.getSize()==sizeof(cfg)+8;
    bool ok=bridged || (p && h.getSize()==sizeof(cfg));
    if(ok) memcpy(&cfg,p,sizeof(cfg));
    if(bridged) {
        auto extra=(const unsigned char*)p+sizeof(cfg);
        memcpy(&bridgeIp,extra+4,4);
        ok=extra[0]=='B' && extra[1]=='W' && extra[2]=='L' && extra[3]==1 &&
           (bridgeIp==0x7f000002u || bridgeIp>>24==10 ||
            bridgeIp>>20==0xac1 || bridgeIp>>16==0xc0a8) &&
           (bridgeIp&255)!=0 && (bridgeIp&255)!=255;
    }
    if(p) free(p);
    h.release();
    if(ok) {
        fullAudit=(cfg.version&(1u<<24))!=0;
        cfg.version&=~(1u<<24);
        unsigned option=cfg.version>>16;
        if(option>12) return false;
        delaySetting=option>9?9-int(option):int(option);
        cfg.version&=0xffff;
    }
    if(ok && cfg.version>=275 && cfg.version<=282) {
        rematch=true;
        cfg.version-=256;
    }
    if(bridged && (cfg.seat || cfg.version<23 || cfg.version>26 || fullAudit)) return false;
    if(cfg.stage) {
        const unsigned char legal[]={1,2,3,4,5,6,9,12,13,28,31,33,35,45,46};
        bool found=false;
        for(auto stage:legal) if(stage==cfg.stage) found=true;
        if(!found || cfg.version<19) return false;
    } else cfg.stage=1;
    if(cfg.variant && (cfg.stage!=33 || cfg.variant!=6)) return false;
    #ifdef WII_SPARSE_AUDIT
    if(cfg.version<19 || fullAudit) return false;
    #endif
    return ok && (cfg.version>=1 && cfg.version<=26) && cfg.seat<2 && cfg.uid[0] && cfg.key[0] &&
           !cfg.uid[63] && !cfg.key[255] && cfg.selfCode[0] && cfg.peerCode[0] &&
           !cfg.selfCode[8] && !cfg.peerCode[8] && cfg.gameKey[0] && !cfg.gameKey[63];
}
#endif
}
#ifdef WII_PREDICT_TEST
static bool pendingPad,replaying;
static unsigned safePorts;
void observeStocks(unsigned port,int stocks) {
    if(port>=2) return;
    if(stocks>=2 && stocks<=4) safePorts|=1u<<port;
    else safePorts&=~(1u<<port);
}
#endif
#ifndef WII_ROLLBACK
static inline void rollbackClose() {}
#endif
static unsigned pendingEnd;
static bool desktopFinished,simulationFailed;
#ifdef WII_PLAYER
bool matchOver() { return desktopFinished; }   // the result is in: online_match.cpp ends a match that was quit
#endif
static unsigned char* heapCopy;
static void releaseAudit() {
    if(heapCopy) free(heapCopy);
    heapCopy=nullptr;
}
static unsigned repeatMiss,helped,hurt,waitMs,peakMs,waitFrames;
static unsigned firstWait,activePeak,overField,overTwo,playedTicks;
static void reportInputTotals();
extern "C" unsigned boCompared,boMismatched,boFirstMismatch;
#ifdef WII_ROLLBACK
static bool rollbackHoldsResult(unsigned frame,unsigned stage,int a,int b,unsigned da,unsigned db);
void rollbackClose();
#endif
static bool stockTimeout;
void stagingResult(unsigned frame,unsigned stage,int a,int b,unsigned da,unsigned db) {
    releaseAudit();
#ifdef WII_ROLLBACK
    if(rollbackHoldsResult(frame,stage,a,b,da,db)) return;
#endif
#ifdef WII_PLAYER
    // Only here, where the deciding frame is confirmed: a guessed end may be taken back.
    if(roomsCode::owns()) roomsCode::api->gameOver(PPOM::g_block.session.quitBy!=0,frame,stockTimeout);
    replays.end(frame,stockTimeout);
#endif
#ifdef WII_PREDICT_TEST
    // Never report an outcome whose deciding input is unconfirmed.
    if(pendingPad) {
        pendingPad=false;
        simulationFailed=true;
        OSReport("[BO-Wii] simulation aborted at frame=%u pending result\n",frame);
    }
#endif
    if(simulationFailed || (cfg.version>=19 && (!room.barrier.started || desktopFinished))) return;
    if(cfg.version<7 || !room.match.id[0] || room.state!=BothLocked) return;
    // Desktop confirms the deciding frame before ending its rollback
    // window. Keep sending neutral pads while the Game Set banner runs.
    if(cfg.version>=19 && room.barrier.started) { pendingEnd=32; desktopFinished=true; reportInputTotals(); }
    OSReport("[BO-Result] id=%s port=%u\n",room.match.id,room.match.localPort);
    OSReport("[BO-Net] frames compared %u, mismatched %u, first %u\n",boCompared,boMismatched,boFirstMismatch);
    OSReport("[BO-Wii] final frame=%u stage=%u stocks=%d,%d damage=%08x,%08x\n",
             frame,stage,a,b,da,db);
}
extern "C" unsigned boDriveGame;
static unsigned clockMs,clockAt;              // the last tick's milliseconds, and the time base then
// The milliseconds now. They never go back, also where a pass had no tick of its own (frames played again): what was heard
// later than `now` counts as silent for 49 days (Lobby::step).
static unsigned clockNow() { unsigned t; asm volatile("mftb %0":"=r"(t)); return clockMs+(t-clockAt)/60750; }
// Private fixture barrier. Exchange the desktop sync fields over a reserved
// test frame before consuming gameplay pads. No host pointers cross the wire.
static bool validRange(unsigned addr,unsigned n) {
    return !(addr&3) && ((addr>=0x80004000 && addr<=0x81800000-n) ||
                         (addr>=0x90000000 && addr<=0x93400000-n));
}
struct MatchMemory {
    unsigned word(unsigned a) const { return *(const volatile unsigned*)a; }
    unsigned char byte(unsigned a) const { return *(const volatile unsigned char*)a; }
    void put(unsigned a,unsigned v) { *(volatile unsigned*)a=v; }
    void fill(unsigned a,int v,unsigned n) { memset((void*)a,v,n); }
};
static MatchMemory memStart;
unsigned char* journalStorage(unsigned);
#ifndef WII_PLAYER
// Audit a rotating 2 KiB fighter-heap window on PowerPC. All mutation and
// restore operations target the private mirror, never live game memory.
// Sample one window every 300 ticks. Only the dedicated correction
// build can restore a frame. End the allocation with each window.
#ifdef WII_SPARSE_AUDIT
#include "sparse_capture.inc"
#else
static bool auditFighters(unsigned tick) {
    if(!fullAudit || tick<240) return true;
    unsigned step=(tick-240)%300;
    if(step>7) return !heapCopy;
    using Undo=WordUndo;
    enum { Pool=73728 };
    static Undo undo;
    static unsigned address[2], size[2], high, peak, capturePeak;
    static unsigned long long digest[7];
    unsigned stamp;
    asm volatile("mftb %0":"=r"(stamp));
    const auto heaps=(volatile unsigned*)0x80494958;
    unsigned total=0;
    for(unsigned i=0;i<2;++i) {
        unsigned a=heaps[(0x1b+i)*4+1], n=heaps[(0x1b+i)*4+2];
        if(!n || n%64 || n>0x80000 || !validRange(a,n)) return false;
        if(step && (a!=address[i] || n!=size[i])) return false;
        address[i]=a; size[i]=n; total+=n;
    }
    unsigned extra=0;
    for(auto r:auditRegions) {
        if(!validRange(r.address,r.bytes)) return false;
        total+=(r.bytes+63)&~63u;
        extra+=r.bytes;
    }
    if(!step) {
        unsigned bytes=total+Pool;
        auto net=(gfMemoryPool*)gfHeapManager::getHeap(Heaps::Network);
        if(heapCopy || !net || net->getMaxFreeBlockSize()<bytes+32768) return false;
        heapCopy=(unsigned char*)gfHeapManager::alloc(Heaps::Network,bytes);
        if(!heapCopy || !undo.init((unsigned*)heapCopy,total/4,
                                   (unsigned*)(heapCopy+total),Pool/4)) return false;
        high=peak=capturePeak=0;
    } else if(!heapCopy || !undo.begin(step-1)) return false;
    unsigned offset=0;
    auto sample=[&](unsigned addr,unsigned bytes) {
        auto src=(const unsigned char*)addr;
        unsigned tail=bytes%64;
        if(!step) {
            memcpy(heapCopy+offset,src,bytes);
            if(tail) memset(heapCopy+offset+bytes,0,64-tail);
            offset+=(bytes+63)&~63u;
            return true;
        }
        if(bytes>tail && !undo.scan((const unsigned*)src,(bytes-tail)/4)) return false;
        if(!tail) return true;
        unsigned padded[16]={};
        memcpy(padded,src+bytes-tail,tail);
        return undo.scan(padded,16);
    };
    for(unsigned i=0;i<2;++i)
        if(!sample(address[i],size[i])) return false;
    for(auto r:auditRegions)
        if(!sample(r.address,r.bytes)) return false;
    if(step ? !undo.finish() : offset!=total) return false;
    if(step && undo.frames[step-1].blocks>high) high=undo.frames[step-1].blocks;
    unsigned captured,restoreTicks=0,blocks=0,used=undo.used*4;
    for(auto f:undo.frames) blocks+=f.blocks;
    asm volatile("mftb %0":"=r"(captured)::"memory");
    if(captured-stamp>capturePeak) capturePeak=captured-stamp;
    if(step<7) digest[step]=XXH3_64bits(heapCopy,total);
    else {
        for(int f=6;f>=0;--f) {
            unsigned before,after;
            asm volatile("mftb %0":"=r"(before)::"memory");
            if(!undo.restore(f)) return false;
            asm volatile("mftb %0":"=r"(after)::"memory");
            restoreTicks+=after-before;
            if(XXH3_64bits(heapCopy,total)!=digest[f]) return false;
        }
        releaseAudit();
    }
    unsigned end;
    asm volatile("mftb %0":"=r"(end));
    if(end-stamp>peak) peak=end-stamp;
    if(step==7) {
        OSReport("[BO-Wii] words tick=%u staticBytes=%u undoBytes=%u limit=%u\n",
                 tick,extra,used,unsigned(Pool));
        OSReport("[BO-Wii] costs tick=%u capturePeak=%u restoreAll=%u totalBlocks=%u\n",tick,capturePeak,restoreTicks,blocks);
        OSReport("[BO-Wii] full heap tick=%u bytes=%u blocks=%u peakTicks=%u restores=7\n",
                 tick,total,high,peak);
    }
    return true;
}
#endif
static bool auditJournal(unsigned tick) {
    using Undo=Journal<64>;
    enum { Size=2048, Blocks=Size/64 };
    static Undo undo;
    auto storage=journalStorage(sizeof(Undo::Entry)*7*Blocks+Size+Blocks/8);
    if(!storage) return false;
    auto pool=(Undo::Entry*)storage;
    auto mirror=storage+sizeof(Undo::Entry)*7*Blocks;
    auto bitmap=mirror+Size;
    static unsigned long long previous[7];
    static unsigned start,bytes,changes,peak,windows;
    if(tick<120) return true;
    // Measure the largest allocatable block after stage and costume loads.
    // The desktop plugin's out-of-arena allocator is unavailable on Wii.
    if(tick%120==0) {
        auto net=(gfMemoryPool*)gfHeapManager::getHeap(Heaps::Network);
        const auto heaps=(volatile unsigned*)0x80494958;
        OSReport("[BO-Wii] capacity tick=%u network=%u fighter1=%u fighter2=%u\n",
            tick,net?net->getMaxFreeBlockSize():0,heaps[0x1b*4+2],heaps[0x1c*4+2]);
    }
    unsigned stamp;
    asm volatile("mftb %0":"=r"(stamp));
    unsigned pass=(tick-120)%8, group=(tick-120)/8;
    // g_HeapInfos, RSBE01. Fighter1Instance / Fighter2Instance in sr_common.h.
    const auto info=(volatile unsigned*)(0x80494958+(0x1b+(group&1))*16);
    unsigned addr=info[1], length=info[2];
    if(!length || length>0x400000 || !validRange(addr,length) || length%64) return false;
    unsigned offset=((group/2)%((length+Size-1)/Size))*Size;
    unsigned n=length-offset<Size?length-offset:Size;
    const auto live=(const unsigned char*)(addr+offset);
    if(!pass) {
        if(!group) changes=peak=windows=0;
        if(!undo.init(mirror,n,pool,7*Blocks,bitmap,Blocks/8)) return false;
        start=addr+offset; bytes=n;
        memcpy(mirror,live,n);
    } else {
        int f=pass-1;
        if(start!=addr+offset || bytes!=n || !undo.begin(f,f)) return false;
        previous[f]=XXH3_64bits(mirror,n);
        for(unsigned pos=0;pos<n;pos+=64) {
            unsigned j=0;
            while(j<64 && mirror[pos+j]==live[pos+j]) ++j;
            if(j==64) continue;
            if(!undo.before(pos,64)) return false;
            memcpy(mirror+pos,live+pos,64);
            ++changes;
        }
        if(XXH3_64bits(mirror,n)!=XXH3_64bits(live,n)) return false;
        if(pass==7) {
            for(int k=6;k>=0;--k)
                if(!undo.restore(k,k) || XXH3_64bits(mirror,n)!=previous[k]) return false;
            ++windows;
        }
    }
    unsigned end;
    asm volatile("mftb %0":"=r"(end));
    if(end-stamp>peak) peak=end-stamp;
    if(pass==7 && windows%30==0)
        OSReport("[BO-Wii] journal windows=%u blocks=%u peakTicks=%u\n",windows,changes,peak);
    return true;
}
#endif
static bool syncGame(unsigned frameNo) {
    unsigned app=*(volatile unsigned*)0x8059ffac;
    unsigned stage=*(volatile unsigned*)0x80b8a428;
    if(!validRange(app,0x104)) return false;
    bool positions=validRange(stage,0x1c4);
    unsigned fields[]={0x901812b4,app+0x100,0x805a00bc,0x805a0424,0x8059ff58,0x8059c668,0x901812ac};
    unsigned words[16]={0x57535931,frameNo,positions?1u:0u};
    for(unsigned j=0;j<7;++j) words[3+j]=*(volatile unsigned*)fields[j];
    if(positions) for(unsigned i=0;i<4;++i) words[10+i]=*(volatile unsigned*)(stage+0x1b4+i*4);
    OSReport("[BO-Wii] barrier game=%u stage=%u rng=%08x serial=%08x start=%u,%u,%u,%u\n",
        frameNo,words[2],words[5],words[8],words[10],words[11],words[12],words[13]);
    Link::Pad pad,own,remote;
    memcpy(pad.data,words,64);
    if(!link1v1.submit(600,pad)) return false;
    unsigned start,now;
    asm volatile("mftb %0":"=r"(start));
    do {
        asm volatile("mftb %0":"=r"(now));
        unsigned elapsed=(now-start)/60750;
        if(elapsed>4000 || room.step(clockMs+elapsed)!=BothLocked) return false;
        if(link1v1.consume(600,own,remote)) break;
        OSSleepTicks(60750);
    } while(true);
    unsigned peer[16];
    memcpy(peer,remote.data,64);
    if(peer[0]!=words[0] || peer[1]!=frameNo || peer[2]!=words[2] ||
       (peer[9]&0x7f800000)==0x7f800000) return false;
    if(positions) {
        unsigned used=0;
        for(unsigned i=0;i<4;++i) {
            unsigned j=0;
            while(j<4 && ((used&(1u<<j)) || peer[10+i]!=words[10+j])) ++j;
            if(j==4) return false;
            used|=1u<<j;
        }
    }
    if(!room.match.host) {
        for(unsigned j=0;j<7;++j) *(volatile unsigned*)fields[j]=peer[3+j];
        if(positions) for(unsigned i=0;i<4;++i)
            *(volatile unsigned*)(stage+0x1b4+i*4)=peer[10+i];
    }
    return true;
}
// Match GameplayRollback.cpp WriteSlots and PadsOnPadThreadUpdated.
// Single-core Wii. Publish a completed pair in one aligned pointer store.
// The pad thread must never block, log or drive the network.
static Link::Pad confirmed[2][2];
#ifdef WII_CORRECTION_TEST
// One deliberately incorrect controller pass on the disposable mixed
// fixture. No peer, packet or player setting can enable this build option.
extern "C" void boTrialSample(unsigned frame);
static Link::Pad trialSlots[2];
#ifdef WII_PREDICT_TEST
bool trialRunning() { return replaying; }
#else
static Link::Pad* canonical;
bool trialRunning() { return canonical!=nullptr; }
#endif
#endif
static Link::Pad* volatile activePads;
static volatile unsigned activeCount=2;      // pads behind activePads: 2, or 4 in a 3-4 player match
static volatile unsigned restored;
static void restoreSlots() {
    auto slots=activePads;
    if(!slots) return;

    // The other two ports must stay disconnected even when a local
    // controller is plugged in. Match desktop mask 0xF.
    Link::Pad absent={};
    absent.data[0x38]=255;
    for(unsigned i=0;i<4;++i) {
        Link::Pad empty={};
        const auto* pad=i<activeCount?slots[i].data:absent.data;
        bool wii=!pad[60] && !pad[61] && !pad[62] && pad[63]>=1 && pad[63]<=3;
        empty.data[0x38]=255; empty.data[0x3f]=wii?0:2;
        memcpy((void*)(0x805bad00+i*64),wii?empty.data:pad,64);
        memcpy((void*)(0x805bad00+(4+i)*64),wii?pad:empty.data,64);
    }
}
// The pad thread sees P+ post-processing before restoring network slots.
// Publish whole samples. Only the IOS worker performs network I/O.
struct Sample { Link::Pad pad; unsigned at; };
static Sample samples[2];
#ifdef WII_GC_AGE_TEST
static GcAge age;
static unsigned latestSeq;
#endif
static volatile unsigned published;
// The match's input suggestions end (suggest.h): the SI back to the game's own polling, the peers' figures kept.
static void suggestOff() {
    suggest::disarm();
    boSuggest.used+=gameplayPrediction.used; boSuggest.worse+=gameplayPrediction.worse;
    boSuggest.ignored+=gameplayPrediction.ignored;
    gameplayPrediction.used=gameplayPrediction.worse=0; gameplayPrediction.ignored=false;
}
static EarlyPass early;
static unsigned earlyQueued,earlyTaken;
// Full round totals at Game Set, before the neutral end-banner pads.
// The controller estimator is independent of the forced replay fixture.
static void reportInputTotals() {
#ifdef WII_GC_AGE_TEST
    if(age.count) {
        unsigned n=age.count;
        OSReport("[BO-Wii] GC age half-ms n=%u reused=%u skipped=%u missing=%u read=%u,%u,%u sent=%u,%u,%u\n",
                 n,age.reused,age.skipped,age.missing,
                 age.consume.percentile(n,50),age.consume.percentile(n,95),age.consume.percentile(n,99),
                 age.submit.percentile(n,50),age.submit.percentile(n,95),age.submit.percentile(n,99));
    }
#endif
    OSReport("[BO-Wii] totals ticks=%u startup=%u peak=%u over16=%u over33=%u waited=%u ms=%u\n",
             playedTicks,firstWait,activePeak,overField,overTwo,waitFrames,waitMs);
    OSReport("[BO-Wii] prediction repeat=%u misses=%u helped=%u hurt=%u hints=%u sent=%u taken=%u queued=%u\n",
             repeatMiss,misses,helped,hurt,gameplayHints,boSuggest.sent,
             earlyTaken,__atomic_load_n(&earlyQueued,__ATOMIC_ACQUIRE));
}
static const unsigned fieldTicks=1013513; // 60.75 MHz at 60000/1001 Hz
static bool usingClassic() {
#ifdef WII_PLAYER
    return padIndex>=4;
#else
    return (cfg.version>=25 && cfg.version<=26) || (cfg.version>=21 && cfg.version<=22) || (cfg.version>=15 && cfg.seat);
#endif
}
#ifdef WII_RB_TEST
bool rbTestTick();
bool rbTestPads();
bool rbTestLive();
#endif
extern "C" void boRestorePads() {
#ifdef WII_RB_TEST
    if(rbTestPads()) return;
#endif
    if(!activePads) return;
    if(cfg.version>=11) {
        unsigned n=published+1;
        Sample& s=samples[n&1];
        asm volatile("mftb %0":"=r"(s.at));
#ifdef WII_PLAYER
        memcpy(s.pad.data,(void*)(0x805bad00+64*padIndex),64);
        if(usingClassic()) prefs::holdStart(s.pad.data);
#else
        memcpy(s.pad.data,(void*)(usingClassic()?0x805bae00:0x805bad00),64);
#endif
        asm volatile("sync" ::: "memory");
        published=n;
        unsigned committed;
        if(usingClassic() && early.capture(s.at,fieldTicks,s.pad,committed)) {
            if(udp->queueEarly(link1v1.peer,committed,early.candidate[committed&1].data)) {
                link1v1.queuedEarly(committed);
                __atomic_store_n(&earlyQueued,earlyQueued+1,__ATOMIC_RELEASE);
            }
        }
        else if(!usingClassic()) suggest::padPass(s.pad.data,s.at);     // the game's own read: a look at the controller
    }
    ++restored;
    restoreSlots();
}
static DelayTuner tuner,*tuning=&tuner;             // a 1v1's; a room game has its own (mesh_game.h). tuning: this match's
// What the last match knew at its end, for the next one's start. The frames that fit count for the same fighters: what
// Fox and Marth left time for says nothing about two Ice Climbers. What the connection asks for counts with the same players.
static struct { unsigned fighters,fits,asks; bool known; } lastMatch;
static void tunerBegin(DelayTuner& t,const InputDelay& d,bool may,unsigned fighters,unsigned fits) {
    tuning=&t;
    if(lastMatch.known && lastMatch.fighters==fighters) fits=lastMatch.fits;
    unsigned asks=d.asked();
    const bool sure=room.index && lastMatch.known && lastMatch.asks;
    if(sure) asks=lastMatch.asks;
    lastMatch.known=false; lastMatch.fighters=fighters;
    t.begin(may?asks:d.frames(delaySetting,!fits),fits,may,may && sure);
}
static void learned() {
    if(!rb::match.cpu || rb::match.frames<1200) return;
    lastMatch.known=true; lastMatch.fits=tuning->fits; lastMatch.asks=tuning->may?tuning->asks():0;
}
#ifdef WII_ROLLBACK
#include "rb_match.inc"
static bool rollbackHoldsResult(unsigned frame,unsigned stage,int a,int b,unsigned da,unsigned db) {
    const bool mesh=roomsCode::meshRbOn();
    if(!drive.on && !mesh) return false;
    drive.result={true,mesh?roomsCode::api->meshSim():drive.sim,frame,stage,da,db,a,b};
    return true;
}
#endif
static bool sampleLatest(Sample& out) {
    for(int attempt=0;attempt<3;++attempt) {
        unsigned n=published;
        if(!n) return false;
        asm volatile("sync" ::: "memory");
        out=samples[n&1];
        asm volatile("sync" ::: "memory");
        if(n==published) {
#ifdef WII_GC_AGE_TEST
            latestSeq=n;
#endif
            return true;
        }
    }
    return false;
}
// Gameplay baseline. Consume only confirmed remote pads. The staging
// controllers are game-scripted or sampled from independent Dolphin pads.
// First 133 bytes of the desktop's SetupKey for ordinary GC singles.
// A diagnostic only. Never acknowledge a barrier using a partial key.
struct GameScheduler {
    unsigned base;
    static unsigned prevOffset(unsigned list) { return list<17?4:list<57?12:20; }
    bool head(unsigned list,unsigned& node) {
        node=*(volatile unsigned*)(base+20+4*list);
        return true;
    }
    bool next(unsigned list,unsigned node,unsigned prev,unsigned& value) {
        if(!validRange(node,28)) return false;
        auto p=(volatile unsigned*)(node+prevOffset(list));
        if(*p!=prev) return false;
        value=p[1];
        return true;
    }
    bool matches(unsigned node,const char* name,unsigned n) {
        unsigned addr=*(volatile unsigned*)node;
        if(!addr) return n==0;
        if(!validRange(addr&~3u,52)) return false;
        const char* text=(const char*)addr;
        for(unsigned j=0;j<n;++j) if(text[j]!=name[j]) return false;
        return text[n]==0;
    }
    void setHead(unsigned list,unsigned node) {
        *(volatile unsigned*)(base+20+4*list)=node;
    }
    void setLinks(unsigned list,unsigned node,unsigned prev,unsigned next) {
        auto p=(volatile unsigned*)(node+prevOffset(list));
        p[0]=prev;
        p[1]=next;
    }
};
// What a port's pad carries from the buttons held while the match loaded: pressed through the
// countdown and up to holdsUntil, the controller type for the whole match (CountdownSlots,
// HoldsAfterCountdown, KeepPortType). `frame`: the game frame, below 120 in the countdown.
static void holdPad(unsigned char* pad,unsigned port,unsigned frame) {
    const StartData& s=room.startData;
    const unsigned type=s.holds[port]>>12&3;
    if(type && !(!pad[60] && !pad[61] && !pad[62] && pad[63]>=1 && pad[63]<=3)) {
        pad[60]=pad[61]=pad[62]=0;
        pad[63]=(unsigned char)type;
    }
    if(frame>=120 && frame>=s.holdsUntil) return;
    for(unsigned at=0;at<8;at+=4) { pad[at+2]|=(unsigned char)(s.holds[port]>>8&15); pad[at+3]|=(unsigned char)(s.holds[port]&0x7f); }
}
// What this player holds as the match starts (SampleHold): buttons, the controller type in bits 12-13.
static unsigned sampleHold() {
#ifdef WII_PLAYER
    const volatile unsigned char* pad=(const volatile unsigned char*)(0x805bad00+64*(padIndex&7));
    const bool wii=!pad[60] && !pad[61] && !pad[62] && pad[63]>=1 && pad[63]<=3;
    const unsigned type=wii?unsigned(pad[63])<<12:0;
    return pad[0x38]?type:((unsigned(pad[2])<<8|pad[3])&0xf7f)|type;
#else
    return 0;
#endif
}
// Both machines play the countdown on these pads, not on whatever a controller does meanwhile.
static void countdownPads() {
    static Link::Pad pads[2];
    activePads=nullptr;
    asm volatile("sync" ::: "memory");
    for(unsigned p=0;p<2;++p) { pads[p]=Link::Pad{}; holdPad(pads[p].data,p,0); }
    asm volatile("sync" ::: "memory");
    activePads=pads;
    restoreSlots();
}
static bool captureStart() {
    StartData& s=room.startData;
    s.flags=s.used=s.count=s.holdsUntil=0;
    s.haveHolds=false;
    for(unsigned& h:s.holds) h=0;
    unsigned app=*(volatile unsigned*)0x8059ffac;
    unsigned stage=*(volatile unsigned*)0x80b8a428;
    GameScheduler local={*(volatile unsigned*)0x805a0068};
    if(!validRange(app,0x104) || !validRange(local.base,0x130)) return false;
    s.positions=validRange(stage,0x1c4);
    if(s.positions) for(unsigned i=0;i<4;++i)
        s.points[i]=*(volatile unsigned*)(stage+0x1b4+4*i);
    for(unsigned i=0;i<6;++i) s.frame[i]=((volatile unsigned*)0x901812a0)[i];
    if(s.frame[1]!=1 || s.frame[5]<=1) return false;
    s.app=*(volatile unsigned*)(app+0x100);
    s.rng[0]=*(volatile unsigned*)0x805a00bc;
    s.rng[1]=*(volatile unsigned*)0x805a0424;
    s.rng[2]=*(volatile unsigned*)0x8059ff58;
    s.serial=*(volatile unsigned*)0x8059c668;
    for(unsigned list=0;list<71;++list) {
        unsigned node,prev=0;
        if(!local.head(list,node)) return false;
        while(node) {
            unsigned next;
            if(!local.next(list,node,prev,next) || ++s.count>768 ||
               s.used+49>sizeof s.names) return false;
            unsigned addr=*(volatile unsigned*)node;
            if(addr && !validRange(addr&~3u,52)) return false;
            unsigned length=s.used++;
            const char* name=(const char*)addr;
            unsigned n=0;
            while(addr && name[n]) {
                unsigned char ch=name[n++];
                if(n>48 || ch<32 || ch>=127 || ch==92 || ch==34) return false;
                s.names[s.used++]=ch;
            }
            s.names[length]=char(n);
            prev=node;
            node=next;
        }
        if(s.used>=sizeof s.names) return false;
        s.names[s.used++]=char(255);
    }
    s.flags=15;
    OSReport("[BO-Wii] host captured tasks=%u bytes=%u\n",s.count,s.used);
    return s.count!=0;
}
static bool writeStart();
static bool applyStart() {
    const auto& s=room.startData;
    if(!room.haveStart || s.flags!=15 ||
       room.match.host || !room.peerStatus.atS || !room.peerStatus.applied ||
       room.peerStatus.hash[0]!=room.barrier.local.hash[0] ||
       room.peerStatus.hash[1]!=room.barrier.local.hash[1]) return false;
    return writeStart();
}
static bool writeStart() {
    const auto& s=room.startData;
    unsigned app=*(volatile unsigned*)0x8059ffac;
    unsigned stage=*(volatile unsigned*)0x80b8a428;
    GameScheduler local={*(volatile unsigned*)0x805a0068};
    if(!validRange(app,0x104) || !validRange(local.base,0x130) ||
       s.positions!=validRange(stage,0x1c4)) return false;
    if(s.positions) {
        unsigned used=0;
        for(unsigned i=0;i<4;++i) {
            unsigned j=0;
            while(j<4 && ((used&(1u<<j)) || s.points[i]!=*(volatile unsigned*)(stage+0x1b4+j*4))) ++j;
            if(j==4) return false;
            used|=1u<<j;
        }
    }
    // Task ordering runs after the ticket host has released its arena
    // and before the first journal sample. No pointers escape this call.
    auto space=journalStorage(sizeof(TaskOrder));
    if(!space) return false;
    auto& tasks=*reinterpret_cast<TaskOrder*>(space);
    if(!tasks.plan(local,s)) {
        OSReport("[BO-Wii] task mismatch list=%u nodes=%u\n",tasks.at,tasks.seen);
        return false;
    }
    if(tasks.changed) tasks.commit(local);
    if(s.positions) for(unsigned i=0;i<4;++i)
        *(volatile unsigned*)(stage+0x1b4+i*4)=s.points[i];
    *(volatile unsigned*)0x901812ac=s.frame[3];
    *(volatile unsigned*)0x901812b4=s.frame[5];
    *(volatile unsigned*)(app+0x100)=s.app;
    *(volatile unsigned*)0x805a00bc=s.rng[0];
    *(volatile unsigned*)0x805a0424=s.rng[1];
    *(volatile unsigned*)0x8059ff58=s.rng[2];
    OSReport("[BO-Wii] serial before=%08x host=%08x\n",*(volatile unsigned*)0x8059c668,s.serial);
    *(volatile unsigned*)0x8059c668=startMemory::counter(memStart,s.serial);
    OSReport("[BO-Wii] applied host sync tasks=%u reordered=%u\n",tasks.seen,tasks.changed);
    return true;
}
// How long a start waits for the opponent, who may still be loading or on a bad line: the PC's 60 seconds, as the match
// loads here before the host has begun its own. One nothing at all is heard from is given up sooner (Lobby::step, 7.2 seconds).
enum : unsigned { StartMs=60000 };
#ifdef WII_PLAYER
void hash128(const void* data,unsigned n,unsigned char* out) {
    const auto h=XXH3_128bits(data,n);
    for(unsigned k=0;k<8;++k) { out[k]=(unsigned char)(h.high64>>(56-8*k)); out[8+k]=(unsigned char)(h.low64>>(56-8*k)); }
}
#endif
// The PC's SetupKey (GameplaySession.cpp) of this match with these controls (an ipPadConfig), to `out`: its length, 0 if the
// Code Menu cannot be read. `key`: its fixed part as a free-for-all without stock control has it.
__attribute__((noinline)) unsigned setupKey(const unsigned char* mm,const unsigned char* rules,const unsigned char* pads,
                                            unsigned char (&key)[133],unsigned char* out) {
    memcpy(key,mm+8,32);
    for(unsigned i=0;i<4;++i) {
        const auto* p=mm+0x98+0x5c*i;
        memcpy(key+32+4*i,p,2);
        memcpy(key+34+4*i,p+4,2);
    }
    memcpy(key+48,pads,48);
    // Fold the active Wii layout into the corresponding unused GC slot, preserving the fixed 48-byte key.
    for(unsigned pad=0;pad<4;++pad) {
        for(unsigned slot=0;slot<4;++slot) {
            if(pads[0xb5+slot]!=pad+4) continue;
            auto digest=XXH3_128bits(pads+0x30+pad*0x21,0x21);
            unsigned char* dest=key+48+12*pad;
            for(unsigned k=0;k<8;++k) dest[k]=digest.high64>>(56-8*k);
            for(unsigned k=0;k<4;++k) dest[8+k]=digest.low64>>(56-8*k);
            break;
        }
    }
    memcpy(key+96,pads+0xb5,4);
    memcpy(key+100,rules,16);
    MenuKey::normalizeSingles(key);
    key[116]=mm[0x29]&32;
    memcpy(key+117,mm+0x30,16);
    const unsigned head=SetupKey::write(key,mm,rules[5]==2,out);
    const int size=MenuKey::read((const unsigned char*)0x804e0000,out+head,1024);
    return size>0?head+size:0;
}
void inspectSetup(const unsigned char* mm,const unsigned char* rules,unsigned persistent) {
    if(!mm || !rules) return;
    unsigned char key[133];
    static unsigned char buffer[SetupKey::Most+1024+5];
    const unsigned size=setupKey(mm,rules,(const unsigned char*)0x805b7480,key,buffer);
    char hex[267];
    for(unsigned i=0;i<266;++i)
        hex[i]="0123456789abcdef"[(key[i/2]>>(i%2?0:4))&15];
    hex[266]=0;
    OSReport("[BO-Wii] setup prefix=%s\n",hex);
    if(size) {
        // Default 120-frame start, countdown input version 2, big endian.
        const unsigned char suffix[]={0,0,0,120,2};
        memcpy(buffer+size,suffix,5);
        auto hash=XXH3_64bits(buffer,size+5);
        if(!room.barrier.local.atS) {
            OSReport("[BO-Wii] frame one persistent=%u\n",persistent);
#ifdef WII_PLAYER
            if(roomsCode::meshOn()) { if(roomsCode::api->meshBarrier(unsigned(hash>>32),unsigned(hash))) replays.start(buffer,size,unsigned(hash>>32),unsigned(hash)); return; }   // 3 or 4 fighters: no heap for rollback
#endif
#ifdef WII_ROLLBACK
            if(rb::match.force!=1) rb::load(); // while both sides still load: a file read here is nobody's wait
#endif
            bool host=room.match.host;
            room.barrier.local.hold=sampleHold();
            if(host) room.haveStart=captureStart();
            if((!host || room.haveStart) &&
               room.barrier.enter(unsigned(hash>>32),unsigned(hash),host)) {
                unsigned start,now;
                asm volatile("mftb %0":"=r"(start));
                do {
                    asm volatile("mftb %0":"=r"(now));
                    unsigned elapsed=(now-start)/60750;
                    if(elapsed>StartMs || room.step(clockMs+elapsed)!=BothLocked) break;
                    if(room.haveStart) break;
                    OSSleepTicks(60750);
                } while(true);
                SAY("[BO-Wii] host sync=%u packets=%u flags=%u names=%u bytes=%u peer=%u mask=%x\n",
                         room.haveStart,room.startPackets,room.startData.flags,room.startData.count,
                         room.startData.used,room.peerStatus.atS,room.parts.mask);
                if(room.haveStart && (host || applyStart())) {
                    auto& barrier=room.barrier;
                    barrier.local.applied=true;
                    room.sent-=50;
                    while(true) {
                        asm volatile("mftb %0":"=r"(now));
                        unsigned elapsed=(now-start)/60750;
                        if(elapsed>StartMs || room.step(clockMs+elapsed)!=BothLocked) break;
                        barrier.observe(room.peerStatus,host,clockMs+elapsed,room.rtt,false);
                        if(barrier.countdown || barrier.mismatch) break;
                        OSSleepTicks(60750);
                    }
                    // A late VI may otherwise run multiple game ticks and
                    // skip frame 119, the only boundary for the first pad.
                    // Pace the countdown too, before enabling network inputs.
                    if(barrier.countdown && !barrier.mismatch) {
                        boDriveGame=1; countdownPads();
#ifdef WII_PLAYER
                        replays.start(buffer,size,unsigned(hash>>32),unsigned(hash));
#endif
                    }
                    SAY("[BO-Wii] countdown=%u\n",barrier.countdown);
                }
            }
        }
        OSReport("[BO-Wii] setup hash=%08x%08x\n",unsigned(hash>>32),unsigned(hash));
    }
    OSReport("[BO-Wii] code bytes=%u\n",size);
    for(unsigned i=0;i<size;i+=96) {
        const unsigned n=size-i<96?size-i:96;
        for(unsigned j=0;j<n;++j) {
            hex[j*2]="0123456789abcdef"[buffer[i+j]>>4];
            hex[j*2+1]="0123456789abcdef"[buffer[i+j]&15];
        }
        hex[n*2]=0;
        OSReport("[BO-Wii] code offset=%u data=%s\n",i,hex);
    }
}
bool traceDesktop() { return cfg.version>=19; }
// The joiner's match loads as soon as the setup is agreed. The host's init block comes once the host has begun its own
// load (a PC: when it is in the match), and only the stage's variant is taken from it: it is due where the stage reads it.
static bool initDue;
static unsigned char initMine[32];       // this Wii's block as the load began: the game changes its own on the way (byte 5)
static void takeInit(unsigned char* init,bool wait) {
    if(!initDue) return;
    if(!room.agreed.haveInit && wait) {
        unsigned start,now;
        asm volatile("mftb %0":"=r"(start));
        for(;;) {
            asm volatile("mftb %0":"=r"(now));
            const unsigned ms=clockMs+(now-start)/60750;
            RoomState state;
#ifdef WII_PLAYER
            if(roomsCode::meshOn()) state=roomsCode::api->meshStep(ms); else
#endif
            state=room.step(ms);
            if(state!=BothLocked || room.agreed.haveInit || ms-clockMs>StartMs) break;
            OSSleepTicks(60750);
        }
        asm volatile("mftb %0":"=r"(now));
        SAY("[BO-Wii] waited %u ms for the host's init\n",(now-start)/60750);
    }
    if(!room.agreed.haveInit && !wait) return;
    initDue=false;
    const bool ok=room.agreed.haveInit && mergeVariant(initMine,room.agreed.init);
    if(ok) init[20]=initMine[20];
#ifdef WII_PLAYER
    if(!ok) { SAY("[BO-Wii] the host's init refused, here=%u\n",room.agreed.haveInit); simulationFailed=true; menu.needsClose=true; }
#endif
    OSReport("[BO-Wii] variant accepted=%u value=%u\n",ok,init[20]);
}
// Keep P+'s file selection in sync even before construction reseeds the RNG.
extern "C" void pponline_pinFile(unsigned char* mm) {
    // The memory a stage asks for besides its file (STEX +0x24): the file goes right below it. The card is read straight
    // to an address on a cache line, and 512 bytes at a time to any other: Pokemon Stadium 2 asks for 0x209767 bytes, and
    // its 1.5 MB took 3 seconds, twice a match.
    unsigned* const more=(unsigned*)0x8053f024;
    if(*(volatile unsigned*)0x8053f000==0x53544558 && (*more&31)) *more=(*more+31)&~31u;
    if(cfg.version<19 || !menu.inRoom || !room.agreed.configured || !mm ||
       mm[26] || mm[27]!=room.agreed.setup.stage) return;
    volatile unsigned char* table=(volatile unsigned char*)0x8053ef80;
    takeInit(mm+8,false);
    if(pinSubstage(table,mm+8,room.seeds[0],true))
        OSReport("[BO-Wii] file stage=%u substage=%u index=%u\n",mm[27],mm[28],room.index);
    else if(!oneFile(table,mm+8)) takeInit(mm+8,true);
}
// Mirror the desktop's second seed at stMelee construction.
void stagingStage(unsigned char* init) {
    if(cfg.version<19 || !menu.inRoom || !room.agreed.configured ||
       !init || init[18] || init[19]!=room.agreed.setup.stage) return;
    // A substage from the session's seed is the host's too: the barrier compares it.
    takeInit(init,!pinSubstage((volatile unsigned char*)0x8053ef80,init,room.seeds[0],false));
    startMemory::prepare(memStart);
    *(volatile unsigned*)0x805a00bc=room.seeds[0];
    *(volatile unsigned*)0x805a0424=room.seeds[1];
    *(volatile unsigned*)0x8059ff58=room.seeds[2];
    pinSubstage((volatile unsigned char*)0x8053ef80,init,room.seeds[0],false);
    const volatile unsigned char* file=(volatile unsigned char*)0x8053f000;
    OSReport("[BO-Wii] construct stage=%u variant=%u STEX=%08x flags=%04x op=%u range=%u picked=%u\n",
        init[19],init[20],*(volatile unsigned*)file,*(volatile unsigned short*)(file+0x14),
        file[0x16],file[0x17],file[-0x7e]);
}
#ifdef WII_PLAYER
// An offline match that is recorded starts as an online one does (offline_replay.inc): playback makes the same start.
void offlineStage(const unsigned (&seeds)[3]) {
    startMemory::prepare(memStart);
    startMemory::begin(memStart);
    *(volatile unsigned*)0x805a00bc=seeds[0];
    *(volatile unsigned*)0x805a0424=seeds[1];
    *(volatile unsigned*)0x8059ff58=seeds[2];
    const unsigned global=*(volatile unsigned*)0x805a00e0,mm=*(volatile unsigned*)(global+8);
    pinSubstage((volatile unsigned char*)0x8053ef80,(unsigned char*)mm+8,seeds[0],false);
}
#endif
void stagingInit(unsigned char* init) {
    if(cfg.version<19 || !menu.inRoom) return;
    // Seed before scene creation as well as taking the validated host
    // counters at simulation start. Stage constructors consume random draws.
    *(volatile unsigned*)0x805a00bc=room.seeds[0];
    *(volatile unsigned*)0x805a0424=room.seeds[1];
    *(volatile unsigned*)0x8059ff58=room.seeds[2];
    // Move surviving tasks before the scene creates this match's objects.
    startMemory::begin(memStart);
    initDue=false;
    if(room.match.host) {
        if(cfg.variant==6 && init[18]==0 && init[19]==33) init[20]=6;
        memcpy(room.init,init,sizeof room.init);
        room.haveInit=true;
    } else {
        initDue=true;
        memcpy(initMine,init,sizeof initMine);
        takeInit(init,false);
    }
}
static bool desktopStart() {
    unsigned start,now;
    asm volatile("mftb %0":"=r"(start));
    Barrier& b=room.barrier;
#ifdef WII_PLAYER
    if(roomsCode::meshOn()) return roomsCode::api->meshGo();
#endif
    if(!room.inputsActive && !room.connectInputs(55+room.index,clockMs)) return false;
    b.local.atStart=true;
    room.sent-=50;
    do {
        asm volatile("mftb %0":"=r"(now));
        unsigned elapsed=(now-start)/60750;
        if(elapsed>StartMs || room.step(clockMs+elapsed)!=BothLocked) break;
        if(b.observe(room.peerStatus,room.match.host,clockMs+elapsed,room.rtt,link1v1.ready())) {
            // The first pad poll is still in this callback. Its clock must
            // include the time already spent at the start barrier.
            clockMs+=elapsed; clockAt=now;
            SAY("[BO-Wii] desktop started ms=%u syncs=%u\n",elapsed,link1v1.syncs);
            return true;
        }
        OSSleepTicks(60750);
    } while(true);
    SAY("[BO-Wii] desktop start failed syncs=%u go=%u at=%u\n",
             link1v1.syncs,room.peerStatus.go,room.peerStatus.atStart);
    return false;
}
static void logState(unsigned game) {
        OSReport("[BO-Wii] state frame=%u rng=%08x,%08x,%08x serial=%08x\n",game,
            *(volatile unsigned*)0x805a00bc,*(volatile unsigned*)0x805a0424,
            *(volatile unsigned*)0x8059ff58,*(volatile unsigned*)0x8059c668);
}
#ifdef WII_PREDICT_TEST
static bool cancelPrediction(unsigned game) {
    activePads=nullptr;
    asm volatile("sync" ::: "memory");
    auto probe=(MatchCapture*)heapCopy;
    if(!probe || !probe->stable(false) || *(volatile unsigned*)0x901812a4!=game) {
        OSReport("[BO-Wii] correction snapshot unavailable frame=%u\n",game);
        return false;
    }
    probe->layout.transfer(false);
    if(!probe->undo.cancelEndpoint(probe->layout.pages[0])) {
#ifdef WII_SPARSE_AUDIT
        OSReport("[BO-Wii] correction restore failed frame=%u reason=%u pending=%u buckets=%u hot=%u\n",
                 game,probe->undo.reason,probe->undo.unresolved,probe->undo.active,probe->undo.hot);
#endif
        return false;
    }
    probe->layout.transfer(true);
    *(volatile unsigned*)(probe->app+0x100)=probe->appFrame;
    bool restored=*(volatile unsigned*)0x901812a4==game-1 && probe->stable(false);
    if(!restored) OSReport("[BO-Wii] correction postcheck failed frame=%u\n",game);
    return restored;
}
#endif
// Every frame here is final once it was played: its checksum goes to the opponent, theirs is
// compared with ours. The PC client ends a game whose checksums differ only if it gets any.
extern "C" { unsigned boCompared,boMismatched,boFirstMismatch; }
static void checkFrame(unsigned f) {
    static struct { unsigned frame,sum; } sums[Link::Window];
    Link& s=link1v1;
    if(!f) { boCompared=boMismatched=boFirstMismatch=0; for(auto& x:sums) x.frame=~0u; return; }
    --f;                                      // GekkoNet saves after a frame is played: this state is frame f-1's
    const unsigned sum=rb::checksum();
    sums[f%Link::Window]={f,sum};
#ifdef WII_PLAYER
    replays.sum(f,sum);
#endif
    if(!s.healthPending) { s.healthFrame=f; s.healthSum=sum; s.healthPending=true; }
    for(Link::Health& h:s.health) {
        if(!h.tag || h.frame>f) continue;
        h.tag=0;
        if(sums[h.frame%Link::Window].frame!=h.frame) continue;
        ++boCompared;
        if(sums[h.frame%Link::Window].sum!=h.sum && !boMismatched++) boFirstMismatch=h.frame;
    }
}
#ifdef WII_PLAYER
static void newMatchEnd();
#endif
void stagingMatch(unsigned game,const unsigned char* mm,const unsigned char* rules) {
    static unsigned tick,last=~0u,hash=2166136261u,waits;
    bool& failed=simulationFailed;
    static Sample latest;
    static unsigned round;
#ifdef WII_PLAYER
    const unsigned roundId=playerRound;
#else
    const unsigned roundId=room.index;
#endif
    if(round!=roundId) {
        round=roundId;
#ifdef WII_PREDICT_TEST
        pendingPad=replaying=false;
        safePorts=0;
#endif
        tick=waits=0; last=~0u; hash=2166136261u; failed=false; playedTicks=0;
#ifdef WII_PLAYER
        newMatchEnd();
#endif
        latest=Sample{};
        repeatMiss=helped=hurt=waitMs=peakMs=waitFrames=0;
    }
    bool desktop=cfg.version>=19;
#ifdef WII_ROLLBACK
    // Called from within a pass: the game is not over in the frame it plays.
    if(drive.on && mm && drive.result.pending && drive.sim<=drive.result.sim) drive.result.pending=false;
#endif
    if(desktop && mm && room.barrier.countdown) return;
    if(desktop && (!room.barrier.countdown || game<120)) {
        if(game==1 && last!=1) {
            // During scene loading the game reports frame 1 before the
            // stage exists, then restarts at 1 after construction. Leave
            // last untouched so the real frame can enter the barrier.
            unsigned persistent=*(volatile unsigned*)0x901812b4;
            if(persistent<=1) return;
            inspectSetup(mm,rules,persistent);
#ifdef WII_PLAYER
            if(!room.barrier.countdown || room.barrier.mismatch) {
                failed=true;
                menu.needsClose=true;
                return;
            }
#endif
        }
        if(room.match.host && !room.haveInit && mm) {
            memcpy(room.init,mm+8,sizeof room.init);
            room.haveInit=true;
            OSReport("[BO-Wii] desktop host init sent\n");
        }
        if(last==~0u) OSReport("[BO-Wii] desktop match frame=%u\n",game);
        last=game;
        return;
    }
#ifdef WII_PREDICT_TEST
    const bool resuming=pendingPad;
    if(resuming) {
        if(game!=last+1 || game!=tick+121) { failed=true; return; }
        --game;
    }
#elif defined(WII_ROLLBACK)
    // This frame's own input is on its way already; frames before it were played again meanwhile.
    const bool resuming=drive.on && drive.prepared;
#else
    constexpr bool resuming=false;
#endif
    if(cfg.version<7 || (last==game && !resuming) || failed) return;
    if(desktop && !room.barrier.started) {
        if(game!=120 || !desktopStart()) {
            SAY("[BO-Wii] start boundary failed game=%u tick=%u\n",game,tick);
            failed=true; return;
        }
        boDriveGame=1;
    }
    if(!boDriveGame) {
        boDriveGame=1;
        *(volatile unsigned*)0x805a00bc=room.seeds[0];
        *(volatile unsigned*)0x805a0424=room.seeds[1];
        *(volatile unsigned*)0x8059ff58=room.seeds[2];
        *(volatile unsigned*)0x8059c668=0x10000;
        OSReport("[BO-Wii] pacing start game=%u\n",game);
    }
    // The first scMelee pass still has the previous menu counter.
    static bool countdown;
    if(game<120) {
        if(!countdown && game>=1) {
            countdown=syncGame(game);
            if(!countdown) { failed=true; SAY("[BO-Wii] barrier mismatch\n"); }
        }
        return;
    }
    if(!countdown && !desktop) return;
    last=game;
#ifdef WII_PLAYER
    if(roomsCode::meshOn()) {
#ifdef WII_LOCAL
        if(!roomsCode::meshRbOn()) auditFrame(tick);         // with rollback: the confirmed ones only (MeshRb checks)
#endif
        const int r=roomsCode::api->meshFrame(tick);
        if(r==1) playedTicks=++tick;
        // A correction ran an earlier frame. Once it catches up, this
        // same game counter must enter meshFrame again for its real pass.
        // Leaving last==game drops that pass at the duplicate-tick guard.
        else if(r==2) last=game-1;
        else if(r<0) failed=true;
        return;
    }
#endif
    auto& stream=link1v1;
    const unsigned first=desktop?0:601, target=first+tick;
    const unsigned port=room.match.localPort-1;
#ifdef WII_ROLLBACK
    // Once a match (drive.log is on from there to rollbackClose): the first tick passes here again and again while
    // it waits for the opponent, and a console whose self-test failed would test itself each time.
    if(!tick && !drive.log) rollbackOpen();
    const bool behind=drive.on?stream.next>target:stream.next!=target;
#else
    const bool behind=stream.next!=target;
#endif
    if(!menu.inRoom || port>1 || !stream.ready() || behind) {
        failed=true; OSReport("[BO-Wii] play session lost\n"); return;
    }
#ifdef WII_ROLLBACK
    // With rollback rb_match.inc sends and compares the checksums of confirmed frames: here only a match that waits.
    static bool waitingMode;
    if(!tick) waitingMode=!drive.on;
#else
    constexpr bool waitingMode=true;
#endif
    if(!resuming && waitingMode) checkFrame(tick);
#ifdef WII_LOCAL
    if(!resuming && waitingMode) auditFrame(tick);           // the bench compares it with the PC's (frame_audit.h)
#endif
    const bool live=cfg.version>=11;

    Link::Pad earlyPad;
    unsigned due;
    asm volatile("mftb %0":"=r"(due));
    bool classic=usingClassic();
    static unsigned lead,profile;
    if(!tick) {
#ifdef WII_GC_AGE_TEST
        age=GcAge{};
        latestSeq=0;
#endif
        // Stock-to-stock fixtures keep their original two-frame delay.
        const auto& who=room.agreed.setup.player;
        // One frame again has time in most 1v1s (docs/wii.md); without rollback none has, and the match waits for every input.
        tunerBegin(tuner,room.timing,desktop && !waitingMode && delaySetting==-2,who[0].kind*256+who[1].kind,waitingMode?0:1);
        if(!desktop) tuner.now=classic?3:2;
        profile=tuner.now;
        lead=desktop?profile-(classic && profile):2;
        OSReport("[BO-Wii] delay setting=%d ping=%u frames=%u lead=%u early=%u\n",
                 delaySetting,unsigned(room.timing.controlMs),profile,lead,unsigned(classic));
    }
    unsigned submission=target+lead;
    bool taken=!resuming && classic && early.take(submission,earlyPad);
    if(taken) ++earlyTaken;
    if(live && !resuming) {
        if(tick==0) {
            gameplayPrediction.reset(suggest::enabled()?suggest::worseCost:nullptr);
            // A GameCube controller's looks go to the peer when it takes them (its "sg"); a Wii controller's
            // input goes early itself (EarlyPass), as on the PC.
#ifdef WII_PLAYER
            suggest::arm(udp,classic?-1:int(padIndex),room.inputs.peerAccepts,first);
#else
            suggest::arm(udp,classic?-1:0,room.inputs.peerAccepts,first);
#endif
        }
        Sample fresh;
        if(sampleLatest(fresh) && fresh.at!=latest.at) {
            if(fresh.pad.data[0x30]!=latest.pad.data[0x30] ||
               fresh.pad.data[0x33]!=latest.pad.data[0x33]) ++changed;
            latest=fresh;
        }
    }
#ifdef WII_GC_AGE_TEST
    unsigned readAt;
    asm volatile("mftb %0":"=r"(readAt)::"memory");
#endif
    unsigned ackMs=0;
    while(stream.submitted<=submission) {
        Link::Pad p={};
        unsigned f=stream.submitted-first;
        if(usingClassic()) p.data[63]=1;
        // The player's own from the first frame, as on the PC. Frame 0 is the game's 120 and it reads input from GO
        // on, its 214: pads kept neutral for 120 frames more took the first 26 of every fight.
        if(live) {
            p=taken?earlyPad:latest.pad;
            p.data[0x39]=p.data[0x3a]=p.data[0x3b]=0;
        } else if(f>=120) {     // a script: A and jump, pressed and let go, and the stick to either side
            unsigned cycle=(f-120+port*17)%60;
            unsigned button=cycle<4?1:cycle>=30 && cycle<33?4:0;
            p.data[2]=p.data[6]=button;
            if(cycle==0 || cycle==30) p.data[14]=p.data[22]=button;
            if(cycle==4 || cycle==33) p.data[18]=cycle==4?1:4;
            p.data[0x30]=cycle<12?(port?65:191):0;
        }
        // A full resend window means we have not seen the ACK yet.
        // Keep the oldest inputs intact and process arriving packets before
        // retrying the same submission. Never discard an unconfirmed pad.
        if(stream.submitted-stream.acked>=Link::Window) {
            unsigned& ms=ackMs;
            OSReport("[BO-Wii] pending ack tick=%u sent=%u ack=%u\n",
                     tick,stream.submitted,stream.acked);
            while(ms<4000 && room.step(clockMs+ms)==BothLocked &&
                  stream.ready() && stream.submitted-stream.acked>=Link::Window) {
                OSSleepTicks(60750);
                unsigned now;
                asm volatile("mftb %0":"=r"(now));
                ms=(now-due)/60750;
            }
            OSReport("[BO-Wii] ack wait tick=%u elapsed=%u ack=%u\n",tick,ms,stream.acked);
        }
        const unsigned at=stream.submitted;
        if(room.state!=BothLocked || !stream.submit(stream.submitted,p)) {
            failed=true;
            OSReport("[BO-Wii] submit failed tick=%u sent=%u ack=%u next=%u received=%u stopped=%u conflict=%u\n",
                     tick,stream.submitted,stream.acked,stream.next,stream.received,stream.stopped,stream.conflict);
            return;
        }
        if(live && !classic) suggest::noteLocalInput(at,latest.at,p.data);
#ifdef WII_GC_AGE_TEST
        if(!classic && live && !resuming && tick>=120) {
            unsigned sent;
            asm volatile("mftb %0":"=r"(sent)::"memory");
            age.record(latestSeq,latest.at,readAt,sent);
        }
#endif
    }
#ifdef WII_ROLLBACK
    // Seven frames past the opponent's last input there is no guess for this one yet: rollbackFrame waits
    // for the next input first. (Asked here, it ended the match.)
    const bool guessNow=!drive.on;
#else
    constexpr bool guessNow=true;
#endif
    if(live && !resuming && guessNow) {

        if(!gameplayPrediction.predict(tick)) {
            failed=true; OSReport("[BO-Wii] prediction mismatch\n"); return;
        }
    }
    // The delay changes between two frames (delay_tuner.h). One more: the next pass sends this pad for two frames; one
    // less: for none. A Wii controller's pad must not be on its way for the next frame already (EarlyPass).
    if(!resuming && profile!=tuner.now && !(classic && early.carry)) {
        SAY("[BO-Wii] delay frames=%u at %u\n",tuner.now,tick);
        lead+=tuner.now-profile; profile=tuner.now;
    } else if(!resuming && classic) early.arm(submission+1,due-fieldTicks/2,profile);
    unsigned start;
    asm volatile("mftb %0":"=r"(start));
    if(ackMs) start=due;
    Link::Pad slots[2];
    unsigned elapsed=ackMs;
#ifdef WII_ROLLBACK
    if(drive.on) {
        drive.prepared=true;
        if(rollbackFrame(tick,port,start)) { drive.prepared=false; playedTicks=++tick; }
        return;
    }
#endif
#ifdef WII_PREDICT_TEST
    // Re-train on each new 300-tick epoch. Leave the final endpoint
    // in each window for cleanup. Only one frame may await confirmation.
    const bool eligible=desktop && tick>=240 && (tick-240)%300<64;
    // A final KO can end the game before the next poll. Confirm all
    // last-stock and final-second inputs before allowing that transition.
    const bool speculate=eligible && safePorts==3 && tick<3540;
    if(eligible && !resuming && room.step(clockMs+elapsed)!=BothLocked) {
        failed=true;
        return;
    }
    const bool needCapture=speculate && target>=stream.received;
    if(eligible && !resuming && (!auditJournal(tick) || !auditFighters(tick,needCapture))) {
        failed=true;
        return;
    }
#else
    constexpr bool eligible=false;
#endif
    do {
        if(room.step(clockMs+elapsed)!=BothLocked || elapsed>4000) {
            failed=true; OSReport("[BO-Wii] play timeout %u room=%u elapsed=%u received=%u stopped=%u conflict=%u\n",tick,unsigned(room.state),elapsed,stream.received,stream.stopped,stream.conflict); return;
        }
        if(stream.consume(target,slots[port],slots[1-port])) break;
#ifdef WII_PREDICT_TEST
        if(needCapture && !resuming && heapCopy && stream.ready() && target>=stream.received) {
            const auto& mine=stream.own[target%Link::Window];
            const auto* guess=gameplayPrediction.predict(tick);
            if(!guess || mine.tag!=target+1 || *(volatile unsigned*)0x805a0040!=0x805bacc0) {
                failed=true;
                return;
            }
            trialSlots[port]=mine.pad;
            memcpy(trialSlots[1-port].data,guess,64);
            Link::sanitize(trialSlots[0]);
            Link::sanitize(trialSlots[1]);
            pendingPad=true;
            asm volatile("sync" ::: "memory");
            activePads=trialSlots;
            *(volatile unsigned char*)0x805bacf4 &= ~8u;
            restoreSlots();
            logState(game);
            OSReport("[BO-Wii] speculative tick=%u received=%u port=%u\n",tick,stream.received,1-port);
            return;
        }
#endif
        if(!elapsed) ++waits;
        OSSleepTicks(60750);
        unsigned now;
        asm volatile("mftb %0":"=r"(now));
        elapsed=(now-start)/60750;
    } while(true);
    if(live) {
        // Control group on exactly the same received frames. Compare raw
        // pad bytes before confirm() advances the last-known remote pad.

        bool repeatWrong=false;
        for(unsigned i=0;i<64;++i)
            if(gameplayPrediction.real.data[i]!=slots[1-port].data[i]) repeatWrong=true;
        int correction=gameplayPrediction.confirm(tick,slots[1-port].data);
        if(correction==-2) { failed=true; OSReport("[BO-Wii] sequence mismatch\n"); return; }
        if(correction>=0) ++misses;
        if(repeatWrong) ++repeatMiss;
        if(repeatWrong && correction<0) ++helped;
        if(!repeatWrong && correction>=0) ++hurt;
        if(elapsed) { ++waitFrames; waitMs+=elapsed; }
        if(elapsed>peakMs) peakMs=elapsed;
        playedTicks=tick+1;
        if(!tick) {
            firstWait=elapsed;
            activePeak=overField=overTwo=0;
        } else {
            if(elapsed>activePeak) activePeak=elapsed;
            if(elapsed>=17) ++overField;
            if(elapsed>=34) ++overTwo;
        }
        if(tick%600==0) {
            if(classic) OSReport("[BO-Wii] ack tick=%u early=%u sent=%u acked=%u\n",
                                  tick,stream.earlyAcks,stream.submitted,stream.acked);
            OSReport("[BO-Wii] waits tick=%u start=%u peakAfterStart=%u atLeast17=%u atLeast34=%u\n",
                     tick,firstWait,activePeak,overField,overTwo);
            if(classic) OSReport("[BO-Wii] early tick=%u used=%u queued=%u\n",tick,earlyTaken,
                                   __atomic_load_n(&earlyQueued,__ATOMIC_ACQUIRE));
            OSReport("[BO-Wii] device tick=%u type=%u error=%u\n",tick,unsigned(latest.pad.data[63]),unsigned(latest.pad.data[56]));
            OSReport("[BO-Wii] control tick=%u repeat=%u helped=%u hurt=%u waited=%u totalMs=%u peakMs=%u\n",
                     tick,repeatMiss,helped,hurt,waitFrames,waitMs,peakMs);
            OSReport("[BO-Wii] samples tick=%u reads=%u changes=%u hints=%u misses=%u sent=%u\n",
                     tick,published,changed,gameplayHints,misses,boSuggest.sent);
        }
    }
    // Read only. In P+ 3.2.1 default staling depends on ftManager.
    // Record the effective flag and first stale penalty across respawns.
    if(desktop && tick%120==0) {
        unsigned manager=*(volatile unsigned*)0x80b87c28;
        unsigned params=*(volatile unsigned*)0x80b88268;
        unsigned table=validRange(params,0x48)?*(volatile unsigned*)(params+0x44):0;
        if(validRange(manager,0x6f) && validRange(table,8))
            OSReport("[BO-Wii] staling tick=%u mode=%u flags=%02x penalty=%08x\n",tick,
                     *(volatile unsigned*)0x804e2194,
                     unsigned(*(volatile unsigned char*)(manager+0x6e)),
                     *(volatile unsigned*)(table+4));
    }
#ifndef WII_PLAYER
    if(desktop && !eligible && (!auditJournal(tick) || !auditFighters(tick))) {
        OSReport("[BO-Wii] journal mismatch tick=%u\n",tick);
        failed=true;
        return;
    }
#endif
    Link::sanitize(slots[0]);
    Link::sanitize(slots[1]);
    if(desktop) for(unsigned i=0;i<2;++i) holdPad(slots[i].data,i,120+tick);
#ifdef WII_PLAYER
    replays.frame(tick,slots,0);
#endif
    auto next=confirmed[tick&1];
    memcpy(next,slots,sizeof(slots));
    asm volatile("sync" ::: "memory");
#ifdef WII_PREDICT_TEST
    if(resuming) {
        // A correct prediction advances into the next poll in this same
        // callback. Its clock must include the time spent awaiting the pad.
        clockMs+=elapsed;
        pendingPad=false;
        for(unsigned i=0;i<64;++i) {
            if(slots[port].data[i]!=trialSlots[port].data[i]) { failed=true; return; }
            if(slots[1-port].data[i]!=trialSlots[1-port].data[i]) replaying=true;
        }
        unsigned dt=0;
        if(replaying) {
            unsigned t,end;
            asm volatile("mftb %0":"=r"(t)::"memory");
            if(!cancelPrediction(game)) {
                OSReport("[BO-Wii] cancel failed tick=%u\n",tick);
                failed=true;
                return;
            }
            asm volatile("mftb %0":"=r"(end)::"memory");
            dt=end-t;
#ifdef WII_PLAYER
            ++liveCorrections;
#endif
        }
        OSReport("[BO-Wii] resolved tick=%u replay=%u ticks=%u\n",tick,unsigned(replaying),dt);
    }
#elif defined(WII_CORRECTION_TEST)
    if(desktop && tick==244 && heapCopy) {
        auto probe=(MatchCapture*)heapCopy;
        if(probe->undo.next!=4 || probe->undo.failed) { failed=true; return; }
        memcpy(trialSlots,next,sizeof(trialSlots));
        auto raw=trialSlots[1-port].data;
        raw[0x30]=raw[0x30]>0 && raw[0x30]<128?191:65;
        raw[2]=raw[6]=raw[14]=raw[22]=1;
        canonical=next;
        asm volatile("sync" ::: "memory");
        activePads=trialSlots;
        OSReport("[BO-Wii] trial begin tick=%u game=%u port=%u\n",tick,game,1-port);
    } else
#endif
    activePads=next;
    // updateGame must read the confirmed slots instead of popping a
    // timing-dependent sample from the low-level controller queue.
    if(*(volatile unsigned*)0x805a0040!=0x805bacc0) {
        failed=true; OSReport("[BO-Wii] pad system mismatch\n"); return;
    }
    *(volatile unsigned char*)0x805bacf4 &= ~8u;
    restoreSlots();
    if(tick%600==0)
        OSReport("[BO-Wii] anchor tick=%u passes=%u\n",tick,restored);
    for(unsigned i=0;i<2;++i) {
        auto p=slots[i].data;
        for(unsigned j=0;j<64;++j) hash=(hash^p[j])*16777619u;
    }
    if(!resuming && (desktop || tick%30==0)) logState(game);
    if(desktop) OSReport("[BO-Wii] confirmed frame=%u hash=%08x\n",tick,hash);
    if(++tick%120==0)
        OSReport("[BO-Wii] play=%u game=%u hash=%08x waits=%u\n",tick,game,hash,waits);
}
#ifdef WII_PLAYER
} namespace OnlineMatch { unsigned endFlags(bool,bool&); void reportEnd(); } namespace wii {
// The end of a match, step for step the PC client's (GameplaySession.cpp, "Match end"): the winner is read from the
// state 19 frames after the game set on both machines, so a second KO in between counts the same for both; a tie goes
// on to sudden death in the same session. Looked at where the PC looks: at the loop top, after the frame `game`.
static struct MatchEnd { int set,tie,clear; unsigned stage; } matchEnd={-1,-1,-1,0};
enum : int { EndAfterGameSet=19 };            // MAX_ROLLBACK_FRAMES + 12
static void newMatchEnd() { matchEnd=MatchEnd{-1,-1,-1,0}; stockTimeout=false; }
#ifdef WII_ROLLBACK
// rb_match.inc: from a tie on until the sudden death runs (the stage is built anew), no frame is guessed.
static bool matchEnding() { return matchEnd.stage==1 || (!matchEnd.stage && matchEnd.tie>=0); }
#endif
static bool matchEnded(int game,bool again) {
    MatchEnd& e=matchEnd;
    const unsigned flags=OnlineMatch::endFlags(e.stage==0,stockTimeout);
    const bool rule=flags&1,tie=rule && (flags&2);
    const int frame=game+1;
    bool over=false;
    if(e.stage==0) {
        if(!tie) e.tie=-1; else if(e.tie<0 || game<e.tie) e.tie=game;
        if(e.tie>=0 && !again && frame>=e.tie+EndAfterGameSet) { e.stage=1; OSReport("[BO-Net] tie at %d: sudden death\n",e.tie); }
        over=rule && !tie;
    } else if(e.stage==1) {
        if(flags&4) e.clear=-1; else if(e.clear<0 || game<e.clear) e.clear=game;
        if(e.clear>=0 && !again && frame>=e.clear+EndAfterGameSet) e.stage=2;
    } else over=rule && (flags&4);
    if(over) { if(e.set<0 || game<e.set) e.set=game; }
    else if(e.set>=0 && game<=e.set) e.set=-1;            // a rollback undid it
    return e.set>=0 && !again && frame>=e.set+EndAfterGameSet;
}
#endif
extern "C" void boLoopTick() {
#ifdef WII_RB_TEST
    if(rbTestTick()) return;
#endif
#ifdef WII_PLAYER
    if(menu.needsClose || simulationFailed) { rollbackClose(); return; }
#endif
    if(!traceDesktop() || !room.barrier.countdown || !menu.inRoom ||
       PPOM::g_block.local.screen!=PPOM::SCREEN_MATCH || desktopFinished) { rollbackClose(); return; }
    unsigned game=*(volatile unsigned*)0x901812a4;
    if(game>=119 && !simulationFailed) {
#ifdef WII_ROLLBACK
        if(!drive.on && !roomsCode::meshRbOn()) rb::waitForFiles(!room.barrier.started);
#endif
#ifdef WII_PLAYER
        // The PC counts the frames it plays. The game's own counter moves only every fourth frame in the slow motion
        // after a game set, so from frame 120 on this is the number of the frame just played.
        if(room.barrier.started) {
            unsigned played=playedTicks;
#ifdef WII_ROLLBACK
            if(drive.on) played=drive.sim+(drive.passing?1:0);
            if(roomsCode::meshRbOn()) played=roomsCode::api->meshPlayed();
#endif
            if(game<119+played) game=119+played;
        }
#ifdef WII_ROLLBACK
        // Frames played again count once they have caught up: then the state is a new frame's.
        const bool mrb=roomsCode::meshRbOn();
        const bool again=mrb?roomsCode::api->meshAgain():drive.on && drive.passing && *rb::api->rerun && drive.sim+1<drive.cur,held=(drive.on || mrb) && drive.result.pending;
#else
        constexpr bool again=false,held=false;
#endif
        if(matchEnded(int(game),again) && !held) {
            OnlineMatch::reportEnd();
            if(desktopFinished) { rollbackClose(); return; }
        }
#endif
#ifdef WII_ROLLBACK
        watchHeaps(game);
        if(drive.on && rollbackTop(game,room.match.localPort-1) && !simulationFailed) return;
        if(mrb && roomsCode::api->meshTop(game) && !simulationFailed) return;
        if(!simulationFailed)
#endif
#ifdef WII_PREDICT_TEST
        replaying=false;
        if(pendingPad) {
            stagingMatch(game+1,nullptr,nullptr);
            if(replaying && !simulationFailed) return;
        }
        if(!simulationFailed)
#elif defined(WII_CORRECTION_TEST)
        if(canonical) {
            boTrialSample(game);
            activePads=nullptr;
            asm volatile("sync" ::: "memory");
            auto probe=(MatchCapture*)heapCopy;
            unsigned begin,end;
            asm volatile("mftb %0":"=r"(begin)::"memory");
            bool ok=game==364 && probe && probe->stable(false) && probe->undo.next==4;
            if(ok) {
                probe->layout.transfer(false);
                ok=probe->undo.cancelEndpoint(probe->layout.pages[0]);
            }
            if(ok) {
                probe->layout.transfer(true);
                *(volatile unsigned*)(probe->app+0x100)=probe->appFrame;
                ok=*(volatile unsigned*)0x901812a4==363 && probe->stable(false);
            }
            asm volatile("mftb %0":"=r"(end)::"memory");
            OSReport("[BO-Wii] trial return game=%u ok=%u ticks=%u\n",game,unsigned(ok),end-begin);
            if(ok) {
                activePads=canonical;
                canonical=nullptr;
                *(volatile unsigned char*)0x805bacf4 &= ~8u;
                restoreSlots();
                return;
            }
            canonical=nullptr;
            simulationFailed=true;
        } else
#endif
        stagingMatch(game+1,nullptr,nullptr);
#ifdef WII_PLAYER
        // The opponent's last packets never came, but the game set itself is confirmed: that is the result, no lost match.
        if(simulationFailed && matchEnd.set>=120 && (roomsCode::meshOn()?roomsCode::api->meshMayEnd():link1v1.next>unsigned(matchEnd.set-120))
#ifdef WII_ROLLBACK
           && (!drive.on || rb::match.fail==Fail::Opponent)
#endif
           ) {
            OSReport("[BO-Net] the end of the game set's banner never came: frame %u\n",game);
            simulationFailed=false;
            rollbackClose();
            OnlineMatch::reportEnd();
            return;
        }
#endif
        if(simulationFailed) {
            rollbackClose();
            releaseAudit();
#ifdef WII_PLAYER
            // Return timing to the engine so the existing disconnect
            // screen can advance and dismiss the match.
            menu.needsClose=true;
            boDriveGame=0;
#else
            // Test runner closes this isolated instance. Never progress
            // a local game following a failed network barrier.
            boDriveGame=2;
#endif
            activePads=nullptr;
            suggestOff();
            OSReport("[BO-Wii] simulation aborted at frame=%u\n",game);
        }
    }
}
#ifdef WII_PLAYER
// ---- what a session of 3 or 4 players borrows (mesh_game.h)
static void meshSleep() { OSSleepTicks(60750); }
static void meshSample(Link::Pad& pad) {
    static Sample latest;
    sampleLatest(latest);
    pad=latest.pad;
    pad.data[0x39]=pad.data[0x3a]=pad.data[0x3b]=0;
}
static void meshCountdown(Link::Pad* four) {
    boDriveGame=1;
    activePads=nullptr;
    asm volatile("sync" ::: "memory");
    activeCount=4;
    asm volatile("sync" ::: "memory");
    activePads=four;
    restoreSlots();
}
static bool meshPlay(Link::Pad* four) {
    if(*(volatile unsigned*)0x805a0040!=0x805bacc0) return false;
    asm volatile("sync" ::: "memory");
    activePads=four;                          // whole, in one store: the pad thread may come at any time
    *(volatile unsigned char*)0x805bacf4 &= ~8u;
    restoreSlots();
    return true;
}
extern "C" { unsigned boMeshCounts[3]; }          // frames compared, mismatched, the first such (the bench reads them)
static unsigned meshSum() { return rb::checksum(); }
static unsigned meshLead(const InputDelay& d,DelayTuner& t,bool rollback) { // 3-4 players: none fits until the match shows that one does
    tunerBegin(t,d,rollback && delaySetting==-2,~0u,0);
    return t.now;
}
static bool meshLoad(unsigned n) {
    resetMatchStats();
    drive.result.pending=false;
    if(rb::match.force==1) { rb::match.reason=200; return false; }
    if(rb::load(n)) {
        drive.log=true; drive.openedMs=clockMs; // its line on the card, as a 1v1's
#ifdef WII_PLAYER
        netCost=NetCost{};
#endif
        return true;
    }
    rb::match.reason=rb::loadError;
    return false;
}
static void meshUnload() { rb::unload(); }
static void meshDeliver() { auto r=drive.result; drive.result.pending=false; rollbackClose(); stagingResult(r.frame,r.stage,r.a,r.b,r.da,r.db); }
static_assert(sizeof(RbPort::Held)==sizeof(drive.result),"the held result's layout");
static const RbPort meshRbPort={&rb::api,meshLoad,meshUnload,OnlineMatch::rolledBack,meshPlay,(RbPort::Held*)&drive.result,meshDeliver,&rb::match,
#ifdef WII_LOCAL
    auditSum
#else
    nullptr
#endif
};
static bool meshSetSeen() { return matchEnd.set>=0; }
static unsigned matchPlayed() { return drive.on?drive.sim+(drive.passing?1:0):playedTicks; }
extern const MatchPort matchPort={clockNow,meshSleep,captureStart,writeStart,sampleHold,meshSample,holdPad,meshCountdown,meshPlay,meshSum,meshLead,
    meshSetSeen,&desktopFinished,boMeshCounts,PPOM::g_block.session.gone,&PPOM::g_block.local.quitLeft,&PPOM::g_block.local.desynced,
    &PPOM::g_block.session.quitPorts,&PPOM::g_block.session.quitStays,&meshRbPort,matchPlayed};
extern HintSink lobbyHints;
void gameTick(unsigned ms) {
#ifdef WII_PLAYER
    replays.tick(ms);
#endif
    lobbyHints=suggest::enabled()?hint:nullptr;
    clockMs=ms;
    room.over=desktopFinished;
    asm volatile("mftb %0":"=r"(clockAt));
#ifdef WII_RB_TEST
    if(rbTestLive()) return;
#endif
    auto& block=PPOM::g_block;
    auto& seat=block.session;
    if(menu.needsClose || simulationFailed || !menu.inRoom) {
        static bool counted;
        if(simulationFailed && !counted) { ++liveFailures; counted=true; }
        if(simulationFailed) menu.needsClose=true;
        rollbackClose();
        activePads=nullptr;
        activeCount=2;
        __atomic_store_n(&unpackFour,false,__ATOMIC_RELAXED);
        suggestOff();
        boDriveGame=0;
        pendingEnd=0;
        desktopFinished=false;
        releaseAudit();
        if(!menu.inRoom && block.local.screen!=PPOM::SCREEN_MATCH) {
            simulationFailed=false;
            counted=false;
            if(seat.state!=PPOM::SS_NONE && !roomsCode::inRoom()) {
                seat.state=PPOM::SS_NONE;
                seat.game=0;
                ++seat.seq;
            }
        }
        return;
    }
    udp=menu.net;
    if(!udp) return;
    if(roomsCode::meshOn()) { if(pendingEnd && roomsCode::api->meshNeutral()) --pendingEnd; }
    else if(pendingEnd && room.state==BothLocked && link1v1.ready()) {
        Link::Pad neutral={};
        if(link1v1.submit(link1v1.submitted,neutral)) --pendingEnd;
    }
    if(desktopFinished) {
        if(block.local.screen==PPOM::SCREEN_MATCH) return;
        // Off the match: the character select's own loads go where the game puts them (a session that plays on, 2v2 or a
        // set, kept placing them in other heaps; the next match sets it again).
        __atomic_store_n(&unpackFour,false,__ATOMIC_RELAXED);
        activePads=nullptr;
        suggestOff();
        boDriveGame=0;
        // Room games, Ranked and 2v2 say whether this session plays another one.
        if(!roomsCode::goesOn()) return;
        if(!Online::inScene("scSelctCharacter") || !(roomsCode::meshOn()?roomsCode::api->meshNext(ms):room.nextGame(ms))) return;
        desktopFinished=false;
        pendingEnd=0;
        gameplayHints=changed=misses=earlyQueued=earlyTaken=0;
        early=EarlyPass{};
    }
    if(room.state!=Present && room.state!=BothLocked) return;
    if(roomsCode::owns()) {
        if(!roomsCode::api->matchTick(ms)) return;
        __atomic_store_n(&unpackFour,roomsCode::meshOn(),__ATOMIC_RELAXED);
        ++playerRound;
        early=EarlyPass{};
        published=0;
        padIndex=block.local.lockPad;
        return;
    }
    const bool direct=menu.requestedMode==Direct;
    if(menu.requestedMode!=Unranked && !direct) return;
    if(seat.game!=room.index+1 || seat.state==PPOM::SS_NONE) {
        unsigned seq=seat.seq+1;
        memset(&seat,0,sizeof seat);
        seat.game=room.index+1;
        seat.seq=seq;
        seat.numPlayers=2;
        menu.fillPlayers(seat);
        seat.mode=direct?PPOM::MODE_DIRECT:PPOM::MODE_UNRANKED;
        seat.state=PPOM::SS_LOBBY;
        seat.lastWinner=255;
        seat.play.anyonePicks=direct;
        seat.players[0].picksStage=seat.players[1].picksStage=direct;
    }
    if(room.state!=BothLocked || seat.state!=PPOM::SS_LOBBY || block.local.lockPad>=8) return;
    if(room.match.host && !room.agreed.configured) {
        unsigned random;
        asm volatile("mftb %0":"=r"(random));
        const Pick& vote=(room.local.stage<65534 && room.remote.stage<65534)
            ? ((random&1)?room.local:room.remote)
            : (room.local.stage<65534?room.local:room.remote);
        // Anyone picks in Direct: 65534 is a pick to come and 65535 the search's lock-in, before it was known who picks
        // (GameplaySession.cpp, MaybeDecideSetup). A random stage is a pick too, drawn by whoever pressed START.
        if(direct && vote.stage>=65534) return;
        static const unsigned char pool[]={1,2,4,5,6,9,12,13,28,31,33,35,45,46};
        unsigned stage=direct?vote.stage:pool[(random>>1)%sizeof(pool)];
        if(!room.configure(room.index?room.agreed.seed:random,stage,direct?vote.asl:0)) return;
    }
    if(!room.agreed.configured) return;        // (the host's init block may come later: takeInit)
    seat.players[0].present=seat.players[1].present=1;
    if(!stageSession(room,seat)) return;
    ++playerRound;
    early=EarlyPass{};
    published=0;
    seat.rules.valid=1;
    seat.rules.style=PPOM::STYLE_STOCK;
    seat.rules.stocks=4;
    seat.rules.timeMinutes=8;
    // Project+ singles, as sent by the PC for Direct and Unranked.
    seat.rules.itemSwitch[1]=4;
    seat.rules.damageRatio=10;
    seat.rules.hazardStages[0]=31;
    seat.rules.teamAttack=1;
    seat.rules.pause=direct;
    padIndex=block.local.lockPad;
}
#else
void stagingTick(unsigned ms) {
    clockMs=ms;
    asm volatile("mftb %0":"=r"(clockAt));
    if(pendingEnd && menu.inRoom && room.state==BothLocked && link1v1.ready()) {
        Link::Pad neutral={};
        if(link1v1.submit(link1v1.submitted,neutral)) --pendingEnd;
    }
    if(!initialized) {
        initialized=true;
        if(!loadFixture()) { OSReport("[BO-Wii] missing loopback fixture\n"); return; }
        udp=startUdp({bridgeIp?bridgeIp:0x7f000001u,43314},bridgeIp?43323:43321+cfg.seat);
        OSReport("[BO-Wii] startup seat=%u udp=%d\n",cfg.seat,udp!=nullptr);
    }
    if(!udp) return;
    if(udp->state()==Failed) { OSReport("[BO-Wii] bind failed\n"); udp=nullptr; return; }
    if(!attached && !menu.opening && !menu.net && !menu.needsClose) {
        id={cfg.uid,cfg.key,cfg.selfCode,cfg.seat?"Blue":"Red",
            "0.1.0","dev",cfg.gameKey};
        const char* relay=cfg.seat?"127.0.0.1:43332":"127.0.0.1:43331";
        bool accepted=menu.connect(*udp,id,((cfg.version>=23 && cfg.version<=26) || cfg.version==3 || cfg.version==4 || (cfg.version>=7 && cfg.version<19 && ((cfg.version-7)&2)))?relay:cfg.seat?"127.0.0.1:43322":"127.0.0.1:43321",ms);
        if(!accepted) { OSReport("[BO-Wii] profile or socket unavailable\n"); udp=nullptr; return; }
    }
    if(!attached && menu.net==udp) {
        attached=true;
        startTime=ms;
        OSReport("[BO-Wii] attached=%d\n",attached);
    }
    if(!attached) return;
    // The Wii disc launcher can still be in its opening movie after
    // eight seconds. Only join once the game can actually enter CSS.
    const unsigned screen=PPOM::g_block.local.screen;
    const bool menuReady=screen==PPOM::SCREEN_MENUS || screen==PPOM::SCREEN_ONLINE_CSS;
    if(!requested && ms-startTime>8000 && menu.ticket==Off && (!bridgeIp || menuReady)) {
#ifdef WII_TRAINING_TEST
        if(cfg.version<19) return;
        const bool direct=cfg.version&1;
        if(!queueInvite(PPOM::g_block.local,direct?Direct:Unranked,direct?cfg.peerCode:nullptr)) {
            OSReport("[BO-Wii] invalid launcher request\n");
            requested=true;
            return;
        }
        OSReport("[BO-Wii] launcher %s requested\n",direct?"Direct":"Unranked");
#else
        PPOM::FindOpponent q={};
        q.mode=!(cfg.version&1)?PPOM::MODE_UNRANKED:PPOM::MODE_DIRECT;
        const char* code=cfg.peerCode;
        for(int i=0;q.mode==PPOM::MODE_DIRECT && code[i];++i) q.code[i]=code[i];
        PPOM::post(PPOM::CMD_FIND_OPPONENT,&q,sizeof(q));
#endif
        requested=true;
    }
#ifndef WII_SPARSE_AUDIT
    if(menu.inRoom && cfg.version<19) exercise(ms);
#endif

#ifdef WII_TRAINING_TEST
    if((cfg.version&1) && menu.inRoom && !menu.needsClose &&
       (room.state==Present || room.state==BothLocked)) {
        auto& session=PPOM::g_block.session;
        if(session.state==PPOM::SS_NONE) {
            session.mode=PPOM::MODE_DIRECT;
            session.state=PPOM::SS_LOBBY;
            session.game=room.index+1;
            session.numPlayers=2;
            session.play.anyonePicks=1;
            session.players[0].picksStage=session.players[1].picksStage=1;
            ++session.seq;
            OSReport("[BO-Wii] Direct lobby entered\n");
        }
    }
    static unsigned trainingState;
    const unsigned status=PPOM::g_block.debug.scratch[5]&0xffffff;
    if(status!=trainingState) {
        trainingState=status;
        OSReport("[BO-Wii] training state=%x screen=%u\n",status,unsigned(screen));
    }
#else
#ifdef WII_HAND_TEST
    // Give the controlled PC opponent a chance to move before auto-lock.
    // No simulated positions. Record only changes decoded from peer state.
    if(menu.inRoom && cfg.version>=19 && room.state==Present && !room.local.ready) {
        static unsigned connectedAt,changes,round=~0u;
        static Pointer previous;
        if(round!=room.index) {
            connectedAt=ms; round=room.index; changes=0; previous={};
            // Join the actual grid before controller input arrives. The
            // regular playback harness waits until both players lock.
            if(!room.index) {
                auto& seat=PPOM::g_block.session;
                seat.mode=(cfg.version&1)?PPOM::MODE_DIRECT:PPOM::MODE_UNRANKED;
                seat.numPlayers=2; seat.game=1; ++seat.seq;
                publish(seat);
            }
        }
        const auto& p=room.remote.hand;
        if(room.visibleHand(ms) && (!previous.on || previous.x!=p.x || previous.y!=p.y)) {
            previous=p;
            OSReport("[BO-Wii] CSS hand sample=%u x=%d y=%d\n",++changes,int(p.x),int(p.y));
        }
        if(ms-connectedAt<(room.index?3900u:4400u)) return;
    }
#endif
    if(menu.inRoom && cfg.version>=19 && room.state==Present && !room.local.ready) {
        room.inputs.hint=hint;
        Pick p={};
        p.ready=true; p.game=room.index+1; p.stage=cfg.stage; p.kind=p.css=3; p.costume=2;
        if(usingClassic()) p.controls[59]=PPOM::PV_WII;
        room.select(p);
        OSReport("[BO-Wii] desktop lobby host=%d port=%u\n",room.match.host,room.match.localPort);
    }
#endif
    if(menu.inRoom && cfg.version>=19) desktopSetup();
    static unsigned lastScreen=~0u;
    auto& block=PPOM::g_block;
    static unsigned cssFrames;
    if(rematch && desktopFinished && !room.index && menu.inRoom &&
       (block.local.screen==PPOM::SCREEN_ONLINE_CSS || block.local.screen==PPOM::SCREEN_ONLINE_BUSY) && room.nextGame(ms)) {
        pendingEnd=cssFrames=0;
        desktopFinished=false;
        gameplayHints=changed=misses=earlyQueued=earlyTaken=0;
        early=EarlyPass{};
        block.session.state=PPOM::SS_LOBBY;
        block.session.game=2;
        ++block.session.seq;
        OSReport("[BO-Wii] rematch game=2\n");
    }
#ifdef WII_TRAINING_TEST
    // A connected grid is BUSY even when the previous round has ended.
    // Require a full second on the real CSS with no armed match.
    static unsigned returned;
    if(desktopFinished && block.session.state==PPOM::SS_LOBBY &&
       !block.session.game && Online::inScene("scSelctCharacter")) {
        if(++returned==60) OSReport("[BO-Wii] postgame grid stable\n");
    } else returned=0;
#endif
    if(cfg.version>=5 && block.session.game && block.session.state==PPOM::SS_LOBBY &&
       block.local.screen==PPOM::SCREEN_ONLINE_CSS &&
#ifdef WII_HAND_TEST
       room.agreed.configured &&
#else
       (!room.index || room.agreed.configured) &&
#endif
       (cfg.version<19 || room.match.host || room.agreed.haveInit) && ++cssFrames==45) {
        block.session.state=PPOM::SS_MATCH_READY;
        ++block.session.seq;
    }
    if(cfg.version>=5 && lastScreen!=block.local.screen) {
        if(lastScreen==PPOM::SCREEN_MATCH) { activePads=nullptr; suggestOff(); boDriveGame=0; }
        lastScreen=block.local.screen;
        OSReport("[BO-Wii] screen=%u frame=%u session=%u\n",lastScreen,block.debug.frames,unsigned(block.session.state));
    }
    static unsigned previous;
    unsigned current=unsigned(menu.ticket)*16+(menu.inRoom?unsigned(room.state)+1:0);
    if(current!=previous) {
        previous=current;
        OSReport("[BO-Wii] ticket=%u room=%d\n",unsigned(menu.ticket),menu.inRoom?int(room.state):-1);
    }
}
#endif
}
#endif
