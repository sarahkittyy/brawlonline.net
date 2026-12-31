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
    // `waits`: a match without rollback, where every input that isn't there is a wait: Smooth covers the whole way and
    // a frame to spare. With rollback Smooth follows the match itself (delay_tuner.h).
    unsigned frames(int setting,bool waits=false) const {
        if(setting==-3) return 0;
        if(setting>0 && setting<=9) return setting;
        if(!measured) return 2;
        double ping=controlMs+1000.0*1001.0/60000.0;
        unsigned aggressive=depth(ping,3);
        if(setting==-1) return aggressive;
        unsigned normal=ping<90?1:ping<140?2:ping<190?3:4;
        if(aggressive>normal) normal=aggressive;
        if(setting==-2) {
            const unsigned whole=depth(ping,0);
            if(normal<whole) ++normal;
            if(waits && normal<=whole) normal=whole<9?whole+1:9;
        }
        return normal;
    }
    // Frames an input is late with no delay at all: what the match starts from (delay_tuner.h).
    unsigned asked() const { return measured?depth(controlMs+1000.0*1001.0/60000.0,0):3; }
    unsigned lead(int setting,bool early,bool waits=false) const {
        unsigned delay=frames(setting,waits);
        return early && delay ? delay-1 : delay;
    }
};
}
