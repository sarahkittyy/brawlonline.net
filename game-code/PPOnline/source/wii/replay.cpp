// The console's replays: include/wii/replay.h
#ifdef WII_PLAYER
#include "wii/replay.h"
#include "wii/replay_tape.h"
#include "wii/net_game.h"
#include "wii/rooms_api.h"
#include "wii/rb_stats.h"
#include "wii/network.h"
#include "wii/offline_replay.h"
#include "wii/menu_key.h"
#include "wii/rb_check.h"
#include <OS/OSThread.h>
extern "C" { extern unsigned char g_onlineCss; }
namespace OnlineMatch { unsigned endFlags(bool,bool&); bool quitAsked(); }
namespace wii {
void offlineStage(const unsigned (&seeds)[3]);  // staging.cpp
namespace offline { void listPauses(JsonOut& o); }  // offline_replay.inc
unsigned setupKey(const unsigned char* mm,const unsigned char* rules,const unsigned char* pads,unsigned char (&key)[133],unsigned char* out);
namespace rb { void waitForFiles(bool first); } // rb_load.cpp
#include "json_out.inc"
extern const MatchPort matchPort;             // staging.cpp
void hash128(const void* data,unsigned n,unsigned char* out);
Replays replays;
bool pingHidden=false;
namespace {
enum : unsigned {
    NetworkHeap=6,
    Keep=128*1024,                            // of that heap, for whatever else wants it during a match
    StackBytes=16*1024,PieceBytes=16*1024,EndBytes=1536,
    PerPlayer=104*1024,LeastPerPlayer=32*1024 // 8 minutes at 6.75 bytes a frame for two, measured on real games
};
enum State : unsigned char { NoTape,Recording,Ended,Saving };
struct Recorder {
    bool ranked,offline;
    bool on;                                  // switched on, and the card can be written
    State state;
    bool seen;                                // the match was on the screen
    volatile bool done;                       // the thread's last word
    unsigned begunAt,error;
    unsigned char* memory;                    // one block of the Network heap: thread, stack, piece, end, work, tape
    OSThread* thread; unsigned char *stack,*piece,*work; char* end; unsigned endN;
    unsigned players;
    ReplayTape tape;
    unsigned char uid[16];
    char path[256];
    void* file; unsigned held; bool failed;
    unsigned spent,most,wrote,wroteKb;        // time base ticks in frame(), the longest one; the last file's ms and KB
    const Identity* user;
} r;
unsigned ticks() { unsigned t; asm volatile("mftb %0":"=r"(t)::"memory"); return t; }
unsigned word(unsigned a) { return *(volatile unsigned*)a; }

// ---- the card, as player.cpp writeCard: the game's own file functions under gfFileIO's lock
void lock(bool on) { ((void(*)(void*))(on?0x801debb4:0x801dec90))((void*)0x80494910); }
void* open(const char* path,const char* how) { return ((void*(*)(const char*,const char*))0x803ebeb8)(path,how); }
int close(void* f) { return ((int(*)(void*))0x803ebe8c)(f); }
bool there(const char* path) { lock(true); void* f=open(path,"r"); if(f) close(f); lock(false); return f!=nullptr; }
// A game on USB is never written: its driver reports writes as done and drops them.
bool cardWrites() { const unsigned* d=(const unsigned*)0x8041f3b8; return d[5]==0x803ee5d8 && d[6]==0x803ee610; }
// 16 KB at a time: the game's own reads get their turn in between.
bool flush() {
    if(!r.held) return true;
    lock(true);
    const bool ok=((unsigned(*)(const void*,unsigned,unsigned,void*))0x803ebf98)(r.piece,1,r.held,r.file)==r.held;
    lock(false);
    r.wroteKb+=r.held;
    r.held=0;
    return ok;
}
bool sink(void*,const void* data,unsigned n) {
    const unsigned char* p=(const unsigned char*)data;
    while(n) {
        unsigned k=PieceBytes-r.held;
        if(k>n) k=n;
        for(unsigned i=0;i<k;++i) r.piece[r.held+i]=p[i];
        r.held+=k; p+=k; n-=k;
        if(r.held==PieceBytes && !flush()) return false;
    }
    return true;
}
void* save(void*) {
    const unsigned since=ticks();
    r.wroteKb=0;
    ((int(*)(const char*))0x8001be00)("/Brawl Online Replays");           // gfFACreateDir; there already: nothing
    // The same players in the same minute (a runback): the next free name.
    unsigned end=0;
    while(r.path[end]) ++end;
    end-=5;                                                                // ".brep"
    for(unsigned n=2;n<10 && there(r.path);++n) {
        Line l(r.path+end,sizeof r.path-end);
        l.add(" (").num(n).add(").brep");
    }
    lock(true); r.file=open(r.path,"w"); lock(false);
    bool ok=r.file!=nullptr;
    r.error=ok?0:1;
    if(ok) {
        r.held=0;
        ok=r.tape.write(r.uid,r.end,r.endN,r.work,sink,nullptr) && flush();
        lock(true);
        ok=!close(r.file) && ok;
        if(!ok) ((int(*)(const char*))0x803ec200)(r.path);                 // a full card: not half a replay
        lock(false);
        if(!ok) r.error=2;
    }
    r.wrote=(ticks()-since)/60750;
    __atomic_store_n(&r.done,true,__ATOMIC_RELEASE);
    return nullptr;
}
void drop() {
    if(r.memory) ((void(*)(void*))0x8002632c)(r.memory);
    r.memory=nullptr;
    r.state=NoTape;
}

// ---- the texts
void hex(JsonOut& o,const void* data,unsigned n) {
    o.sep(); o.put('"');
    const unsigned char* p=(const unsigned char*)data;
    for(unsigned i=0;i<n;++i) { o.put("0123456789abcdef"[p[i]>>4]); o.put("0123456789abcdef"[p[i]&15]); }
    o.put('"');
}
// The game's UTF-16 as UTF-8, full width letters as plain ones.
void utf8(char* to,unsigned cap,const unsigned short* s,unsigned units) {
    unsigned n=0;
    for(unsigned i=0;i<units && s[i] && n+4<cap;++i) {
        unsigned c=s[i];
        if(c>=0xff01 && c<=0xff5e) c-=0xfee0;
        if(c<0x20 || (c>=0xd800 && c<0xe000)) c='?';
        if(c<0x80) to[n++]=char(c);
        else if(c<0x800) { to[n++]=char(0xc0|c>>6); to[n++]=char(0x80|(c&63)); }
        else { to[n++]=char(0xe0|c>>12); to[n++]=char(0x80|(c>>6&63)); to[n++]=char(0x80|(c&63)); }
    }
    to[n]=0;
}
// What a FAT name takes, and only plain letters: the game's file functions know no others.
void fileName(Line& l,const char* s,unsigned port) {
    char out[17]; unsigned n=0;
    for(;*s && n<16;++s) {
        const char c=*s;
        if(c<32 || c==127) continue;
        bool bad=false;
        for(const char* b="\"*/:<>?\\|";*b;++b) bad=bad || *b==c;
        out[n++]=bad?'_':c;
    }
    while(n && (out[n-1]==' ' || out[n-1]=='.')) --n;
    out[n]=0;
    unsigned from=0;
    while(out[from]==' ') ++from;
    if(out[from]) l.add(out+from); else l.add("P").num(port+1);
}
}
// OSGetTime: 60.75 MHz since 2000, the time the console shows. Divided by hand, the runtime has no 64-bit division.
Clock consoleTime() {
    const unsigned long long t=((unsigned long long(*)())0x801e1b34)();
    unsigned long long left=t; unsigned s=0;
    for(int b=31;b>=0;--b) if(left>>b>=60750000ull) { left-=60750000ull<<b; s|=1u<<b; }
    Clock c;
    c.second=s%60; s/=60; c.minute=s%60; s/=60; c.hour=s%24; s/=24;
    c.year=2000;
    for(;;++c.year) { const unsigned n=c.year%4?365:366; if(s<n) break; s-=n; }           // good until 2100
    static const unsigned char days[]={31,28,31,30,31,30,31,31,30,31,30,31};
    unsigned m=0;
    for(;m<11;++m) { const unsigned n=days[m]+(m==1 && !(c.year%4)); if(s<n) break; s-=n; }
    c.month=m+1; c.day=s+1;
    return c;
}
namespace {
void two(Line& l,unsigned v) { if(v<10) l.add("0"); l.num(v); }

struct Mode { const char *key,*label; };
Mode modeOf(const GameTicket* t,const PPOM::Session& s) {
    switch(t?t->mode:SearchDirect) {
    case SearchRoom: return {"room","Room"};
    case SearchRanked: return {"ranked","Ranked"};
    case SearchTwos: return {"twos","2v2"};
    default: return s.mode==PPOM::MODE_UNRANKED?Mode{"unranked","Unranked"}:Mode{"direct","Direct"};
    }
}
// The memory for a match of these ports, and its tape. False: this game goes without a replay.
bool take(unsigned ports) {
    r.players=0;
    for(unsigned p=0;p<4;++p) r.players+=ports>>p&1;
    const unsigned work=(ReplayTape::WorkFor(r.players)+31)&~31u,threadBytes=(sizeof(OSThread)+31)&~31u;
    const unsigned fixed=threadBytes+StackBytes+PieceBytes+EndBytes+work;
    void* const pool=(void*)((const volatile unsigned*)0x80494958)[4*NetworkHeap+1];
    const unsigned free=pool?((unsigned(*)(void*))0x8002606c)(pool):0;
    if(free<Keep+fixed) return false;
    unsigned tape=(free-Keep-fixed)&~31u;
    if(tape>PerPlayer*r.players) tape=PerPlayer*r.players;
    if(tape<LeastPerPlayer*r.players) return false;
    r.memory=(unsigned char*)((void*(*)(int,unsigned))0x800249e4)(NetworkHeap,fixed+tape);
    if(!r.memory) return false;
    unsigned char* at=r.memory;
    r.thread=(OSThread*)at; at+=threadBytes;
    r.stack=at; at+=StackBytes;
    r.piece=at; at+=PieceBytes;
    r.end=(char*)at; at+=EndBytes;
    r.work=at; at+=work;
    r.tape.begin(at,tape,ports);
    r.seen=r.offline=r.ranked=false; r.spent=r.most=0; r.begunAt=0;
    return true;
}
void startTime(JsonOut& o,const Clock& now) {
    // The console's clock has no time zone: without one the time is whoever's reads it.
    char when[24]; Line w(when,sizeof when);
    w.num(now.year).add("-"); two(w,now.month); w.add("-"); two(w,now.day); w.add("T");
    two(w,now.hour); w.add(":"); two(w,now.minute); w.add(":"); two(w,now.second);
    o.key("startTime").text(when);
}
// "/Brawl Online Replays/2026-10-12 1403 "
void fileStart(Line& f,const Clock& now) {
    f.add("/Brawl Online Replays/").num(now.year).add("-"); two(f,now.month); f.add("-"); two(f,now.day); f.add(" ");
    two(f,now.hour); two(f,now.minute); f.add(" ");
}
void buildAndStart(JsonOut& o) {
    char version[40]; Line v(version,sizeof version); v.add("Wii ").add(r.user->version);
    o.key("build").open('{').key("dolphin").text(version);
    o.raw(",\"sim\":4,\"game\":\"RSBE01\",\"revision\":2,\"pplus\":\"v3.2.1\"},\"session\":{\"startFrame\":120}}");
    // Every text is filled up to a whole word: the frames behind them are read and written by words.
    while(o.n&3) o.put(' ');
}
void playerText(JsonOut& o,const unsigned char* mm,unsigned p,const char* uid,const char* name,const char* code) {
    const unsigned char* pl=mm+0x98+0x5c*p;
    o.open('{').num("port",p+1).key("uid").text(uid).key("displayName").text(name).key("connectCode").text(code);
    o.num("characterId",pl[0]).key("character").text(roomsCode::api->characterName(pl[0])).num("costume",pl[5]);
    if(pl[1]==1) o.num("cpu",pl[0x1f]);
    o.key("teamId");
    if(mm[0x13]) o.num(pl[11]); else o.null();
    o.close('}');
}
// The end of the file's name: "Alice (Fox) vs Bob (Marth).brep", offline "P1 (Fox) vs CPU (Marth).brep", teams with " + ".
void fighters(Line& f,const unsigned char* mm,unsigned ports) {
    bool any=false;
    for(unsigned side=0;side<4;++side) {
        bool mate=false;
        for(unsigned p=0;p<4;++p) {
            const unsigned char* pl=mm+0x98+0x5c*p;
            if(!(ports>>p&1) || (mm[0x13]?pl[11]&3u:p)!=side) continue;
            f.add(mate?" + ":any?" vs ":"");
            any=mate=true;
            if(!r.offline) {
                char name[52];
                utf8(name,sizeof name,PPOM::g_block.session.players[p].name,PPOM::NAME_LEN);
                fileName(f,name,p);
            } else if(pl[1]) f.add("CPU");
            else f.add("P").num(p+1);
            f.add(" (").add(roomsCode::api->characterName(pl[0])).add(")");
        }
    }
    Line(r.path+f.n,sizeof r.path-f.n).add(".brep");
}
bool tasks(JsonOut& o,const StartData& d) {
    o.key("tasks").open('[');
    unsigned c=0;
    for(unsigned list=0;list<71;++list) {
        o.open('[');
        for(;;) {
            if(c>=d.used) return false;
            unsigned k=(unsigned char)d.names[c++];
            if(k==255) break;
            if(k>48 || c+k>d.used) return false;
            o.sep(); o.put('"'); while(k--) o.put(d.names[c++]); o.put('"');       // checked when they came (setup.cpp)
        }
        o.close(']');
    }
    o.close(']');
    return true;
}
void sync(JsonOut& o,const StartData& d) {
    o.key("sync").open('{').key("game_frame"); hex(o,d.frame,24);
    o.num("app",d.app).num("serial",d.serial).key("rng").open('[').num(d.rng[0]).num(d.rng[1]).num(d.rng[2]).close(']');
    if(d.positions) { o.key("start_pos").open('['); for(unsigned x:d.points) o.num(x); o.close(']'); }
    o.close('}');
}
const unsigned char* modeMelee() {
    const unsigned global=word(0x805a00e0);
    if(global<0x80004000 || (global&3)) return nullptr;
    const unsigned mm=word(global+8);
    return mm>=0x80004000 && !(mm&3)?(const unsigned char*)mm:nullptr;
}
}

void Replays::begin(const Identity& user) {
    if(r.user) return;
    r.user=&user;
    r.on=cardWrites() && !there("/Project+/pf/plugins/bo-noreplay.bin");  // the app's Preferences (wii/app/preferences.h)
    pingHidden=there("/Project+/pf/plugins/bo-noping.bin");                // and its Show Ping
}
void Replays::start(const unsigned char* key,unsigned n,unsigned hi,unsigned lo) {
    if(r.state==Recording) drop();
    // The last game's file still on its way to a very slow card: this game goes without, rather than wait for it.
    if(!r.on || !roomsCode::api || r.state!=NoTape) return;
    const PPOM::Session& s=PPOM::g_block.session;
    const Lobby& l=room;
    const bool many=roomsCode::meshOn();
    const MeshRoom& mesh=roomsCode::api->meshGame->s;
    const GameTicket* const ticket=gameTicket();              // of a room, Ranked or 2v2 only
    const unsigned char* mm=modeMelee();
    if(!mm) return;
    unsigned ports=3;
    if(many) { ports=0; for(unsigned p=0;p<4;++p) ports|=unsigned(mesh.setup.port[p].present)<<p; }
    const unsigned local=many?mesh.local:l.match.localPort-1,decider=many?mesh.host:l.match.host?local:1-local;
    if(local>3 || !(ports>>local&1)) return;
    if(!take(ports)) return;
    r.ranked=ticket && ticket->mode==SearchRanked;

    const Mode mode=modeOf(ticket,s);
    const unsigned game=s.game?s.game:l.index+1;
    const Clock now=consoleTime();
    char name[52],code[28];
    const char* const match=ticket?ticket->id:l.match.id;
    {
        unsigned room; char* to=r.tape.text(room);
        JsonOut o(to,room);
        o.open('{').num("v",1);
        startTime(o,now);
        o.key("mode").text(mode.key).key("matchId").text(match);
        o.num("gameIndex",game).num("sessionGame",l.index+1).key("isTeams").flag(s.teams!=0);
        o.num("stageId",l.agreed.setup.stage).num("asl",l.agreed.setup.asl).key("players").open('[');
        for(unsigned p=0;p<4;++p) {
            if(!(ports>>p&1)) continue;
            utf8(name,sizeof name,s.players[p].name,PPOM::NAME_LEN);
            utf8(code,sizeof code,s.players[p].code,PPOM::CODE_LEN);
            // Direct and Unranked are not told who the other player is beyond their name and code.
            const char* uid=p==local?r.user->uid:ticket?ticket->player[p].uid:"";
            playerText(o,mm,p,uid,name,code);
        }
        o.close(']').key("recorder").open('{').num("port",local+1).key("role").text(decider==local?"host":"joiner").close('}');
        buildAndStart(o);
        if(!o.ok()) return drop();
        r.tape.keep(o.n);
    }
    {
        const StartData& d=l.startData;
        const unsigned char* init=many?mesh.init:l.match.host?l.init:l.agreed.init;
        unsigned room; char* to=r.tape.text(room);
        JsonOut o(to,room);
        o.open('{').num("v",1).num("sim",4).num("start_frame",120).num("match_index",l.index);
        o.num("seed",l.agreed.seed).key("init"); hex(o,init,32);
        o.key("setup_key"); hex(o,key,n);
        const unsigned hash[2]={hi,lo};
        o.key("setup_hash"); hex(o,hash,8);
        o.num("ports",ports).num("local_slot",local).num("host_slot",decider);
        sync(o,d);
        if(!tasks(o,d)) return drop();
        o.key("sync_task_order").flag(true).key("gone").flag(r.players>2);
        o.key("holds").open('['); for(unsigned h:d.holds) o.num(d.haveHolds?h:0); o.close(']');
        // Playback compares only these: the frames f with (f+1) divisible by it.
        o.num("sums_every",ReplayTape::Every);
        o.key("session"); hex(o,&s,sizeof s);
        o.close('}');
        while(o.n&3) o.put(' ');
        if(!o.ok()) return drop();
        r.tape.keep(o.n);
    }
    // The game's id, the same in every player's file of it (GameplaySession.cpp, BeginReplay). Put together where the frames go later.
    {
        unsigned room; unsigned char* to=(unsigned char*)r.tape.text(room);
        const unsigned id=length(match);
        if(room<id+12+n) return drop();
        for(unsigned i=0;i<id;++i) to[i]=(unsigned char)match[i];
        const unsigned v[3]={ticket && ticket->mode==SearchRoom?l.index+1:game,l.agreed.seed,l.index};
        for(unsigned i=0;i<12;++i) to[id+i]=(unsigned char)(v[i>>2]>>8*(i&3));
        for(unsigned i=0;i<n;++i) to[id+12+i]=key[i];
        hash128(to,id+12+n,r.uid);
    }
    // "2026-10-12 1403 Ranked G2 - Alice (Fox) vs Bob (Marth).brep"
    Line f(r.path,sizeof r.path-8);
    fileStart(f,now);
    f.add(mode.label).add(" G").num(game).add(" - ");
    fighters(f,mm,ports);
    r.state=Recording;
}
void Replays::frame(unsigned f,const void* pads,unsigned gone) {
    if(r.state!=Recording) return;
    const unsigned t=ticks();
    if(f!=r.tape.frames) { if(f>r.tape.frames) r.tape.full=true; return; }   // never a hole: it would play on wrongly
    r.tape.frame(pads,gone);
    const unsigned took=ticks()-t;
    r.spent+=took;
    if(took>r.most) r.most=took;
}
void Replays::sum(unsigned after,unsigned value) { if(r.state==Recording) r.tape.sum(after,value); }

namespace {
void finish(const char* method,const GameEnd64* e,int gameSet) {
    ReplayTape& t=r.tape;
    if(!t.frames) return drop();              // it ended in the countdown
    JsonOut o(r.end,EndBytes);
    const int last=int(t.frames)-1;
    o.open('{').key("endMethod").text(method).key("gameSetFrame").num(gameSet).key("firstFrame").num(0).key("lastFrame").num(last);
    o.key("finalFrame").num(last).key("complete").flag(!t.full).key("winnerPort");
    if(e && e->winner<4) o.num(e->winner+1); else if(e && e->winner==0xfe) o.text("draw"); else o.null();
    if(e && e->quitter<4) o.key("quitterPort").num(e->quitter+1);
    o.key("players").open('[');
    if(e) for(unsigned p=0;p<4;++p) {
        if(!(t.ports>>p&1)) continue;
        const float d=e->damage[p]>0 && e->damage[p]<10000?e->damage[p]:0;
        const unsigned c=unsigned(d*100+.5f);
        o.open('{').key("port").num(p+1).key("stocks").num(e->stocks[p]).key("damage").num(c/100);
        o.put('.'); o.put(char('0'+c/10%10)); o.put(char('0'+c%10));
        if(e->place[p]) o.key("place").num(e->place[p]);
        o.key("isWinner").flag(e->winner==p).close('}');
    }
    o.close(']');
    if(r.offline) offline::listPauses(o);
    else {
        const rb::Match& m=*matchPort.rb->match;
        o.key("rollbacks").num(m.rollbacks).key("maxRollback").num(m.deepest).key("desyncs").num(m.desyncs);
    }
    // What the recording itself cost, for docs/wii.md: nanoseconds a frame, the longest one, KB of memory used, and the
    // milliseconds and KB of the file written before this one.
    o.key("recorder").open('{').key("ns").num(r.spent*33/2/t.frames).key("nsMost").num(r.most*33/2);
    o.key("kb").num(t.used()>>10).key("lastWriteMs").num(r.wrote).key("lastWriteKb").num(r.wroteKb>>10).close('}').close('}');
    if(!o.ok()) return drop();
    r.endN=o.n;
    r.state=Ended;
}
}
#include "offline_replay.inc"
void Replays::end(unsigned game,bool timedOut) {
    if(r.state!=Recording) return;
    const PPOM::Session& s=PPOM::g_block.session;
    GameEnd64 e={};
    e.quitter=0xff;
    roomsCode::api->readResult(e,timedOut);
    const char* method="game";
    if(s.quitBy>=1 && s.quitBy<=4) {
        method=s.quitRunback?"runback":"quit";
        e.quitter=(unsigned char)(s.quitBy-1);
        e.winner=r.ranked && s.quitBy<=2?(unsigned char)(2-s.quitBy):0xff;
    }
    finish(method,&e,int(game)-120);
}
void Replays::tick(unsigned ms) {
    if(r.state==NoTape) return;
    const PPOM::Local& local=PPOM::g_block.local;
    const bool playing=local.screen==PPOM::SCREEN_MATCH;
    if(r.state==Recording) {
        if(!r.begunAt) r.begunAt=ms|1;
        r.seen=r.seen || playing;
        if(playing || (!r.seen && ms-r.begunAt<5000)) return;
        if(r.offline) { offlineGone(); return; }
        // The match is gone and nobody said how it ended.
        finish(local.desynced || room.peerDesync?"desync":local.quitLeft?"quit-left":"disconnect",nullptr,-1);
        return;
    }
    if(r.state==Ended) {
        if(playing) return;
        r.done=false;
        r.state=Saving;
        if(!OSCreateThread(r.thread,save,nullptr,r.stack+StackBytes,StackBytes,24,0)) { netNote("replay thread",0); drop(); return; }
        OSResumeThread(r.thread);
        return;
    }
    if(!__atomic_load_n(&r.done,__ATOMIC_ACQUIRE)) return;
    OSJoinThread(r.thread,nullptr);
    if(r.error) netNote("replay",int(r.error));
#ifdef WII_LOCAL
    ((void(*)(const char*,...))0x801d8600)("[BO-Replay] error %u, %u KB in %u ms: %s\n",r.error,r.wroteKb>>10,r.wrote,r.path);
#endif
    drop();
}
}
#endif
