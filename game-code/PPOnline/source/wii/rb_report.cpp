// The running match's figures in the game's log when it ends (rb_stats.h), also each heap's smallest
// free block. In the module: the plugin has no room for the text.
#ifdef WII_ROLLBACK_MODULE
#include "wii/rb_api.h"
namespace wii { namespace rb {
void report(const Match& m,bool on) {
    auto say=(void(*)(const char*,...))0x801d8600; // OSReport
    say("[BO-RB] match on=%u reason=%u fail=%u@%u frames=%u rollbacks=%u deepest=%u guessed=%u waits=%u longest=%ums compared=%u desyncs=%u limit=%u\n",
        on,m.reason,m.fail,m.failFrame,m.frames,m.rollbacks,m.deepest,m.guessed,m.waits,m.longestMs,m.checks,m.desyncs,m.limit);
    say("[BO-RB] us frame=%u again=%u snapshot=%u restore=%u images=%u peak=%u most=%u\n",
        unsigned(m.cpu*4/243),unsigned(m.again*4/243),unsigned(m.snapshot*4/243),unsigned(m.restore*4/243),
        stats.images,stats.peakImages,stats.most);
    for(unsigned i=0;i<m.hitches && i<16;++i) { auto& h=m.hitch[i];
        say("[BO-RB] hitch frame=%u ms=%u why=%u limit=%u guessed=%u loads=%u status=%x,%x longest=%u passes=%u\n",h.frame,h.ms,h.why,h.limit,h.guessed,h.loads,h.status[0],h.status[1],h.longest,h.passes); }
    say("[BO-RB] memory %x %x copy %x %x wrong=%u dma=%u\n",speed.mem1,speed.mem2,speed.cpu,speed.dma,speed.wrong,speed.byDma);
    say("[BO-RB] spared=%u\n",stats.spared);
    say("[BO-RB] least free KB");
    for(unsigned i=1;i<0x47;++i) if(m.least[i]!=65535) say(" %u:%u",i,m.least[i]);
    say("\n");
}
} }
#endif
