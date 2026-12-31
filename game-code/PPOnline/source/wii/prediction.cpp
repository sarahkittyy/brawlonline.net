#include "wii/prediction.h"
namespace wii {
void Prediction::reset(Judge cost) {
    confirmed=through=-1;
    for(auto& g:guesses) g.frame=-1;
    for(auto& b:real.data) b=0;
    ignored=false;
    debt=0;
    used=worse=0;
    judge=cost;
}
bool Prediction::suggest(int f,unsigned seq,const unsigned char* pad) {
    if(!pad || ignored || f<=confirmed || unsigned(f)-unsigned(confirmed)>64) return false;
    Guess* slot=guesses;
    for(auto& g:guesses) if(g.frame>confirmed && g.sequence==seq) return false;
    for(auto& g:guesses) {
        if(g.frame<=confirmed) { slot=&g; break; }
        if(g.sequence<slot->sequence) slot=&g;
    }
    slot->frame=f;
    slot->sequence=seq;
    for(unsigned i=0;i<64;++i) slot->pad.data[i]=pad[i];
    return true;
}
const Prediction::Guess* Prediction::newest(int f,bool exact) const {
    if(ignored) return nullptr;
    const Guess* best=nullptr;
    for(auto& g:guesses)
        if(g.frame>confirmed && g.frame<=f && (!exact || g.frame==f) &&
           (!best || g.sequence>best->sequence)) best=&g;
    return best;
}
void Prediction::fill(int f) {
    const Guess* g=newest(f,false);
    future[f%Window]=g?g->pad:real;
    if(g) for(unsigned i=0;i<64;++i) if(g->pad.data[i]!=real.data[i]) { ++used; break; }
}
const unsigned char* Prediction::predict(int f) {
    if(f<0 || f<confirmed || f>=0x7fffffff || f>through+1 || f-confirmed>Window) return nullptr;
    if(f==confirmed) return real.data;
    if(f>through) fill(++through);
    return future[f%Window].data;
}
int Prediction::confirm(int f,const unsigned char* pad) {
    if(!pad || f!=confirmed+1 || f>=0x7fffffff) return -2;
    if(judge && confirmed>=0 && !ignored) {
        if(debt) --debt;
        const Guess* g=newest(f,true);
        if(g) {
            const unsigned cost=judge(real.data,g->pad.data,pad);
            if(cost) ++worse;
            debt+=cost*200;
            ignored=debt>3000;
        }
    }
    bool wrong=false;
    for(unsigned i=0;i<64;++i) {
        if(f<=through && future[f%Window].data[i]!=pad[i]) wrong=true;
        real.data[i]=pad[i];
    }
    confirmed=f;
    if(through<f) through=f;
    if(wrong) for(int p=f+1;p<=through;++p) fill(p);
    return wrong?f:-1;
}
}
