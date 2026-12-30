// Rollback as a block of its own: packed inside PPOnline.rel (tools/gamecode/reltool.py pack), copied into the Sound
// heap and linked there at the session's first match (PPOnline/source/wii/rb_load.cpp). It stays for the session;
// its tables come and go with each match. The plugin itself has no room for it.
#include "wii/rb.h"
#include "wii/rb_api.h"
#include "wii/rb_check.h"
#include "wii/rb_game.h"
#include "wii/rb_replay.h"
namespace wii { namespace rb {
unsigned heapsEnd;
void (*atRender)();
#ifdef WII_RB_TEST
extern volatile unsigned testDelay;
#endif
namespace {
const Api api={Api::Version,&stats,&rerun,&atRender,start,stop,begin,has,confirm,restore,room,store,
    soundsBegin,soundsEnd,hideScene,waitForLoads,checksum,report,selfTest,
#ifdef WII_RB_TEST
    &testDelay,
#else
    nullptr,
#endif
    setPlayers,idle,lessLag,&speed,base
};
}
} }
extern "C" {
const wii::rb::Api* _prolog() {
    auto table=(const volatile unsigned*)0x80494958;
    unsigned end=0x90000000u;
    for(unsigned i=1;i<0x47;++i) {
        unsigned a=table[4*i+1],n=table[4*i+2];
        if(a>=0x90000000u && a<0x93800000u && n<=0x93800000u-a && a+n>end) end=a+n;
    }
    wii::rb::heapsEnd=end;
    wii::rb::l2Features();
    return &wii::rb::api;
}
void _epilog() {}
void _unresolved() {}
}
