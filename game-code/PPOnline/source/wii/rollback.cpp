// The test fixture's simulated rollback (staging.cpp probe): not in a player's build.
#ifndef WII_PLAYER
#include "wii/rollback.h"
namespace wii {
bool Rollback::begin(Simulation backend,Prediction::Judge judge) {
    game=backend;
    next=0;
    corrections=replayed=maxDepth=stalls=0;
    remote.reset(judge);
    fault=!game.save || !game.restore || !game.step;
    return !fault;
}
bool Rollback::run(int f,bool replay) {
    int slot=f%Prediction::Window;
    auto other=remote.predict(f);
    if(!other || !game.save(game.ctx,slot,f) ||
       !game.step(game.ctx,f,local[slot].data,other,replay)) fault=true;
    return !fault;
}
bool Rollback::advance(const unsigned char* pad) {
    if(fault || !pad) return false;
    if(next-remote.confirmed>Prediction::Window) { ++stalls; return false; }
    for(unsigned i=0;i<64;++i) local[next%Prediction::Window].data[i]=pad[i];
    if(!run(next,false)) return false;
    ++next;
    return true;
}
bool Rollback::known(const unsigned char* pad,const unsigned char* other) {
    if(fault || !pad || !other || next!=remote.confirmed+1 || remote.through>=next) return false;
    if(remote.confirm(next,other)!=-1) return false;
    for(unsigned i=0;i<64;++i) local[next%Prediction::Window].data[i]=pad[i];
    if(!run(next,false)) return false;
    ++next;
    return true;
}
bool Rollback::accept(int f,const unsigned char* pad) {
    if(fault || f>=next) return false;
    int fix=remote.confirm(f,pad);
    if(fix<0) return fix==-1;
    if(!game.restore(game.ctx,fix%Prediction::Window,fix)) {
        fault=true;
        return false;
    }
    ++corrections;
    if(unsigned(next-fix)>maxDepth) maxDepth=next-fix;
    for(int p=fix;p<next;++p) {
        if(!run(p,true)) return false;
        ++replayed;
    }
    return true;
}
}
#endif
