// Rollback against the opponent, included by staging.cpp: which frame each pass of the game's loop
// plays. The same rules as GekkoNet on the PC: frames may run up to seven ahead of the opponent's
// newest input on guesses (Prediction); when a guess was wrong, back to that frame and forward again.
// Without it (no memory, too slow, not started) stagingMatch waits for both inputs as before.
static struct Drive {
    bool on,passing,prepared,guessing,log;
    unsigned cur,sim;            // the next new frame; the frame the pass under way plays
    unsigned begun,rendered;     // time base: the pass's start, its render's start
    unsigned longest,passes,newAt,loadsAt,why,waitedFor,openedMs;
    int ours,theirs; unsigned slipAt,syncAt; bool slip,slipped,shift; int inHand; unsigned before; // both advantages, averaged, in sixteenths of a frame  // the last new frame's start and the loads then; what limits the depth
    struct Sum { unsigned frame,sum; };
    enum { PluginBytes=64 };     // OnlineMatch::rolledBack needs about 30
    struct Tables { Link::Pad used[8][2]; Sum sums[64]; unsigned char plugin[8][PluginBytes]; };
    Link::Pad (*used)[2];        // what each of the last frames was played with (rb::store)
    Sum* sums;                   // the last frames' checksums
    unsigned char (*plugin)[PluginBytes]; // the plugin's own rolled-back variables before each guessed frame
    unsigned sent,compared,summed;   // summed: the checksums the replay has
#ifdef WII_LOCAL
    unsigned audited;            // frame_audit.h: the next frame to record
#endif
    struct { bool pending; unsigned sim,frame,stage,da,db; int a,b; } result;
} drive;
namespace rb { Match match={{'B','O','R','B','S','T','0','1'},sizeof(Match)}; }
static inline unsigned ticks() { unsigned t; asm volatile("mftb %0":"=r"(t)::"memory"); return t; }
// One slow frame (a fighter change reading its files) counts as one refresh, so that it does not cut the
// depth for a second afterwards; a console that is always that slow gets there all the same.
static inline void average(unsigned& a,unsigned v) {
    if(v>fieldTicks) v=fieldTicks;
    a=a?a+(int(v-a)>>3):v;
}
namespace Fail { enum : unsigned { Pads=1,Snapshot,LostInput,NoGuess,FrameCount,Opponent,InputOrder,Restore,OwnInput }; }
static bool rollbackFail(unsigned why,unsigned frame) {
    rb::match.fail=why; rb::match.failFrame=frame;
    simulationFailed=true;
    return false;
}
// The game's memory, one heap a frame (rb_stats.h).
static void watchHeaps(unsigned frame) {
    const unsigned id=1+frame%0x46;
    auto pool=(gfMemoryPool*)((const volatile unsigned*)0x80494958)[4*id+1];
    if(!pool || !((const volatile unsigned*)0x80494958)[4*id+2]) return;
    unsigned kb=pool->getMaxFreeBlockSize()>>10;
    if(kb>65534) kb=65534;
    if(kb<rb::match.least[id]) rb::match.least[id]=(unsigned short)kb;
}
// Two lines for the match that ends; the formatting is in the module (rb_report.cpp). A match without
// the module says only why.
static void logMatch() {
    if(!drive.log) return;
    drive.log=false;
#ifdef WII_PLAYER
    // The same for a console, on its card (docs/wii.md, "How a match ran").
    const auto& m=rb::match;
    auto us=[](unsigned a,unsigned b) { return (a*4/243)<<16|(b*4/243&0xffff); };
    const unsigned* speed=(const unsigned*)(rb::api?rb::api->speed:nullptr);
    matchNote({m.frames,clockMs-drive.openedMs,m.waits,m.waitMs,m.rollbacks,m.guessed,us(m.cpu,m.again),us(m.snapshot,m.restore),
               tuning->now<<16|(room.rtt&0xffff),m.hitches<<16|(m.reason&0xffff),
               netCost.sends<<16|(netCost.got&0xffff),us(netCost.ticks/(netCost.sends|!netCost.sends),netCost.most),
               netCost.bytes,us(netCost.gotTicks/(netCost.got|!netCost.got),0),
               netCost.passes<<16|(netCost.behind&0xffff),netCost.pass/60750,
               tuning->start<<24|(tuning->now&255)<<16|(tuning->ups&255)<<8|(tuning->downs&255),tuning->lates},speed);
#endif
    SAY("[BO-Wii] late pictures=%u delay %u to %u, up %u down %u, shift %u\n",tuning->lates,tuning->start,tuning->now,tuning->ups,tuning->downs,unsigned(drive.shift));
    if(rb::api) rb::api->report(rb::match,drive.on);
    else ((void(*)(const char*,...))0x801d8600)("[BO-RB] off %u\n",rb::match.reason);
}
// Every way out of a match comes here. Safe at any time on the main thread.
void rollbackClose() {
    if(rb::match.cpu) replayFits=InputDelay::affords(fieldTicks,rb::match.cpu,rb::match.again,rb::match.snapshot,rb::match.restore);
    logMatch();
    if(roomsCode::meshRbOn()) roomsCode::api->meshRbClose();
    if(!drive.on) { rb::unload(); return; }
    *rb::api->rerun=false;
    drive.on=false;
    rb::api->hideScene(false);
    if(activePads) {
        // The pad thread goes on with the last frame's pads; their memory goes back to the game.
        memcpy(confirmed[0],(const void*)activePads,sizeof confirmed[0]);
        asm volatile("sync":::"memory");
        activePads=confirmed[0];
    }
    rb::api->stop();
    rb::unload();
    rb::match.on=0;
    link1v1.advantage=0;
    link1v1.healthPending=false;
}
extern "C" void boRbMark();
static void resetMatchStats() {
    unsigned force=rb::match.force,burn=rb::match.burn;
    auto& m=rb::match;
    static_assert(__builtin_offsetof(rb::Match,force)==12,"all behind it");
    for(unsigned i=3;i<sizeof(m)/4;++i) ((unsigned*)&m)[i]=0;
    m.force=force; m.burn=burn; m.firstDesync=~0u;
    for(auto& kb:m.least) kb=65535;
}
static void rollbackOpen() {
    memset(&drive,0,sizeof drive);
    resetMatchStats();
    auto& m=rb::match;
    const unsigned force=m.force;
    drive.log=true;
    const auto& who=room.agreed.setup.player;
    fitsFor(who[0].kind*256+who[1].kind);
    // A PC plays a frame again in no time and this console can't in the time a refresh leaves: they run one frame ahead
    // of us, so that more of their inputs are here in time and one more of ours isn't there. To them it is as 33 ms more
    // of ping. Two consoles that both ask for it cancel out.
    drive.shift=!replayFits || replayFits==InputDelay::Unmeasured;
    drive.openedMs=clockMs;
#ifdef WII_PLAYER
    netCost=NetCost{};
#endif
    if(force==1) { m.reason=200; return; }
    if(!rb::api) { m.reason=rb::loadError?rb::loadError:300; return; }
    rb::api->waitForLoads();
    *rb::api->atRender=boRbMark;
    if(!rb::api->start()) { m.reason=(*rb::api->stats).error; return; }
    static bool tested;
    if(!tested && (m.reason=rb::api->selfTest())) {
        // This machine's trap is not exact: waiting mode, here and for the rest of the session.
        rb::banned=true; m.reason+=400; rb::api->stop();
        return;
    }
    tested=true;
    static_assert(sizeof(Drive::Tables)<=4096,"store");
    auto* tables=(Drive::Tables*)rb::api->store();
    drive.used=tables->used; drive.sums=tables->sums; drive.plugin=tables->plugin;
    for(unsigned i=0;i<64;++i) drive.sums[i].frame=~0u;
    m.on=1; drive.on=true; drive.sent=drive.compared=~0u; drive.summed=8;
}
extern "C" void boRbMark() { if(drive.on && !*rb::api->rerun) drive.rendered=ticks(); }
static void rollbackPads(unsigned f) {
    activePads=drive.used[f&7];
    *(volatile unsigned char*)0x805bacf4 &= ~8u;
    restoreSlots();
}
// A pad as the frame f plays it, in every run of the frame and on both machines: sanitized, then with the
// buttons held since the loading and the port's controller type (staging.cpp holdPad).
static void holdPad(unsigned char* pad,unsigned port,unsigned frame);
static void rollbackInput(Link::Pad& pad,unsigned port,unsigned f) {
    Link::sanitize(pad);
    holdPad(pad.data,port,120+f);
}
static bool rollbackPlay(unsigned f,bool again) {
    auto& d=drive;
    const bool guess=f>=link1v1.next;
    if(*(volatile unsigned*)0x805a0040!=0x805bacc0) return rollbackFail(Fail::Pads,f);
    *rb::api->rerun=again;
    if(guess && !rb::api->begin(f)) return rollbackFail(Fail::Snapshot,f);
    if(guess) OnlineMatch::rolledBack(d.plugin[f&7],false);
    if(guess) { average(rb::match.snapshot,(*rb::api->stats).beginTicks); if(!again) ++rb::match.guessed; }
    d.sim=f; d.guessing=guess; d.passing=true;
    rb::api->soundsBegin(f);
    // Of the frames played again only the last one's picture is ever shown.
    // With the less-lag codes not even that: a new frame's picture is its own.
    if(again && (f+1<d.cur || rb::api->lessLag())) rb::api->hideScene(true);
    rollbackPads(f);
    d.begun=d.rendered=ticks();
#ifdef WII_LOCAL
    for(unsigned at=ticks();ticks()-at<rb::match.burn;) {} // a slower console (rb_stats.h)
#endif
    return true;
}
// The frame f again: the opponent's real input as far as it is known, the newest guess beyond.
static bool rollbackAgain(unsigned f,unsigned port) {
    auto& stream=link1v1;
    auto* slots=drive.used[f&7];
    if(f<stream.next) {
        const auto& cell=stream.other[f%Link::Window];
        if(cell.tag!=f+1) return rollbackFail(Fail::LostInput,f);
        slots[1-port]=cell.pad;
    } else {
        const auto* guess=gameplayPrediction.predict(int(f));
        if(!guess) return rollbackFail(Fail::NoGuess,f);
        memcpy(slots[1-port].data,guess,64);
    }
    rollbackInput(slots[1-port],1-port,f);
    ++rb::match.replayed;
    return rollbackPlay(f,true);
}
// Confirmed frames' checksums, to and from the opponent.
static void rollbackChecks() {
    auto& d=drive; auto& stream=link1v1; auto& m=rb::match;
    // GekkoNet saves a frame after playing it: its checksum of frame f is the state before f+1.
    // The state before frame `done` is final. Every eighth has a checksum (rollbackTop), the same ones on every console.
    const unsigned done=stream.next&~7u;
    // No more of them: each costs a packet and a quarter of a millisecond, and a difference stays one.
    if(done && d.sim>=done && d.sums[done%64].frame==done && (d.sent==~0u || done-d.sent>=8)) {
        if(!stream.healthPending) {
            stream.healthFrame=done-1; stream.healthSum=d.sums[done%64].sum; stream.healthPending=true;
            d.sent=done;
        }
    }
#ifdef WII_PLAYER
    for(;d.summed<=done && d.summed<=d.sim;d.summed+=8)
        if(d.sums[d.summed%64].frame==d.summed) replays.sum(d.summed-1,d.sums[d.summed%64].sum);
#endif
#ifdef WII_LOCAL
    for(;d.audited<=done && d.audited<=d.sim && d.sums[d.audited%64].frame==d.audited;d.audited+=8) auditSum(d.audited,d.sums[d.audited%64].sum);
#endif
    for(unsigned i=0;i<Link::Window;++i) {
        auto& h=stream.health[i];
        if(!h.tag || h.frame+1>stream.next || h.frame+1>d.sim) continue;
        const auto& mine=d.sums[(h.frame+1)%64];
        h.tag=0;
        if(mine.frame!=h.frame+1) continue;
        ++m.checks;
        if(mine.sum!=h.sum) {
            if(!m.desyncs++) { m.firstDesync=h.frame; m.mine=mine.sum; m.theirs=h.sum; }
        }
    }
}
// How far ahead we may run. A rollback may cost two refreshes at most (a wrong guess is rare, a wait for
// want of depth comes with every late input), and snapshots none: a console that cannot keep that up waits for the inputs, as without rollback.
static bool matchEnding();
static void rollbackLimit() {
    auto& m=rb::match;
    const int field=int(fieldTicks);
    int again=int(m.again?m.again:m.cpu),snapshot=int(m.snapshot?m.snapshot:m.cpu/4);
    int spare=field-int(m.cpu)-snapshot;
    unsigned limit=0;
    drive.why=rb::NoInput;
    if(spare>0) {
        int n=(spare+2*field-int(m.restore))/(again+snapshot+1);
        limit=n<1?1:n>int(Prediction::Window)?unsigned(Prediction::Window):unsigned(n);
    }
    if(limit<unsigned(Prediction::Window)) drive.why=rb::Cost;
    if(m.force) limit=m.force-1>Prediction::Window?unsigned(Prediction::Window):m.force-1;
    // A frame guessed must never run the images out: its snapshot would be lost, and with it the way back.
    // The most one frame took is 1,519 (Zelda's change to Sheik, 4.4 MB of files); an ordinary one takes 300.
    const auto& st=*rb::api->stats;
    // Only Zelda and Sheik change, out of a special move (action above 0x110, or 0x103) that began many frames before; no
    // other frame took more than 344.
    unsigned need=st.most+150,plain=500;
    bool changer=false,changing=false;
    rb::Fields now;
    for(unsigned i=0;i<2;++i) if(room.agreed.setup.player[i].kind-13u<3) { // 14, 15; 13 is the same by the other numbering
        if(!changer) rb::api->checksum(&now);
        changer=true;
        const unsigned action=now.port[i][5];
        if(action>0x110 || action==0x103) changing=true;
    }
    if(changing) plain=1650;
    if(need<plain || (changer && !changing)) need=plain;
    if(need+350>st.images) need=st.images-350;
    // After a tie the stage is built anew for the sudden death: nothing is guessed until that is done.
    if(drive.result.pending || matchEnding()) { limit=0; drive.why=rb::Decided; }
    else if(rb::api->room()<need) { limit=0; drive.why=rb::Room; }
    m.limit=limit;
}
// At the loop top: what the pass before did. True: a frame is being played again, nothing else to do.
static bool rollbackTop(unsigned game,unsigned port) {
    auto& d=drive; auto& m=rb::match;
    if(d.passing) {
        const unsigned t=ticks(),took=(t-d.begun)/60750;
        if(took>d.longest) d.longest=took;
        ++d.passes;
        rb::match.loads+=rb::api->waitForLoads();
        rb::api->soundsEnd();
        rb::api->hideScene(false);
        d.passing=false;
        if(*rb::api->rerun) average(m.again,t-d.begun);
        else {
            // Not the wait for the screen in the middle of the pass (fn_80023AE4 keeps its end time).
            unsigned woke=*(volatile unsigned*)0x805b5094,wait=0;
            if(int(woke-d.rendered)>0 && int(t-woke)>0) wait=woke-d.rendered;
            // With the less-lag codes the screen is waited for at the frame's end, and then the pads: all after the mark.
            if(rb::api->lessLag()) wait=t-d.rendered;
            average(m.cpu,t-d.begun-wait);
        }
        *rb::api->rerun=false;
        ++d.sim;
        if(game!=119+d.sim) { // boLoopTick: the frames played; the game's counter may only be behind
            rollbackFail(Fail::FrameCount,game); return true; }
        if(!(d.sim&7)) d.sums[d.sim%64]={d.sim,rb::api->checksum(nullptr)}; // rollbackChecks
        m.frames=d.cur; m.traps=(*rb::api->stats).traps;
    }
    if(d.sim<d.cur) { rollbackAgain(d.sim,port); return true; }
    return false;
}
// GekkoNet's time sync: the machine that is ahead of the other gives time back. The PC runs up to 2 % slower
// or 1 % faster; a console can only let one refresh pass. Without it we stayed up to seven frames ahead after
// every stall of theirs, and then had to stop for 40 to 80 ms again and again. One refresh now and then is
// not seen.
static void timeSync(unsigned f) {
    auto& d=drive;
    d.ours+=(int(link1v1.advantage)*16-d.ours)>>4;
    d.theirs+=(int(link1v1.theirAdvantage)*16-d.theirs)>>4;
    const int ahead=(d.ours-d.theirs)/2;
    // With the shift (rollbackOpen) level is one frame behind them. They get there slowly, so ours isn't given away for it.
    if(f>=60 && ahead>=(d.shift?28:20) && f-d.slipAt>=(ahead>=48?6u:ahead>=32?12u:24u)) { d.slip=true; d.slipAt=f; ++rb::match.slips; }
}
static void noteHitch(unsigned f,bool waited) {
    auto& d=drive; auto& m=rb::match;
    const unsigned t=ticks(),ms=(t-d.newAt)/60750,loads=m.loads-d.loadsAt;
    if(f && ms>=34) {
        auto& h=m.hitch[m.hitches++&15];
        rb::Fields s; rb::api->checksum(&s);
        h={(unsigned short)f,(unsigned short)ms,(unsigned char)(waited?d.waitedFor:loads?unsigned(rb::Load):unsigned(rb::Slow)),
           (unsigned char)m.limit,(unsigned char)(f-link1v1.next),(unsigned char)loads,
           {(unsigned short)s.port[0][5],(unsigned short)s.port[1][5]},(unsigned short)d.longest,(unsigned short)d.passes};
    }
    d.newAt=t; d.loadsAt=m.loads; d.longest=d.passes=0;
}
// A frame's real pads, once each and in order: known now, or guessed when it was played.
static void replayPads(unsigned f,const Link::Pad* both) {
#ifdef WII_PLAYER
    replays.frame(f,both,0);
#endif
}
// The new frame `f`, its local input already on its way. True: it runs. False: an earlier one does.
static bool rollbackFrame(unsigned f,unsigned port,unsigned start) {
    auto& d=drive; auto& stream=link1v1; auto& m=rb::match;
    if(d.syncAt!=f) { d.syncAt=f; d.inHand=int(stream.received)-1-int(f); timeSync(f); } // once for each new frame, also when it comes back after a correction
    d.cur=f;
    if(!f) d.sums[0]={0,rb::api->checksum(nullptr)};
    bool counted=false;
    for(;;) {
        const unsigned t=ticks(),elapsed=(t-start)/60750;
        if(room.step(clockMs+elapsed)!=BothLocked || elapsed>4000) return rollbackFail(Fail::Opponent,f);
        // Every input that arrived for a frame already played.
        unsigned wrong=~0u;
        while(stream.next<f && stream.next<stream.received) {
            unsigned c=stream.next;
            Link::Pad own,other;
            if(!stream.consume(c,own,other) || gameplayPrediction.confirm(int(c),other.data)==-2)
                return rollbackFail(Fail::InputOrder,c);
            rollbackInput(other,1-port,c);
            bool same=true;
            for(unsigned i=0;i<64;++i) if(other.data[i]!=d.used[c&7][1-port].data[i]) same=false;
            if(!same && wrong==~0u) wrong=c;
            Link::Pad both[2];
            both[port]=d.used[c&7][port]; both[1-port]=other;
            replayPads(c,both);
        }
        m.confirmed=stream.next;
        int ahead=int(f)-int(stream.received)+1;
        // GekkoNet counts the sender's input delay in (game_session.cpp, SendInputAck). Without it the PC
        // took us for that much later than we are, slowed down, and left nearly all corrections to us.
        const int told=ahead+int(stream.submitted)-1-int(f)+(d.shift?DelayTuner::Shift:0);
        stream.advantage=(signed char)(told>100?100:told<-100?-100:told);
        m.ahead+=(ahead*16-m.ahead)>>4;
        if(wrong!=~0u) {
            if(!rb::api->restore(wrong)) return rollbackFail(Fail::Restore,wrong);
            OnlineMatch::rolledBack(d.plugin[wrong&7],true);
            // An end seen in a frame that is played again counts only if it comes again.
            if(d.result.pending && d.result.sim>=wrong) d.result.pending=false;
            average(m.restore,(*rb::api->stats).restoreTicks);
            m.pages=(*rb::api->stats).restorePages;
            if(stream.next) rb::api->confirm(stream.next-1);
            unsigned depth=f-wrong;
            ++m.rollbacks; ++m.depth[depth&7];
            if(depth>m.deepest) m.deepest=depth;
            d.sim=wrong;
            rollbackAgain(wrong,port);
            return false;
        }
        if(stream.next) rb::api->confirm(stream.next-1);
        rollbackChecks();
        rollbackLimit(); // every time: what is confirmed gives its images back
        if(d.result.pending && stream.next==f && d.result.sim<f) {
            // The deciding frame was played with both real inputs: the game is over. What follows is
            // the banner, as before rollback.
            auto r=d.result;
            rollbackClose();
            stagingResult(r.frame,r.stage,r.a,r.b,r.da,r.db);
            return true;
        }
        if(d.slip) {
            if(t-d.newAt<fieldTicks*7/4) { OSSleepTicks(30375); continue; }
            d.slip=false; d.slipped=true;
        }
        bool known=stream.next==f && f<stream.received;
        if(known) {
            Link::Pad own,other;
            if(!stream.consume(f,own,other) || gameplayPrediction.confirm(int(f),other.data)==-2)
                return rollbackFail(Fail::InputOrder,f);
            d.used[f&7][1-port]=other;
        } else {
            // Time left before this pass must start to make the next refresh costs nothing to wait.
            unsigned woke=*(volatile unsigned*)0x805b5094;
            unsigned into=(t-woke)%fieldTicks;
            // With the less-lag codes the picture is ready at the pass's end, not in the middle.
            unsigned need=(rb::api->lessLag()?m.cpu:m.cpu/2)+m.snapshot+fieldTicks/8;
            // After frames played again the refresh is past already: no waiting for the end of the next one too.
            bool late=into+need>=fieldTicks || t-d.newAt>=fieldTicks;
            if(f-stream.next>=m.limit || (!late && !m.force)) {
                if(f-stream.next>=m.limit && late && !counted) { counted=true; d.waitedFor=d.why; ++m.waits; d.begun=t; }
                OSSleepTicks(30375);
                continue;
            }
            const auto* guess=gameplayPrediction.predict(int(f));
            if(!guess) return rollbackFail(Fail::NoGuess,f);
            memcpy(d.used[f&7][1-port].data,guess,64);
        }
        const auto& mine=stream.own[f%Link::Window];
        if(mine.tag!=f+1) return rollbackFail(Fail::OwnInput,f);
        if(counted) {
            unsigned ms=(ticks()-d.begun)/60750;
            m.waitMs+=ms;
            if(ms>m.longestMs) m.longestMs=ms;
            if(ms>=17) ++m.waits17;
            if(ms>=34) ++m.waits34;
        }
        d.used[f&7][port]=mine.pad;
        rollbackInput(d.used[f&7][0],0,f);
        rollbackInput(d.used[f&7][1],1,f);
        if(known) replayPads(f,d.used[f&7]);
        d.cur=f+1;
        // A refresh without a new picture because of their input, not one given away: the delay learns from it.
        tuner.step(f,!d.slipped && (counted || m.rollbacks!=d.before) && ticks()-d.newAt>=fieldTicks*3/2,d.inHand);
        d.slipped=false; d.before=m.rollbacks;
        noteHitch(f,counted);
        return rollbackPlay(f,false);
    }
}
