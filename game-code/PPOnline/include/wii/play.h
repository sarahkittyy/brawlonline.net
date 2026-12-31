#pragma once
#include "wii/link.h"
#include "wii/rollback.h"
namespace wii {
// Drive on the single game thread. No network I/O or polling during replay.
struct Play {
    Rollback sim;
    Link* link;
    bool start(Link& stream,Simulation game,Prediction::Judge judge=nullptr);
    bool reconcile();
    bool advance();
};
}
