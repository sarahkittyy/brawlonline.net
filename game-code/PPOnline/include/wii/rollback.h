#pragma once
#include "wii/prediction.h"
namespace wii {
// Backend owns the seven snapshots. Each save captures the state BEFORE f.
// In replay mode suppress all live reads and irreversible presentation events.
struct Simulation {
    void* ctx;
    bool (*save)(void*,int slot,int frame);
    bool (*restore)(void*,int slot,int frame);
    bool (*step)(void*,int frame,const unsigned char* local,const unsigned char* remote,bool replay);
};
struct Rollback {
    Prediction remote;
    Simulation game;
    Prediction::Pad local[Prediction::Window];
    int next;
    unsigned corrections,replayed,maxDepth,stalls;
    bool fault;
    bool begin(Simulation backend,Prediction::Judge judge=nullptr);
    // A false return without fault is flow control, retry the same local frame.
    bool advance(const unsigned char* pad);
    // If a real remote pad is available before this step, use it immediately.
    bool known(const unsigned char* pad,const unsigned char* other);
    // Caller delivers contiguous, de-duplicated frames already simulated locally.
    bool accept(int frame,const unsigned char* pad);
private:
    bool run(int f,bool replay);
};
}
