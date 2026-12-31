#pragma once
#include "wii/link.h"
// The inputs of a match of 3 or 4 players (or of 2 on other ports than 1 and 2): one GekkoNet link
// per pair, every frame waits for everyone's real input. A player who leaves stops on the same
// frame for all: the others exchange GekkoNet's disconnect claims (backend.cpp SendPendingClaims,
// OnDisconnectClaim), the highest last input anyone holds counts, and from the next frame on the
// port is gone. No prediction here, so a frame past that point waits until the claims agree.
namespace wii {
struct Mesh {
    using Byte=unsigned char;
    enum : unsigned { ClaimHold=2000,ClaimStop=5000,ClaimEvery=200,ClaimInputs=20 };
    struct Peer {
        bool present,left;
        Link* link;                           // one of `links`: never null once the match began
        int claim[4],told[4];                 // by port of the leaver: their last frame, ours they were sent; -2 none
        unsigned raised,sent;                 // when this player left: our claim's last change and last sending
    } peer[4];                                // by in-game port
#if defined(WII_ROOMS_BLOCK) || defined(WII_SHARED_LINK_TEST)
    // The Wii submits identical local pads to every link. Mesh::room
    // checks every live peer before any of them overwrite an old pad.
    Link::Cell localHistory[Link::Window];
#endif
    Link links[3];                            // the others' (our own port needs none: 10.6 KB each)
    unsigned ports;                           // the match's ports (bits), ours too
    Byte local,firstPeer;
    bool failed;                              // inputs that can no longer be the same everywhere
    void begin(unsigned matchPorts,unsigned localPort,const Endpoint (&at)[4],unsigned magic,unsigned now);
    bool ready() const;                       // every remaining player's link is up
    bool submit(unsigned frame,const Link::Pad& pad);
    bool room(unsigned frame) const;          // submit(frame) has a place in every resend window
    // Everyone's pad for this frame, or false: not yet. `gone`: ports (bits) without a player now.
    bool consume(unsigned frame,Link::Pad (&pads)[4],unsigned& gone,unsigned now);
    bool accept(unsigned port,const Byte* wire,unsigned n,Transport& net,unsigned now);
    void leave(unsigned port,unsigned now);
    void pump(Transport& net,unsigned now);
    unsigned remaining() const;               // players still in, this one included
    unsigned sent() const { return submitted; }   // the next frame to submit
    unsigned handle(unsigned port) const { unsigned h=0; for(unsigned p=0;p<port;++p) h+=ports>>p&1; return h; }
private:
    int portOf(unsigned handle) const;
    bool settled(unsigned port,unsigned now) const;
    unsigned submitted;
};
}
