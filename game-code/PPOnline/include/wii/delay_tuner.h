#pragma once
namespace wii {
// The input delay of a match: the least with which 99 of 100 frames need no more played again than this console can do
// within a refresh. The first one comes from the ping (delay.h). The match's first seconds say whether that was right:
// it is put right once, then, and stays for the rest of the game. A next game against the same players starts from what
// the last one showed.
//
// A guessed frame whose input comes `behind` frames later costs that many frames played again. `fits` of them have time
// inside a refresh, measured as the match runs. With a frame more of delay every input is there a frame earlier (the
// other side's clock follows ours, rb_match.inc timeSync), so what the connection asks for doesn't depend on the delay
// it was seen with: `behind`+delay. The delay is what is left of that when `fits` is taken off.
//
// The other side can run one frame ahead for us (`shift`): a frame less of delay here, and to them 33 ms more of ping.
// Asked for as soon as we would need more than one frame.
// Only our own screen depends on our delay, and it is no part of the game's state: it may change at any frame.
struct DelayTuner {
    // Frames. From: the clocks come together before. Settled: the one time it changes. Hole: the longest one left out.
    enum : unsigned { From=240, Settled=540, Hole=30, Percent=1, Top=6, Levels=16, Most=3 };
    enum : int { Shift=2 };      // told to the other side on top of how far ahead we are: twice the frames it moves them
#ifdef WII_BENCH
    unsigned seen[Levels],raw[Levels];   // how many frames asked for each level, with and without the clocks taken off (bench_match.py)
#endif
    unsigned now,least,top;      // frames; least==top: a player's own number, nothing changes
    unsigned fits;               // frames played again inside a refresh, as it is now
    unsigned known;              // what these players' last game asked for, 0: this is their first
    unsigned frames;             // counted since From
    struct { unsigned over,run,hole; } at[Levels];   // frames that asked for more; in a row, now and at most
    unsigned slack,short_;       // for how many frames in a row one more, or one less, has fitted
    unsigned ups,downs,start,lates; // how it went, for the match's line on the card
    bool shift,may;
    bool slow;                   // a new frame alone takes this console longer than a refresh, most of the time

    // `asked`: what the ping asks for before anything is taken off, or (`sure`) what the last game did. `tune`: not for
    // the player's own number, or without rollback; `asked` is the delay itself then.
    void begin(unsigned asked,unsigned guess,bool tune,bool sure=false,unsigned most=Top) {
        may=tune; least=1; top=most; fits=guess>Most?unsigned(Most):guess;
        known=sure?asked:0; frames=0;
        for(auto& l:at) l={0,0,0};
#ifdef WII_BENCH
        for(auto& n:seen) n=0;
        for(auto& n:raw) n=0;
#endif
        slack=short_=0; ups=downs=lates=0; shift=slow=false;
        if(may) aim(asked>fits?int(asked-fits):0); else { now=asked; shift=!fits; }
        start=now;
    }
    // What the last frames cost, time base ticks. A frame's worth: the correction, the frames again, the new frame and
    // the snapshot it may need. `most`: how many may be guessed at all.
    // A twentieth of a refresh stays free. Not for the first frame again, which may take that much more than one: a finished
    // picture is always waiting for the screen, and the frames after it make up for that, even when inputs are wrong
    // several times in a row. For two they don't.
    void cost(unsigned field,unsigned cpu,unsigned again,unsigned snapshot,unsigned restore,unsigned most) {
        if(!cpu) return;
        if(cpu>field-field/32) slow=true; else if(cpu<field-field/8) slow=false;
        if(!again) again=cpu*3/4;                       // nothing was played again yet
        const unsigned used=cpu+snapshot+restore;
        auto fit=[&](unsigned spare) {
            unsigned n=used+field/20+spare>=field?0:(field-field/20-used-spare)/again;
            if(!n && used+again+spare<=field+field/20) n=1;
            return n<most?n:most;
        };
        const unsigned n=fit(0)>unsigned(Most)?unsigned(Most):fit(0),sure=fit(field/32)>unsigned(Most)?unsigned(Most):fit(field/32);
        short_=n<fits?short_+1:0; slack=sure>fits?slack+1:0;
        if(short_>=60) { --fits; short_=slack=0; }
        else if(slack>=300) { ++fits; short_=slack=0; }
    }
    // Once for each new frame f as it is played. `behind`: how many frames, this one included, are guesses; none or
    // less: how many inputs are in hand beyond it. `late`: its picture missed a refresh for an input that wasn't there
    // (a wait, or a correction that didn't fit). `early`: sixteenths of a frame our clock is ahead of where the two sides
    // settle. A match begins with that, a stall brings it back, and it passes by itself (timeSync): the connection
    // doesn't ask for it. The change in frames: once a match at most.
    int step(unsigned f,bool late,int behind,int early=0) {
        if(f<From) return 0;
        lates+=late;
        if(!may) return 0;
        const int total=int(now)+shift;
        const int off=early>=0?(early+8)>>4:-((8-early)>>4);
        int level=behind+total-off;
#ifdef WII_BENCH
        ++seen[level<0?0:level<int(Levels)?level:int(Levels)-1];
        ++raw[level+off<0?0:level+off<int(Levels)?level+off:int(Levels)-1];
#endif
        // One that should have fitted: this console needed a frame more than the costs say.
        if(late && off<=0 && level<=total+int(fits)) level=total+int(fits)+1;
        for(int l=0;l<int(Levels);++l) {
            auto& a=at[l];
            if(level<=l) { a.run=0; continue; }
            ++a.over;
            if(++a.run>a.hole) a.hole=a.run;
        }
        // Counting goes on to the end, for the next game's start.
        if(++frames!=Settled-From) return 0;
        const int was=int(now),want=wanted();
        if(want==total) return 0;
        aim(want);
        const int by=int(now)-was;
        if(by>0) ups=unsigned(by); else downs=unsigned(-by);
        return by;
    }
    // Delay and shift together with which 99 of 100 frames would have been there. One hole in the connection is one
    // event, however many frames it is long: the longest is left out. No delay covers those.
    unsigned asks() const {
        unsigned l=0;
        while(l<Levels && (at[l].over-(at[l].hole<=Hole?at[l].hole:0))*100>frames*Percent) ++l;
        return l;
    }
    int wanted() const {
        if(!known && frames<Settled-From) return int(now)+shift;
        const int n=int(known?known:asks())-int(fits);
        return n<int(least)?int(least):n;
    }
private:
    void aim(int total) {
        if(total<int(least)) total=int(least);
        shift=total>1;
        const unsigned d=unsigned(total)-shift;
        now=d>top?top:d;
    }
};
}
