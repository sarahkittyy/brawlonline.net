#pragma once
namespace wii {
// The input delay during a match: as little as this connection, these fighters and this stage allow without a picture
// coming late. The first one comes from the ping (delay.h); from then on the match itself says it.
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
    enum : unsigned { Never=~0u, Countdown=240, Apart=20, Within=1200, Settle=240, Calm=900, CalmMost=7200, Top=6, Levels=16, Most=3, Often=5 };
    enum : int { Shift=2 };      // told to the other side on top of how far ahead we are: twice the frames it moves them
#ifdef WII_BENCH
    unsigned seen[Levels],raw[Levels];   // how many frames asked for each level, with and without the clocks taken off (bench_match.py)
#endif
    unsigned now,least,top;      // frames; least==top: a player's own number, nothing changes
    unsigned fits;               // frames played again inside a refresh, as it is now
    unsigned at[Levels][Often];  // the last times an input was more than so many frames late, delay and shift added
    struct { unsigned at,level; } bad[3];   // the last three late pictures, and what each asked for
    unsigned changed,calm,since; // the last change; how long less must have been enough before one goes; since when it is
    unsigned slack,short_;       // for how many frames in a row one more, or one less, has fitted
    unsigned ups,downs,start,lates; // how it went, for the match's line on the card
    bool shift,may;
    bool slow;                   // a new frame alone takes this console longer than a refresh, most of the time

    // `frames`: what the ping asks for before anything is taken off. `fixed`: the player's own number, or no rollback.
    void begin(unsigned frames,unsigned guess,bool tune,unsigned most=Top) {
        may=tune; least=1; top=most; fits=guess>Most?unsigned(Most):guess;
        for(auto& l:at) for(auto& t:l) t=Never;
        for(auto& b:bad) b={Never,0};
#ifdef WII_BENCH
        for(auto& n:seen) n=0;
        for(auto& n:raw) n=0;
#endif
        changed=0; calm=Calm; since=Countdown; slack=short_=0; ups=downs=lates=0; shift=slow=false;
        if(may) aim(frames>fits?int(frames-fits):0); else { now=frames; shift=!fits; }
        start=now;
    }
    // What the last frames cost, time base ticks. A frame's worth: the correction, the frames again, the new frame and
    // the snapshot it may need. `most`: how many may be guessed at all.
    void cost(unsigned field,unsigned cpu,unsigned again,unsigned snapshot,unsigned restore,unsigned most) {
        if(!cpu) return;
        if(cpu>field-field/32) slow=true; else if(cpu<field-field/8) slow=false;
        if(!again) again=cpu*3/4;                       // nothing was played again yet
        const unsigned used=cpu+snapshot+restore+field/20;
        auto fit=[&](unsigned spare) { const unsigned n=used+spare>=field?0:(field-used-spare)/again; return n<most?n:most; };
        const unsigned n=fit(0)>unsigned(Most)?unsigned(Most):fit(0),sure=fit(field/32)>unsigned(Most)?unsigned(Most):fit(field/32);
        short_=n<fits?short_+1:0; slack=sure>fits?slack+1:0;
        if(short_>=60) { --fits; short_=slack=0; }
        else if(slack>=300) { ++fits; short_=slack=0; }
    }
    // Once for each new frame f as it is played. `behind`: how many frames, this one included, are guesses; none or
    // less: how many inputs are in hand beyond it. `late`: its picture missed a refresh for an input that wasn't there
    // (a wait, or a correction that didn't fit). `early`: sixteenths of a frame our clock is ahead of where the two sides
    // settle. A match begins with that, a stall brings it back, and it passes by itself (timeSync): the connection
    // doesn't ask for it. The change in frames.
    int step(unsigned f,bool late,int behind,int early=0) {
        if(f<Countdown) return 0;
        lates+=late;
        if(!may) return 0;
        // The other side's clock follows ours over a few seconds: until then nothing is known about the new delay.
        if(changed && f-changed<Settle) return 0;
        const int total=int(now)+shift;
        const int off=early>=0?(early+8)>>4:-((8-early)>>4);
        const int level=behind+total-off;
#ifdef WII_BENCH
        ++seen[level<0?0:level<int(Levels)?level:int(Levels)-1];
        ++raw[level+off<0?0:level+off<int(Levels)?level+off:int(Levels)-1];
#endif
        for(int l=0;l<level && l<int(Levels);++l) if(at[l][0]==Never || f-at[l][0]>=Apart) {
            for(unsigned i=Often-1;i;--i) at[l][i]=at[l][i-1];
            at[l][0]=f;
        }
        // One that should have fitted too: then this console needs a frame more than the costs say.
        if(late && off<=0 && (bad[0].at==Never || f-bad[0].at>=Apart)) {
            bad[2]=bad[1]; bad[1]=bad[0];
            bad[0]={f,unsigned(level>total+int(fits)?level:total+int(fits)+1)};
        }
        const int want=wanted(f);
        if(want>=total) since=f;
        if(want>total && total<int(top)+1) { if(downs && calm<CalmMost) calm*=2; ++ups; return change(f,total+1); }
        if(want<total && f-since>=calm && total>int(least)) { ++downs; return change(f,total-1); }
        return 0;
    }
    // Delay and shift together, for the last twenty seconds. A late input is guessed, and most guesses are right: nobody
    // sees those, so it takes several. A picture that did come late counts for more. One hole in the connection is one
    // event, however many frames it is long, and two of them ask for nothing: no delay covers those.
    unsigned asks(unsigned f) const {
        unsigned l=0,b=~0u;
        while(l<Levels && at[l][Often-1]!=Never && f-at[l][Often-1]<=Within) ++l;
        if(bad[2].at==Never || f-bad[2].at>Within) return l;
        for(auto& x:bad) if(x.level<b) b=x.level;
        return b>l?b:l;
    }
    int wanted(unsigned f) const {
        const int n=int(asks(f))-int(fits);
        return n<int(least)?int(least):n;
    }
private:
    void aim(int total) {
        if(total<int(least)) total=int(least);
        shift=total>1;
        const unsigned d=unsigned(total)-shift;
        now=d>top?top:d;
    }
    int change(unsigned f,int total) {
        const int was=int(now);
        aim(total);
        changed=since=f;
        return int(now)-was;
    }
};
}
