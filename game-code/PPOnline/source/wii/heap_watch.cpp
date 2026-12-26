// Test builds only (WII_CHAT_DEMO=1): every frame the largest free piece of every heap, and its smallest value in
// each scene, written to the log when the scene changes. "id:KB" (bytes for the Network and Syringe heaps), "+" in
// front when the heap moved since the scene before.
#if defined(WII_PLAYER) && defined(WII_CHAT_DEMO)
#include <gf/gf_memory_pool.h>
#include <OS/OSError.h>
extern "C" int sprintf(char*,const char*,...);
namespace wii {
void heapWatch(const char* scene) {
    enum { N=0x47 };
    static unsigned low[N],at[N],before[N],frames; static char now[24];
    auto table=(const volatile unsigned*)0x80494958;
    bool same=true;
    for(unsigned i=0;i<23;++i) { if(scene[i]!=now[i]) same=false; if(!scene[i]) break; }
    if(!same) {
        if(frames) {
            char line[400]; unsigned n=0;
            OSReport("[Heaps] scene %s, %u frames\n",now,frames);
            for(unsigned i=1;i<N;++i) {
                if(low[i]==~0u) continue;
                n+=unsigned(sprintf(line+n," %s%u:%u",at[i]!=before[i]?"+":"",i,i==6||i==60||i==61?low[i]:low[i]>>10));
                before[i]=at[i];
                if(n>110) { OSReport("[Heaps]%s\n",line); n=0; }
            }
            if(n) OSReport("[Heaps]%s\n",line);
            // The game's own count of the most that was ever in use (+0x18), so also what came and went within a frame.
            static const unsigned char peaks[]={5,6,46,58,60,61};
            n=0;
            for(unsigned i:peaks) n+=unsigned(sprintf(line+n," %u:%u",i,table[4*i+2]-*(unsigned*)(table[4*i+1]+0x18)));
            OSReport("[Heaps] least ever free%s\n",line);
        }
        unsigned i=0;
        for(;i<23 && scene[i];++i) now[i]=scene[i];
        now[i]=0; frames=0;
        for(i=0;i<N;++i) low[i]=~0u;
    }
    ++frames;
    for(unsigned i=1;i<N;++i) {
        const unsigned p=table[4*i+1],size=table[4*i+2];
        if(p<0x80000000u || p>=0x94000000u || !size) continue;
        const unsigned f=((gfMemoryPool*)p)->getMaxFreeBlockSize();
        at[i]=p;
        if(f<low[i]) low[i]=f;
    }
}
}
#endif
