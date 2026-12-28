#pragma once
namespace wii {
// The input delay during a match. The one it starts with comes from the ping (delay.h) and from what the last match cost;
// how even the connection is, and what these fighters on this stage cost this console, only the match shows. So: pictures
// that come late again and again because of an input take one frame more, a long time with inputs to spare gives it back.
// Only our own screen depends on our delay, and it is no part of the game's state: it may change at any frame.
struct DelayTuner {
    enum : unsigned { Never=~0u, Countdown=120, Apart=20, Within=900, Settle=240, Calm=1200, CalmMost=4800, Most=2, Top=6 };
    unsigned low,high,now;       // frames; low==high: a player's own number, nothing changes
    unsigned at[3],changed,calm; // the last late pictures, the last change, how long it must be calm before one goes
    unsigned since; int spare;   // the fewest inputs we had in hand from that frame on
    unsigned ups,downs,start,lates; // how it went, for the match's line on the card
    enum : int { Shift=2 };      // told to the other side on top of how far ahead we are: twice the frames it moves them (rb_match.inc)
    void begin(unsigned frames,unsigned least,bool may) {
        now=frames; low=may && least<frames?least:frames; high=!may || frames>=Top?frames:frames+Most>Top?unsigned(Top):frames+Most;
        at[0]=at[1]=at[2]=Never; changed=0; calm=Calm; since=Countdown; spare=99; ups=downs=lates=0; start=frames;
    }
    // Once for each new frame f. `late`: its picture missed a refresh for an input that wasn't there (a wait, or a
    // correction that didn't fit). `inHand`: the opponent's inputs that were there beyond f. The change in frames.
    int step(unsigned f,bool late,int inHand) {
        if(f<Countdown) return 0;
        lates+=late;
        if(low==high) return 0;
        // The other side's clock follows ours over a few seconds: until then nothing is known about the new delay.
        if(changed && f-changed<Settle) { since=f; spare=99; return 0; }
        if(inHand<spare) spare=inHand;
        // One hole in the connection is one event, however many pictures it costs: no delay covers those.
        if(late && (at[0]==Never || f-at[0]>=Apart)) { at[2]=at[1]; at[1]=at[0]; at[0]=f; }
        if(late) { since=f; spare=99; }
        if(now<high && at[2]!=Never && f-at[2]<=Within) { if(downs && calm<CalmMost) calm*=2; ++now; ++ups; return moved(f,1); }
        if(now>low && f-since>=calm && spare>=2) { --now; ++downs; return moved(f,-1); }
        if(f-since>=calm) { since=f; spare=99; }
        return 0;
    }
private:
    int moved(unsigned f,int by) { changed=f; at[0]=at[1]=at[2]=Never; since=f; spare=99; return by; }
};
}
