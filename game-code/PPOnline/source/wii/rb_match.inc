// Rollback against the opponent, included by staging.cpp: which frame each pass of the game's loop
// plays. The same rules as GekkoNet on the PC: frames may run up to seven ahead of the opponent's
// newest input on guesses (Prediction); when a guess was wrong, back to that frame and forward again.
// Without it (no memory, too slow, not started) stagingMatch waits for both inputs as before.
static struct Drive {
    bool on,passing,prepared,guessing,log;
    unsigned cur,sim;            // the next new frame; the frame the pass under way plays
    unsigned begun,rendered;     // time base: the pass's start, its render's start
    unsigned longest,passes,newAt,loadsAt,why,waitedFor,openedMs;
    int ours,theirs; unsigned slipAt,syncAt; bool slip,slipped; unsigned before; // both advantages, averaged, in sixteenths of a frame  // the last new frame's start and the loads then; what limits the depth
    struct Sum { unsigned frame,sum; };
    enum { PluginBytes=64 };     // OnlineMatch::rolledBack needs about 30
    // Frames kept in the tables: the seven that may be guesses, and those between them and the snapshot before (Gap).
    enum : unsigned { Kept=16,Gap=3 };
    struct Tables { Link::Pad used[Kept][2]; Sum sums[64]; unsigned char plugin[Kept][PluginBytes]; };
    Link::Pad (*used)[2];        // what each of the last frames was played with (rb::store)
    Sum* sums;                   // the last frames' checksums
    unsigned char (*plugin)[PluginBytes]; // the plugin's own rolled-back variables before each guessed frame
    unsigned sent,compared,summed;   // summed: the checksums the replay has
    unsigned woke,lag; bool cause,given,late;   // latePicture
    unsigned early;              // one more than the new frame whose snapshot was taken while its input was waited for
#ifdef WII_LOCAL
    unsigned audited;            // frame_audit.h: the next frame to record
#endif
    struct { bool pending; unsigned sim,frame,stage,da,db; int a,b; } result;
} drive;
namespace rb { Match match={{'B','O','R','B','S','T','0','1'},sizeof(Match)}; }
#ifdef WII_BENCH
// The test bench (tools/wii/bench_match.py): goes back `depth` frames every `every` and plays them again though nothing was
// wrong, as if all but the first of them were guesses still, and adds up what it cost. The checksums say whether it is right.
namespace rb { struct Trial {
    char name[8];
    volatile unsigned depth,every,sure;  // sure: the first frame taken for a guess
    unsigned last,from,open;
    struct Cost { unsigned n,all,worst,restore,pages,agains,again,keeps,keep; } cost;
    volatile unsigned after;             // 1: what comes during a correction counts only after it, as until 2027-01-01
} trial={{'B','O','R','T','R','I','A','L'}}; }
#endif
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
    SAY("[BO-Wii] late pictures=%u delay %u to %u, up %u down %u, shift %u\n",tuning->lates,tuning->start,tuning->now,tuning->ups,tuning->downs,unsigned(tuning->shift));
    if(rb::api) rb::api->report(rb::match,drive.on);
    else ((void(*)(const char*,...))0x801d8600)("[BO-RB] off %u\n",rb::match.reason);
}
// Every way out of a match comes here. Safe at any time on the main thread.
void rollbackClose() {
    learned();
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
    static_assert(sizeof(Drive::Tables)+sizeof(rb::States)<=rb::Api::MeshStoreBytes,"store");
    auto* tables=(Drive::Tables*)rb::api->store();
    drive.used=tables->used; drive.sums=tables->sums; drive.plugin=tables->plugin;
    for(unsigned i=0;i<64;++i) drive.sums[i].frame=~0u;
    m.on=1; drive.on=true; drive.sent=drive.compared=~0u; drive.summed=8;
}
extern "C" void boRbMark() { if(drive.on && !*rb::api->rerun) drive.rendered=ticks(); }
static void rollbackPads(unsigned f) {
    activePads=drive.used[f%Drive::Kept];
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
// The first frame whose inputs aren't both final.
static unsigned confirmedTo() {
#ifdef WII_BENCH
    if(rb::trial.depth && rb::trial.sure<link1v1.next) return rb::trial.sure;
#endif
    return link1v1.next;
}
static bool rollbackKeep(unsigned f) {
    if(!rb::api->begin(f)) return rollbackFail(Fail::Snapshot,f);
    OnlineMatch::rolledBack(drive.plugin[f%Drive::Kept],false);
    average(rb::match.snapshot,(*rb::api->stats).beginTicks);
    return true;
}
// The snapshots before the last one that a wrong guess can go back to are not needed any more.
static void rollbackConfirm() {
    const unsigned last=rb::api->base(confirmedTo());
    if(last!=~0u && last) rb::api->confirm(last-1);
}
static bool rollbackPlay(unsigned f,bool again) {
    auto& d=drive;
    const bool guess=f>=confirmedTo();
    if(*(volatile unsigned*)0x805a0040!=0x805bacc0) return rollbackFail(Fail::Pads,f);
    *rb::api->rerun=again;
    // Not every guess has a snapshot of its own while time is short: a wrong one goes back to the last snapshot before
    // it, and that plays up to Gap-1 frames more. After a correction the first guess has one: the next one goes there most.
    const unsigned last=guess && d.early!=f+1?rb::api->base(f):0;
    bool keep=guess && d.early!=f+1 && (last==~0u || f-last>=Drive::Gap);
    if(keep && !rollbackKeep(f)) return false;
#ifdef WII_BENCH
    if(rb::trial.open) {
        auto& c=rb::trial.cost;
        if(keep) { ++c.keeps; c.keep+=(*rb::api->stats).beginTicks; }
        if(!again) {
            const unsigned all=ticks()-rb::trial.from;
            rb::trial.open=0; ++c.n; c.all+=all; if(all>c.worst) c.worst=all;
        }
    }
#endif
    if(guess && !again) ++rb::match.guessed;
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
    auto* slots=drive.used[f%Drive::Kept];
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
            if(!m.desyncs++) { m.firstDesync=h.frame; m.mine=mine.sum; m.theirs=h.sum; m.desynced=*rb::api->states().at(mine.frame); }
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
        int n=(spare+2*field-int(m.restore)-snapshot)/(again+snapshot/int(Drive::Gap)+1);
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
static void replayPads(unsigned f,const Link::Pad* both);
// Every input that arrived for a frame before the next new one. The first of the frames before `played`, which this state
// has behind it, that was played with another: ~0 none. Also when it fails (simulationFailed).
static unsigned rollbackTake(unsigned played,unsigned port) {
    auto& d=drive; auto& stream=link1v1;
    unsigned wrong=~0u;
    while(stream.next<d.cur && stream.next<stream.received) {
        const unsigned c=stream.next;
        Link::Pad own,other;
        if(!stream.consume(c,own,other) || gameplayPrediction.confirm(int(c),other.data)==-2) {
            rollbackFail(Fail::InputOrder,c);
            return ~0u;
        }
        rollbackInput(other,1-port,c);
        // The input is another, but the game reads it as the guess: nothing to correct (rb_same.h).
        if(c<played && wrong==~0u && !rb::api->same(d.used[c%Drive::Kept][1-port].data,other.data,1-port)) wrong=c;
        Link::Pad both[2];
        both[port]=d.used[c%Drive::Kept][port]; both[1-port]=other;
        replayPads(c,both);
    }
    return wrong;
}
// Back to the last snapshot before the frame `wrong`; the frames from there on are played again, one a pass.
static bool rollbackCorrect(unsigned wrong,unsigned port) {
    auto& d=drive; auto& m=rb::match;
    const unsigned from=rb::api->base(wrong);
    if(from==~0u || !rb::api->restore(from)) return rollbackFail(Fail::Restore,wrong);
    OnlineMatch::rolledBack(d.plugin[from%Drive::Kept],true);
    d.early=0;
    // An end seen in a frame that is played again counts only if it comes again.
    if(d.result.pending && d.result.sim>=from) d.result.pending=false;
    average(m.restore,(*rb::api->stats).restoreTicks);
    m.pages=(*rb::api->stats).restorePages;
    d.sim=from;
    rb::api->confirm(wrong);
    return true;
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
        if(*rb::api->rerun) {
            average(m.again,t-d.begun);
#ifdef WII_BENCH
            if(rb::trial.open) { ++rb::trial.cost.agains; rb::trial.cost.again+=t-d.begun; }
#endif
        } else {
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
        if(!(d.sim&7)) d.sums[d.sim%64]={d.sim,rb::api->checksum(rb::api->states().at(d.sim))}; // rollbackChecks
        m.frames=d.cur; m.traps=(*rb::api->stats).traps;
    }
    if(d.sim>=d.cur) return false;
    room.step(clockNow());    // no tick of the plugin's reads the packets in between (online.cpp hkPadUpdate)
    // A correction takes long enough for the next input to come, and when the stick moves that one is another too. It counts
    // from here on. Left for the next new frame, it began a second correction there, and the picture came late.
#ifdef WII_BENCH
    const unsigned wrong=rb::trial.after?~0u:rollbackTake(d.sim,port);
#else
    const unsigned wrong=rollbackTake(d.sim,port);
#endif
    if(simulationFailed) return true;
    if(wrong!=~0u) { ++m.rollbacks; if(!rollbackCorrect(wrong,port)) return true; }
    rollbackAgain(d.sim,port);
    return true;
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
    if(f>=60 && ahead>=(tuner.shift?28:20) && f-d.slipAt>=(ahead>=48?6u:ahead>=32?12u:24u)) { d.slip=true; d.slipAt=f; ++rb::match.slips; }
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
// Whether a refresh passed without a new picture because of their input, seen as a new frame is first looked at: the delay
// learns from it. Not by the time between two frames: a finished picture is always waiting for the screen, so one that
// starts late is usually shown in time. After a wait for the screen the refreshes counted less the frames are exact.
static void latePicture(unsigned f) {
    auto& d=drive;
    d.cause|=rb::match.rollbacks+rb::match.waits!=d.before; d.before=rb::match.rollbacks+rb::match.waits;
    d.given|=d.slipped; d.slipped=false;
    d.late=false;
    const unsigned woke=*(volatile unsigned*)0x805b5094,lag=*(volatile unsigned*)0x805a084c-f;    // VIGetRetraceCount's
    if(woke==d.woke) return;
    d.late=d.cause && !d.given && int(lag-d.lag)>0;
    d.woke=woke; d.lag=lag; d.cause=d.given=false;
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
    if(d.syncAt!=f) { d.syncAt=f; latePicture(f); timeSync(f); } // once for each new frame, also when it comes back after a correction
    d.cur=f;
    if(!f) d.sums[0]={0,rb::api->checksum(nullptr)};
    bool counted=false;
    for(;;) {
        const unsigned t=ticks(),elapsed=(t-start)/60750;
        if(room.step(clockNow())!=BothLocked || elapsed>4000) return rollbackFail(Fail::Opponent,f);
        // Every input that arrived for a frame already played.
        unsigned wrong=rollbackTake(f,port);
        if(simulationFailed) return false;
        m.confirmed=stream.next;
        int ahead=int(f)-int(stream.received)+1;
        // GekkoNet counts the sender's input delay in (game_session.cpp, SendInputAck). Without it the PC
        // took us for that much later than we are, slowed down, and left nearly all corrections to us.
        const int told=ahead+int(stream.submitted)-1-int(f)+(tuner.shift?DelayTuner::Shift:0);
        stream.advantage=(signed char)(told>100?100:told<-100?-100:told);
        m.ahead+=(ahead*16-m.ahead)>>4;
#ifdef WII_BENCH
        auto& trial=rb::trial;
        if(trial.depth) trial.sure=f>trial.depth?f-trial.depth:0;
        const bool forced=wrong==~0u && trial.depth && f>=120 && f-trial.last>=trial.every && rb::api->base(f-trial.depth)!=~0u;
        if(forced) {
            trial.last=f; trial.open=1; trial.from=ticks();
            wrong=f-trial.depth; trial.sure=wrong+1;
        }
#endif
        if(wrong!=~0u) {
            if(!rollbackCorrect(wrong,port)) return false;
#ifdef WII_BENCH
            if(forced) {
                auto& c=trial.cost;
                c.restore+=(*rb::api->stats).restoreTicks; c.pages+=m.pages;
                rollbackAgain(d.sim,port);
                return false;
            }
#endif
            unsigned depth=f-wrong;
            ++m.rollbacks; ++m.depth[depth&7];
            if(depth>m.deepest) m.deepest=depth;
            rollbackAgain(d.sim,port);
            return false;
        }
        rollbackConfirm();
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
            d.used[f%Drive::Kept][1-port]=other;
#ifdef WII_BENCH
            if(!trial.depth)
#endif
            rb::api->confirm(f); // nothing to go back to: no page is kept in this frame
        } else {
            // Time left before this pass must start to make the next refresh costs nothing to wait.
            unsigned woke=*(volatile unsigned*)0x805b5094;
            unsigned into=(t-woke)%fieldTicks;
            // With the less-lag codes the picture is ready at the pass's end, not in the middle.
            unsigned need=(rb::api->lessLag()?m.cpu:m.cpu/2)+(d.early==f+1?0:m.snapshot)+fieldTicks/8;
            // After frames played again the refresh is past already: no waiting for the end of the next one too.
            bool late=into+need>=fieldTicks || t-d.newAt>=fieldTicks;
            // The snapshot that this frame needs if it has to be a guess: now, while there is nothing else to do.
            if(!late && d.early!=f+1 && f-stream.next<m.limit && !m.force) {
                if(!rollbackKeep(f)) return false;
                d.early=f+1;
                continue;
            }
            if(f-stream.next>=m.limit || (!late && !m.force)) {
                if(f-stream.next>=m.limit && late && !counted) { counted=true; d.waitedFor=d.why; ++m.waits; d.begun=t; }
                OSSleepTicks(30375);
                continue;
            }
            const auto* guess=gameplayPrediction.predict(int(f));
            if(!guess) return rollbackFail(Fail::NoGuess,f);
            memcpy(d.used[f%Drive::Kept][1-port].data,guess,64);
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
        d.used[f%Drive::Kept][port]=mine.pad;
        rollbackInput(d.used[f%Drive::Kept][0],0,f);
        rollbackInput(d.used[f%Drive::Kept][1],1,f);
        if(known) replayPads(f,d.used[f%Drive::Kept]);
        d.cur=f+1;
        tuner.cost(fieldTicks,m.cpu,m.again,m.snapshot,m.restore,Prediction::Window);
        tuner.step(f,d.late,int(f)-int(stream.received)+1,(d.ours-d.theirs)/2);
        m.delay=tuner.now; m.shift=tuner.shift; m.fits=tuner.fits; m.wants=unsigned(tuner.wanted()); m.ups=tuner.ups; m.downs=tuner.downs; m.lates=tuner.lates; room.behind=tuner.slow;
        noteHitch(f,counted);
        return rollbackPlay(f,false);
    }
}
