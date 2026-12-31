// A fault's registers and call stack in the log of a local build (WII_LOCAL). Nothing is sent
// anywhere: the port's own crash reports went to its authors' server, in plain HTTP.
#if defined(WII_PLAYER) && defined(WII_LOCAL)
#include <revolution/types.h>
#include <OS/OSContext.h>
#include <OS/OSError.h>
#include "online.h"

namespace wii {
void (*originalException)(unsigned,void*,unsigned,unsigned);
void captureException(unsigned error,void* ptr,unsigned dsisr,unsigned dar) {
    if(ptr && error!=8) {
        OSContext* c=(OSContext*)ptr;
        OSReport("[BO-Fault] %u pc %08x lr %08x dar %08x dsisr %08x r3 %08x r4 %08x r31 %08x\n",error,c->srr0,c->lr,dar,dsisr,c->gprs[3],c->gprs[4],c->gprs[31]);
        unsigned sp=c->gprs[1];
        for(unsigned i=0;i<14 && sp>=0x80004000 && sp<0x93400000 && !(sp&3);++i) {
            const unsigned* f=(const unsigned*)sp;
            OSReport("[BO-Fault]  frame %08x ret %08x\n",sp,f[0]>=0x80004000 && f[0]<0x93400000 ? ((const unsigned*)f[0])[1] : 0);
            sp=f[0];
        }
    }
    originalException(error,ptr,dsisr,dar);
}
}
#endif
