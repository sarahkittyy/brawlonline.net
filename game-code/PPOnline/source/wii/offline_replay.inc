// Replays of offline matches (docs/wii.md, "Replays"; docs/design/replays.md, "Offline games"), included by replay.cpp.
// A match of the game's own Versus and Special Versus is played as it is: nothing of its input or its speed changes.
//   Its stage is made: the random numbers and the free memory are set as an online match's, which playback does too.
//   Its first frame: the setup as the game made it. The countdown: the pads the game read.
//   From frame 120 on each of the game's steps is a frame of the tape (a late console runs several in one go).
namespace offline {
namespace {
using Byte=unsigned char;
enum Phase : Byte { Idle,Seeded,Countdown,Running,Over };
enum : unsigned { Start=120,From=2,Rows=Start-From,MeleeBytes=0x320,RuleBytes=0x20,PadBytes=0xb9,KeyMost=1400,
                  Players=0x98,PlayerBytes=0x5c,After=19 };           // After: END_AFTER_GAME_SET
Phase phase;
unsigned seed,rows,next,key,ports,humans;
int gameSet,tie,clear; unsigned deathStage; bool quit;
unsigned played,pauses,pause[24][2];        // the frames the game had played; its pauses: the first frame that stood still, and how many
// Until the tape begins these are at the end of its memory: the first match frames come long after them.
struct Early { Byte mm[MeleeBytes],rule[RuleBytes],pads[PadBytes],key[KeyMost],row[Rows][4][64]; };
Early* early() { return (Early*)(r.tape.buf+r.tape.cap-((sizeof(Early)+3)&~3u)); }

const Byte* global(unsigned at) {
    const unsigned g=word(0x805a00e0);
    if(g<0x80004000 || (g&3)) return nullptr;
    const unsigned p=word(g+at);
    return p>=0x80004000 && !(p&3)?(const Byte*)p:nullptr;
}
bool same(const char* a,const char* b) { while(*a && *a==*b) { ++a; ++b; } return *a==*b; }
// The game's own Versus or Special Versus; its training, events and the rest are no matches of players.
bool versus() {
    const unsigned manager=word(0x805a0060),sequence=manager?word(manager+0x10):0,name=sequence?word(sequence):0;
    return name && (same((const char*)name,"sqVsMelee") || same((const char*)name,"sqSpMelee"));
}
bool branch(unsigned at) { return word(at)>>26==18; }
void copy(Byte* to,const Byte* from,unsigned n) { while(n--) *to++=*from++; }
const Byte* player(const Byte* mm,unsigned p) { return mm+Players+PlayerBytes*p; }

// The pads this step is played with, each from its player's own controller, 64 bytes by in-game port. A CPU's is unplugged.
void readPads(Byte (&to)[4][64]) {
    const Byte *mm=modeMelee(),*pads=(const Byte*)(word(0x805a0040)+0x244);
    for(unsigned p=0;p<4;++p) {
        Byte* d=to[p];
        for(unsigned i=0;i<64;++i) d[i]=0;
        d[0x38]=0xff;
        const unsigned c=mm?player(mm,p)[7]:0;
        if(!(humans>>p&1) || c<1 || c>8) continue;
        copy(d,pads+64*(c-1),64);
        const bool wii=c>4,says=!d[60] && !d[61] && !d[62] && d[63]>=1 && d[63]<=3;
        if(wii!=says) { d[60]=d[61]=d[62]=0; d[63]=wii?2:0; }
    }
}

// The PC's OfflineSetupKey (GameplaySession.cpp): each player's controls are at their port's own pad.
unsigned add(Byte* out,unsigned n,const Byte* from,unsigned count) { copy(out+n,from,count); return n+count; }
unsigned offlineKey(const Byte* mm,const Byte* rule,const Byte* cfg,Byte* out) {
    Byte own[PadBytes]={},fixed[133];
    for(unsigned p=0;p<4;++p) {
        own[0xb5+p]=Byte(p);
        const unsigned c=player(mm,p)[1]?0:player(mm,p)[7];
        if(c>=1 && c<=4) copy(own+12*p,cfg+12*(c-1),12);
        else if(c>4 && c<=8) { copy(own+48+33*p,cfg+48+33*(c-5),33); own[0xb5+p]=Byte(4+p); }
    }
    unsigned n=setupKey(mm,rule,own,fixed,out);
    bool special=false;
    for(unsigned i=0x18;i<0x20;++i) special=special || rule[i];
    if(!n || !special) return n;
    n=add(out,n,rule+0x18,8);
    for(unsigned p=0;p<4;++p) {
        const Byte* pl=player(mm,p);
        out[n++]=pl[0x1b]&~0x40;
        n=add(out,n,pl+0x1c,1); n=add(out,n,pl+0x22,4); n=add(out,n,pl+0x3c,8); n=add(out,n,pl+0x48,4);
    }
    return add(out,n,mm+0x50,4);
}

// The match's first frame. False: it is not recorded (no room, the last one is still being written, P+'s All-Star).
bool begin() {
    const Byte *mm=modeMelee(),*rule=global(0x1c),*pads=(const Byte*)0x805b7480;
    if(!mm || !rule || r.state!=NoTape || (rule[0x1f]==2 && branch(0x806df23c)) || !matchPort.capture()) return false;
    ports=humans=0;
    for(unsigned p=0;p<4;++p) {
        const unsigned state=player(mm,p)[1];
        ports|=unsigned(state<2)<<p; humans|=unsigned(!state)<<p;
    }
    if(!ports || !take(ports)) return false;
    if(r.tape.cap<sizeof(Early)+16*1024) { drop(); return false; }
    Early& e=*early();
    copy(e.mm,mm,MeleeBytes); copy(e.rule,rule,RuleBytes); copy(e.pads,pads,PadBytes);
    key=offlineKey(mm,rule,pads,e.key);
    if(!key) { drop(); return false; }
    rows=next=0; gameSet=tie=clear=-1; deathStage=0; quit=false;
    r.offline=true;
    return true;
}

bool alike(const Byte* a,const Byte* b,unsigned n) { while(n--) if(*a++!=*b++) return false; return true; }
// Frame 120: everything before the first frame of the tape becomes its two texts.
void countdown(JsonOut& o,const Early& e) {
    o.key("countdown").open('[');
    for(unsigned p=0;p<4;++p) {
        o.open('[');
        for(unsigned at=0;at<rows;) {
            unsigned n=1;
            while(at+n<rows && alike(e.row[at][p],e.row[at+n][p],64)) ++n;
            // Only the sticks and the triggers when the rest is the last one's (OfflineMatch.cpp).
            const bool sticks=at && alike(e.row[at][p],e.row[at-1][p],48);
            o.num(n); hex(o,e.row[at][p]+(sticks?48:0),sticks?16:64);
            at+=n;
        }
        o.close(']');
    }
    o.close(']');
}
unsigned held(const Early& e,unsigned row,unsigned p) { return (e.row[row][p][2]<<8|e.row[row][p][3])&0x0f7f; }   // HOLD_BUTTONS
bool texts() {
    const Early& e=*early();
    const Byte* mm=e.mm;
    const unsigned stage=mm[0x1a]<<8|mm[0x1b];
    // (As the card's own button layouts of the stages: P+'s, when its hook is there.)
    const unsigned asl=branch(0x800b99fc)?*(const volatile unsigned short*)0x800b9ea2:0;
    const Clock now=consoleTime();
    {
        unsigned room; char* to=r.tape.text(room);
        JsonOut o(to,room-sizeof(Early)-4);
        o.open('{').num("v",1);
        startTime(o,now);
        o.raw(",\"mode\":\"offline\",\"matchId\":\"\",\"gameIndex\":1,\"sessionGame\":1"); o.key("isTeams").flag(mm[0x13]!=0);
        o.num("stageId",stage).num("asl",asl).key("players").open('[');
        for(unsigned p=0;p<4;++p) {
            if(!(ports>>p&1)) continue;
            playerText(o,mm,p,"","","");
        }
        o.close(']');
        buildAndStart(o);
        if(!o.ok()) return false;
        r.tape.keep(o.n);
    }
    {
        unsigned room; char* to=r.tape.text(room);
        JsonOut o(to,room-sizeof(Early)-4);
        unsigned local=0;
        while(local<3 && !((humans?humans:ports)>>local&1)) ++local;
        o.open('{').num("v",1).num("sim",4).num("start_frame",Start).num("match_index",0);
        o.num("seed",seed).key("init"); hex(o,mm+8,32);
        o.num("item_marks",mm[0x62]&0xc0).key("setup_key"); hex(o,e.key,key);
        o.num("ports",ports).num("local_slot",local).num("host_slot",local);
        sync(o,wii::room.startData);
        if(!tasks(o,wii::room.startData)) return false;
        o.raw(",\"sync_task_order\":true,\"gone\":false,\"holds\":[0,0,0,0]");
        o.num("sums_every",ReplayTape::Every);
        // The countdown's buttons as an online match's file has them, for the Training Mode: by port the buttons and for how
        // many frames (GameplaySession.cpp CountdownRuns).
        o.raw(",\"cd\":{\"from\":2,\"a\":["); o.comma=false;
        for(unsigned p=0;p<4;++p) {
            o.open('[');
            for(unsigned at=0;at<rows;) {
                const unsigned b=held(e,at,p);
                unsigned n=1;
                while(at+n<rows && held(e,at+n,p)==b) ++n;
                o.num(b).num(n);
                at+=n;
            }
            o.close(']');
        }
        o.raw("]},\"offline\":{\"mm\":"); o.comma=false; hex(o,mm,MeleeBytes);
        o.key("rule"); hex(o,e.rule,RuleBytes);
        o.key("pads"); hex(o,e.pads,PadBytes);
        Byte alts[4];
        for(unsigned p=0;p<4;++p) { const Byte file=player(mm,p)[5]; alts[p]=file==62?1:file==61?2:0; }   // P+'s AltZ, AltR
        o.key("alts"); hex(o,alts,4);
        o.num("asl",asl);
        const Byte* record=global(0x24);
        if(record && !(record[0x838]&0x80)) o.raw(",\"standard\":true");
        o.key("clock"); hex(o,PPOM::g_block.skins.stageTime,8);
        countdown(o,e);
        o.close('}').close('}');
        while(o.n&3) o.put(' ');
        if(!o.ok()) return false;
        r.tape.keep(o.n);
    }
    const unsigned id[4]={seed,ticks(),word(0x901812b4),unsigned(now.second)};
    hash128(id,sizeof id,r.uid);
    // "2026-10-12 1403 Offline - P1 (Fox) vs CPU (Marth).brep"
    Line f(r.path,sizeof r.path-8);
    fileStart(f,now);
    f.add("Offline - ");
    fighters(f,mm,ports);
    return true;
}

// How it ended: each side's stocks, then its damage; on the clock the places the game gave.
void result(GameEnd64& e) {
    const Byte *mm=modeMelee(),*info=global(0x18);
    e.winner=0xff; e.quitter=0xff;
    const unsigned entries=word(0x80624780),count=word(0x80624784);
    if(!mm || entries<0x80004000 || count>9) return;
    const bool clock=mm[9]>>5!=1;
    unsigned seen=0; Byte score[4]={};
    for(unsigned k=0;k<count;++k) {
        const unsigned at=entries+0x244*k,port=word(at+0x58),owner=word(at+0x28);
        if(port>3 || word(at+4)==~0u || owner<0x80004000 || !(ports>>port&1) || (seen>>port&1)) continue;
        const unsigned data=word(owner);
        if(data<0x80004000) continue;
        seen|=1u<<port;
        e.present[port]=true;
        e.stocks[port]=short(word(data+0x34));
        e.damage[port]=*(const float*)(data+0x24);
        if(clock && info && info[0x24+0x2ac*port+0x0e]<4) score[port]=Byte(info[0x24+0x2ac*port+0x0e]+1);
    }
    // One number a side, more is better: its stocks, then its damage (in tenths); on the clock its best player's place.
    int value[4]={}; Byte of[4]; unsigned sides=0;
    for(unsigned p=0;p<4;++p) {
        of[p]=mm[0x13]?player(mm,p)[11]&3:Byte(p);
        if(!(seen>>p&1)) continue;
        int& v=value[of[p]];
        sides|=1u<<of[p];
        if(score[p]) { const int place=(8-score[p])<<28>>1; if(place>v) v=place; }
        else v+=((e.stocks[p]>0?e.stocks[p]:0)<<16)-int(e.damage[p]*10);
    }
    unsigned firsts=0;
    for(unsigned p=4;p--;) {
        if(!(seen>>p&1)) continue;
        unsigned better=1;
        for(unsigned t=0;t<4;++t) better+=(sides>>t&1) && value[t]>value[of[p]];
        e.place[p]=Byte(better);
        if(better==1) { firsts|=1u<<of[p]; e.winner=Byte(p); }
    }
    if(firsts&(firsts-1)) e.winner=0xfe;
}
void over(const char* method) {
    phase=Over;
    GameEnd64 e={};
    result(e);
    if(quit || gameSet<0) { e.winner=0xff; for(Byte& p:e.place) p=0; }       // given up: nobody won
    finish(method,&e,gameSet);
}
// The state after the newest frame: its checksum, and whether the match ended with it (GameplaySession.cpp OfflineFrame).
void follow() {
    const int f=int(next)-1;
    // A pause: the game's own count of frames stands still. Its Training Mode copy is made without them (the launcher).
    const unsigned game=*(volatile unsigned*)0x901812a4;
    if(game==played) {
        if(pauses && pause[pauses-1][0]+pause[pauses-1][1]==unsigned(f)) ++pause[pauses-1][1];
        else if(pauses<24) { pause[pauses][0]=unsigned(f); pause[pauses++][1]=1; }
    }
    played=game;
    if((next&(ReplayTape::Every-1))==0) r.tape.sum(unsigned(f),rb::checksum());
    bool unused,end=false;
    const unsigned flags=OnlineMatch::endFlags(false,unused);
    const bool rule=flags&1,even=rule && (flags&2);
    if(!deathStage) {
        if(!even) tie=-1; else if(tie<0) tie=f;
        if(tie>=0 && int(next)>=tie+After) deathStage=1;
        end=rule && !even;
    } else if(deathStage==1) {
        if(flags&4) clear=-1; else if(clear<0) clear=f;
        if(clear>=0 && int(next)>=clear+After) deathStage=2;
    } else end=rule && (flags&4);
    const bool left=!end && OnlineMatch::quitAsked();
    if((end || left) && gameSet<0) { gameSet=f; quit=left; }
    if(gameSet>=0 && int(next)>=gameSet+After) over(quit?"quit":"game");
}
}
void listPauses(JsonOut& o) {
    o.key("pauses").open('[');
    for(unsigned i=0;i<pauses;++i) o.open('[').num(pause[i][0]).num(pause[i][1]).close(']');
    o.close(']');
}
void stage() {
    if(phase==Running && (tie>=0 || deathStage)) return;                     // a sudden death makes it again
    if(r.state==Recording && r.offline) over("stopped");
    phase=Idle;
    const Byte* mm=modeMelee();
    if(!r.on || g_onlineCss || !roomsCode::api || !mm || mm[8]>>2 || !versus()) return;
    seed=ticks()*2654435761u^unsigned(((unsigned long long(*)())0x801e1b34)());
    unsigned seeds[3];
    matchSeeds(seed,0,seeds);
    offlineStage(seeds);
    phase=Seeded;
}
// The game's count of frames is at the one being made from before `step` until after `made`.
void step() {
    if(phase!=Countdown && phase!=Running) return;
    const unsigned game=*(volatile unsigned*)0x901812a4;
    if(phase==Countdown) {
        if(g_onlineCss || game>Start || (game>=From && game-From>rows)) { drop(); phase=Over; return; }
        if(game<Start) {
            if(game<From) return;
            Byte (&pads)[4][64]=early()->row[game-From];
            readPads(pads);
            for(unsigned p=0;p<4;++p) for(unsigned i=2;i<0x18;i+=4) pads[p][i]&=0xef;    // no pause before GO
            rows=game-From+1;
            return;
        }
        rb::waitForFiles(true);
        if(!texts()) { drop(); phase=Over; return; }
        r.state=Recording;
        phase=Running;
        played=game-1; pauses=0;
    } else {
        if(r.state!=Recording) { phase=Over; return; }
        rb::waitForFiles(false);
    }
    Byte pads[4][64] __attribute__((aligned(4)));
    readPads(pads);
    replays.frame(next,pads,0);
    ++next;
}
void made() {
    if(phase==Seeded) {
        if(*(volatile unsigned*)0x901812a4==1 && *(volatile unsigned*)0x901812b4>1) phase=begin()?Countdown:Over;
    } else if(phase==Running) {
        if(r.state==Recording) follow(); else phase=Over;
    }
}
}
namespace {
void offlineGone() { offline::over(offline::gameSet<0?"stopped":offline::quit?"quit":"game"); }
}
