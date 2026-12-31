#pragma once
namespace wii {
// The session owns the callbacks. Copy the pad before returning. A hint must
// only go to gekko_add_input_suggestion, never to confirmed input history.
using HintSink = void (*)(int frame,unsigned sequence,const unsigned char* pad);
struct InputLink {
    HintSink hint;
    bool peerAccepts,clearGone;
    unsigned sequence,sent,received;
    bool receive(const unsigned char*,unsigned);
    bool send(struct Transport&,int frame,const unsigned char* pad,bool padThread=false);
};
// In units of the same monotonic clock. The caller excludes resimulation,
// host-decoded pads and paused sessions. A missed sample falls back at loop top.
int earlyTarget(int loopFrame,int last,int delay,int sinceWindowStart,unsigned fieldTicks);
}
