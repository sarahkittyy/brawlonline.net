#pragma once

namespace wii {
// The desktop's GameplaySession.h profile on the Wii pad thread.
// Settings match the launcher: -3 zero, -2 Smooth, -1 Aggressive,
// 0 Normal, 1..9 fixed. Each peer chooses its own delay before play.
struct InputDelay {
    double controlMs;
    bool measured;
    bool pending,burst;
    unsigned lastAt,previous,held;
    // PeerData::PongFilter excludes both neighbors of a short gap.
    // Unsigned differences keep the filter valid across clock wrap.
    bool pong(unsigned ms,unsigned at) {
        if(ms>5000) return false;
        bool close=pending && at-lastAt<50;
        if(pending) {
            if(close || burst) ++held;
            else observe(previous);
        }
        pending=true;
        previous=ms;
        lastAt=at;
        burst=close;
        return true;
    }
    void observe(unsigned ms) {
        controlMs=measured ? controlMs*0.8+double(ms)*0.2 : double(ms);
        measured=true;
    }
    static unsigned depth(double ping,unsigned leave) {
        double x=ping/(2*1000.0*1001.0/60000.0)-0.5-leave;
        if(x>=9) return 9;
        if(x<=1) return 1;
        unsigned whole=unsigned(x);
        return whole+(x>whole);
    }
    // A PC plays seven frames again in a fraction of a refresh. A Wii may have time for one or none, and a correction
    // that does not fit shows as a held picture. So Smooth on a Wii takes enough delay that an ordinary correction
    // fits: only our own screen depends on our delay, the opponent's does not. Costs in time base ticks.
    static unsigned affords(unsigned field,unsigned cpu,unsigned again,unsigned snapshot,unsigned restore) {
        if(!cpu) return 0;
        const unsigned used=cpu+snapshot+restore;
        if(used>=field) return 0;
        // Up to three frames again take one snapshot together (rb_match.inc, Gap), the new frame's here.
        const unsigned n=(field-used)/(again?again:cpu);
        return n>3?3:n;
    }
    // `fits`: frames this console plays again inside one refresh (affords). 3: the PC's own profiles.
    // Measured 0: each correction makes the next frames late, which brings more corrections, and a match could stay in
    // that. Level with the opponent, their input for a frame comes up to half a frame after it: one more frame of delay.
    static const unsigned Unmeasured=4;
    unsigned frames(int setting,unsigned fits=3) const {
        if(setting==-3) return 0;
        if(setting>0 && setting<=9) return setting;
        if(!measured) return 2;
        double ping=controlMs+1000.0*1001.0/60000.0;
        unsigned aggressive=depth(ping,3);
        if(setting==-1) return aggressive;
        unsigned normal=ping<90?1:ping<140?2:ping<190?3:4;
        if(aggressive>normal) normal=aggressive;
        if(setting==-2) {
            const unsigned whole=fits==Unmeasured?depth(ping,0):fits?depth(ping,fits):depth(ping,0)+1;
            if(whole>9) return 9;
            if(normal<depth(ping,0)) ++normal;
            if(normal<whole) normal=whole;
        }
        return normal;
    }
    unsigned lead(int setting,bool early,unsigned fits=3) const {
        unsigned delay=frames(setting,fits);
        return early && delay ? delay-1 : delay;
    }
};
}
