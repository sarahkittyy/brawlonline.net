// The test fixture's simulated rollback (staging.cpp probe): not in a player's build.
#ifndef WII_PLAYER
#include "wii/play.h"
namespace wii {
bool Play::start(Link& stream,Simulation game,Prediction::Judge judge) {
    link=nullptr;
    if(!stream.ready() || stream.next || !sim.begin(game,judge)) return false;
    link=&stream;
    return true;
}
bool Play::reconcile() {
    if(!link || !link->ready() || sim.fault || link->next!=unsigned(sim.remote.confirmed+1))
        return false;
    while(link->next<unsigned(sim.next) && link->next<link->received) {
        unsigned f=link->next;
        Link::Pad own,other;
        if(!link->consume(f,own,other) || !sim.accept(f,other.data)) {
            sim.fault=true;
            return false;
        }
    }
    return true;
}
bool Play::advance() {
    if(!reconcile()) return false;
    unsigned f=unsigned(sim.next);
    if(f>=link->submitted) return false;
    if(f<link->received) {
        Link::Pad own,other;
        if(!link->consume(f,own,other) || !sim.known(own.data,other.data)) {
            sim.fault=true;
            return false;
        }
        return true;
    }
    return sim.advance(link->own[f%Link::Window].pad.data);
}
}
#endif
