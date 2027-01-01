#pragma once
// Input suggestions (the PC's Gprb::Suggest, core InputSuggest.h of PC 0.2.64; Slippi's, after Arte's
// "subframe rollback"): the controller is looked at more often than once a frame. When a look changes
// what the next frame's input would be in a way that can start or end an action (Meaningful), it goes
// to the other players at once as an 'S' datagram, tagged with the frame its change will first be in.
// They predict this player with it (Prediction::suggest) instead of the last input. Only predictions
// change: the game always runs on the real inputs, a wrong suggestion costs one rollback, and a
// player whose suggestions keep doing worse than their last input is not followed (the judge).
//
// On a Wii the looks come from the SI: while armed, the GameCube controllers are polled every 2 ms
// (SISetSamplingRate, as Melee Unlocked's Early inputs) and a polling handler copies each poll's raw
// words (the SDK's own InputBuffer, never the hardware registers: the game's read is untouched). The
// network worker decodes them as the game would (PADRead's origin clamp, P+'s light presses) on top of
// the newest real input and applies the PC's rules. The game's own pad pass is a look too, exact.
// Default on, like the PC; plugins/bo-nosg.bin turns it off both ways (PPR_GPRB_SUGGEST=0's switch).
namespace wii {
struct Transport;
namespace suggest {
// What happened since the session began (the bench reads boSuggest). Sender: as SenderStats.
struct Stats {
    unsigned off;                        // 1: off (the switch file, or the bench)
    unsigned armed, polls, samples, reports, sent, crossings, heldBack, tooLate, busy, localChanges;
    unsigned decodeOk, decodeBad, decodeOff;          // the SI decode against the game's own pass
    unsigned received, used, worse, ignored;          // the peers' (Prediction): taken, guesses changed, judged worse, players ignored
    unsigned rate;                                    // SI sampling rate before arming (ms)
    unsigned reused, skipped;                         // frames whose read was the one before's, or 2 or more fields after it
};
bool enabled();
void readSwitch();                  // once, at the main menu (plugins/bo-nosg.bin)
// A 1v1 match with a GameCube controller on channel `chan` (0-3) begins: suggestions go to the peer of
// `net` when `peerTakes`. No suggestion for a frame before `firstLive`, the match's first.
void arm(Transport* net,int chan,bool peerTakes,unsigned firstLive);
void disarm();
// The game thread gave GekkoNet the local input of `frame` (stream frame), read at `at` (time base).
void noteLocalInput(unsigned frame,unsigned at,const unsigned char* pad);
// The pad thread's pass: the game's own read of this controller (exact), at `at`.
void padPass(const unsigned char* pad,unsigned at);
// The network worker, every millisecond: the SI's looks since the last call.
void pump();
// GekkoNet's suggestion judge for gfPadStatus inputs (InputSuggest.cpp WorseCost).
unsigned worseCost(const unsigned char* previous,const unsigned char* suggested,const unsigned char* real);
}
}
extern "C" wii::suggest::Stats boSuggest;
