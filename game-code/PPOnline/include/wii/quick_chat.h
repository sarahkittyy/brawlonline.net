#pragma once
namespace wii {
// One instance per local GameCube port. Only return a preset index to
// the authenticated chat layer. Never serialize chat on the input link.
struct QuickChat {
    unsigned opened=0, previous=0;
    int group=-1;
    bool cancelHeld=false;
    int filter(unsigned short& buttons, unsigned ms, unsigned presets,
               bool characterSelect, bool rules, bool chatReady) {
        constexpr unsigned B=0x200, directions=15;
        unsigned pressed=buttons & ~previous;
        previous=buttons;
        if(!characterSelect || rules || !chatReady || !(presets&0xffff)) {
            group=-1;
            cancelHeld=false;
            return -1;
        }
        if(group>=0 && ms-opened>=3000) group=-1;
        buttons &= ~directions;
        if(!(buttons&B)) cancelHeld=false;
        if((buttons&B) && (cancelHeld || group>=0)) {
            buttons &= ~B;
            group=-1;
            cancelHeld=true;
            return -1;
        }
        unsigned edge=pressed & directions;
        if(!edge || (edge & (edge-1)) || (buttons&B)) return -1;
        int d=edge==8?0:edge==2?1:edge==4?2:3;
        if(group<0) {
            if(presets & (15u<<(4*d))) { group=d; opened=ms; }
            return -1;
        }
        int slot=4*group+d;
        group=-1;
        return (presets & (1u<<slot)) ? slot : -1;
    }
};
}
