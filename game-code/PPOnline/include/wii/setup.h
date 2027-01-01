#pragma once
#include "wii/set_play.h"
namespace wii {
void matchSeeds(unsigned session,unsigned index,unsigned out[3]);
struct Fighter {
    unsigned kind,costume;
    unsigned char controls[60];
};
// A lock-in's controls against the host's copy of them. PV_SHOWN_RED (the first byte's bit 2) may differ: an older PC clears
// it, and the match then plays by the host's copy, as on that PC. So may the tag's rumble (the second byte): it is each
// player's own affair, and a host clears it (PeerData.h SanitizePortValues).
inline bool sameControls(const unsigned char* a,const unsigned char* b) {
    for(unsigned i=0;i<60;++i) if(i!=1 && (a[i]^b[i])&(i?255:253)) return false;
    return true;
}
struct Setup {
    unsigned stage,asl;
    Fighter player[2];
};
// Mirror PeerData::MergeInitBlock for an ordinary first match.
inline bool mergeVariant(unsigned char* local,const unsigned char* host) {
    if(host[20]>15) return false;
    for(unsigned i=0;i<32;++i) if(i!=20 && local[i]!=host[i]) return false;
    local[20]=host[20];
    return true;
}
// Parsed separately from small lobby offers. No guest address or list
// link comes from a peer. Allocate outside the game thread stack.
struct StartData {
    unsigned frame[6],app,rng[3],serial,points[4],holds[4];
    unsigned count,used,flags;
    unsigned holdsUntil;                      // held buttons stay pressed before this game frame, 0: only in the countdown
    bool positions,haveHolds;                 // haveHolds: the host knows what both players hold
    char names[8192]; // length-prefixed names, 255 terminates each list
};
bool readStart(const char*,unsigned,StartData&,unsigned ports=3);   // ports: the match's (bits)
struct Signals {
    bool atS,applied,atStart,go;
    unsigned hash[2];
    unsigned hold;                            // buttons held at the barrier, the controller type in bits 12-13
    bool holdKnown,holdAfter;
};
struct Offer {
    bool seeded,configured,suggestions,smallPieces,bundles,quality;       // quality: their leave says the match quality ended it
    bool haveInit;
    unsigned char init[32];
    unsigned seed;
    Setup setup;
    Signals status;
    GsMessage steps;                          // the peer's stage steps in a set ("x")
};
// No writes to game memory here. Only the caller that actually installed the
// sync block and task order may confirm application on the joining console.
struct Barrier {
    Signals local;
    bool mismatch,countdown,started,scheduled;
    unsigned releaseAt;
    bool enter(unsigned hi,unsigned lo,bool host);
    bool observe(const Signals& peer,bool host,unsigned now,unsigned rtt,bool gekkoReady);
};
}
