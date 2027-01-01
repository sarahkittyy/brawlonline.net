// Rollback as a block of its own: packed inside PPOnline.rel (tools/gamecode/reltool.py pack), copied into the Sound
// heap and linked there on the session's first main menu (PPOnline/source/wii/rb_load.cpp). It stays for the session;
// its tables come and go with each match. The plugin itself has no room for it.
#include "wii/rb.h"
#include "wii/rb_api.h"
#include "wii/rb_check.h"
#include "wii/rb_game.h"
#include "wii/rb_replay.h"
#include "wii/rb_same.h"
namespace wii { namespace rb {
unsigned heapsEnd;
void (*atRender)();
#ifdef WII_RB_TEST
extern volatile unsigned testDelay;
#endif
namespace {
// As each match begins: on the menu, where the module is loaded, the fighters' heaps aren't there yet.
bool prepare(unsigned players) {
    auto table=(const volatile unsigned*)0x80494958;
    unsigned end=0x90000000u;
    for(unsigned i=1;i<0x47;++i) {
        unsigned a=table[4*i+1],n=table[4*i+2];
        if(a>=0x90000000u && a<0x93800000u && n<=0x93800000u-a && a+n>end) end=a+n;
    }
    heapsEnd=end;
    return setPlayers(players);
}
bool begins() {
    if(!start()) return false;
    readPadCode();
    return true;
}
const Api api={Api::Version,&stats,&rerun,&atRender,begins,stop,begin,has,confirm,restore,room,store,
    soundsBegin,soundsEnd,hideScene,waitForLoads,checksum,report,selfTest,
#ifdef WII_RB_TEST
    &testDelay,
#else
    nullptr,
#endif
    prepare,idle,lessLag,&speed,base,samePads
};
}
} }
extern "C" {
const wii::rb::Api* _prolog() {
    wii::rb::l2Features();
    return &wii::rb::api;
}
void _epilog() {}
void _unresolved() {}
}
