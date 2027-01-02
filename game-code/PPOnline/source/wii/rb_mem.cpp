// Page protection and copy on write for rollback: include/wii/rb.h has the idea, ROLLBACK-NOTES.md at
// the top of this tree the design, the memory map and what only a real Wii can show.
#ifdef WII_ROLLBACK_MODULE
#include "wii/rb_api.h"
#include "wii/rb_replay.h"
#include "wii/rb_game.h"
namespace wii { namespace rb {
using U=unsigned;
Stats stats;
Speed speed;
volatile bool rerun;
namespace {
// Effective 0x8xxxxxxx and 0x9xxxxxxx through the page table; the same memory whole through three BATs
// at 0x4xxxxxxx and 0x5xxxxxxx, where nothing traps and no TLB entry is used: everything in this file
// reads and writes the game's memory there. (The 750's caches go by physical address.)
enum : U { Alias=0x40000000u, Page=4096, HtabBytes=0x40000u };
enum : U { Vsid8=0x8000, Vsid9=0x9000 }; // low 12 bits clear: a page's group is its index's low 12 bits
enum : U { Arenas=17, MaxImages=3600 };
enum : U { Arena=0x540000u }; // of each heap's 0x553400; this module's own block is in the first
// Left free in the second: Zelda and Sheik load a whole costume when they change in a match, and the
// file is unpacked from a block of its size (unpack.cpp). The biggest in Project+ is 1,096,170 bytes.
enum : U { Costume=0x10d000u };
enum { Pages=0x8000, MaxRanges=448, MaxOpen=0x3000, MaxSpans=2*MaxRanges };
enum : unsigned char { InSet=1, Partial=2, Locked=4, View=8, HasRaw=0x40 };
struct Range { U lo,hi; };
// Entry code below uses the first fields by offset.
struct Entry { U r0,r1,r5[8],lr,ctr,xer,srr0,srr1,dar; };
struct Interval { U frame,first; };
struct Part { unsigned short page; unsigned char first,lines; }; // of a page that is only partly in the set: from its first 32 bytes to its last
struct State {
    Entry entry;
    U stack[256];
    unsigned char* flag;    // per page
    unsigned char* age;     // per page: the snapshot count at its last trap
    unsigned short* open;   // pages written since the last snapshot (not read only)
    unsigned short* lock;   // begin()'s own list
    unsigned short* image;  // per 4 KB image: whose page
    U* frames;              // per 4 KB image: where (alias)
    Range* range; U ranges;
    Part* span; U spans;     // by page
    U* htab; U scratch,book,tables;
    U capacity,head,tail,opened,count;
    Interval at[16]; U newest,oldest; // newest-oldest = snapshots held
    void* arena[Arenas]; U arenaBytes[Arenas];
    U bat[16],sdr1,sr8,sr9; // the data BATs as the game had them: upper, lower, 0 to 7
    U vector;
    volatile bool on,recording,lost;
    // Four fighters (setPlayers(4)): packed images. frames[0..capacity) hold raw images (head and tail count them,
    // first in first out), frames[capacity] is a spare page, the rest a ring of packed changes; pHead and pTail are
    // byte offsets into it, at[].first too.
    bool packed;
    U ringPages,ringBytes,pHead,pTail;
    U quick;                // the free slots from head to here have their image in the first memory (gather)
} s;

inline U pageOf(U a) { return ((a>>12)&0x3fff)|((a>>14)&0x4000); }
inline U addressOf(U p) { return 0x80000000u|((p&0x4000)<<14)|((p&0x3fff)<<12); }
inline volatile U* pteOf(U p) {
    U slot=p&0x4000?2+((p>>12)&3):(p>>12)&1;
    return s.htab+((p&0xfff)<<4)+slot*2;
}
// R and C set beforehand: the CPU then never writes to the table itself.
inline U pteLow(U p,bool locked) { return (addressOf(p)&0x1ffff000u)|0x182u|(locked?1u:0u); }
inline U irqOff() { U m; asm volatile("mfmsr %0":"=r"(m)); U n=m&~0x8000u; asm volatile("mtmsr %0"::"r"(n):"memory"); return m; }
inline void irqBack(U m) { asm volatile("mtmsr %0"::"r"(m):"memory"); }
inline U now() { U t; asm volatile("mftb %0":"=r"(t)::"memory"); return t; }
// tlbie drops both ways of one of the 64 classes.
void dropTlb() {
    for(U a=0;a<64*Page;a+=Page) asm volatile("tlbie %0"::"r"(a):"memory");
    asm volatile("sync":::"memory");
}
// This thread's own stack may lie in a page that was just locked. Its trap must not come in the middle
// of the bookkeeping below, where a register may hold a counter that the trap moves on: it comes here.
// Interrupts off, so nothing else is under the stack pointer. No frame in this file reaches 1 KB.
inline void settle() {
    asm volatile("stw 1,-8(1)\n\tstw 1,-1024(1)":::"memory");
}
inline void setPte(U p,bool locked) {
    volatile U* e=pteOf(p);
    e[1]=pteLow(p,locked);
    asm volatile("dcbf 0,%0"::"r"(e):"memory");
}
// 4 KB, both ends 32-byte aligned. Whole destination lines are claimed, not read, and the next source line is asked for
// while this one is stored: a console reads its second memory at some 140 MB/s, which is nearly all that a copy costs.
void copyLines(U to,U from,U lines,U ahead) {
    asm volatile(
        "mtctr %2\n\t"
        "1: dcbz 0,%0\n\t"
        "lwz 0,0(%1)\n\tlwz 5,4(%1)\n\tlwz 6,8(%1)\n\tlwz 7,12(%1)\n\t"
        "dcbt %3,%1\n\t"
        "stw 0,0(%0)\n\tstw 5,4(%0)\n\tstw 6,8(%0)\n\tstw 7,12(%0)\n\t"
        "lwz 0,16(%1)\n\tlwz 5,20(%1)\n\tlwz 6,24(%1)\n\tlwz 7,28(%1)\n\t"
        "stw 0,16(%0)\n\tstw 5,20(%0)\n\tstw 6,24(%0)\n\tstw 7,28(%0)\n\t"
        "addi %1,%1,32\n\taddi %0,%0,32\n\tbdnz 1b"
        :"+b"(to),"+b"(from):"r"(lines),"b"(ahead):"0","5","6","7","ctr","memory");
}
// The last line asks for nothing: behind the page there may be an image, which only DMA writes (below).
void copyPage(U to,U from) { copyLines(to,from,127,32); copyLines(to+Page-32,from+Page-32,1,0); }
// A part of a page, and the result also to memory, which the GPU reads.
void putBack(U to,U from,U bytes) {
    for(U i=0;i<bytes;i+=4) *(U*)(to+i)=*(const U*)(from+i);
    for(U a=to&~31u;a<to+bytes;a+=32) asm volatile("dcbst 0,%0"::"r"(a):"memory");
}
inline void storeLines(U a,U lines=128) { asm volatile("mtctr %1\n\t1: dcbst 0,%0\n\taddi %0,%0,32\n\tbdnz 1b":"+b"(a):"r"(lines):"ctr","memory"); }
inline void dropLines(U a) { asm volatile("li 0,128\n\tmtctr 0\n\t1: dcbi 0,%0\n\taddi %0,%0,32\n\tbdnz 1b":"+b"(a)::"0","ctr","memory"); }
// ---- The same by DMA, through the locked cache --------------------------------------------------------------------
// The processor's own copier reads the second memory three times as fast as its loads do, and leaves the game's data in
// the caches. It knows nothing of them, though: what is in a cache and newer goes to memory first, and what a cache
// holds of the destination is dropped. An image that a cache may hold has bit 0 set in s.frames; only the trap, a copy
// by the processor and a partial page make one. The game uses the locked cache inside a frame only and keeps nothing in
// it from one to the next (its main thread alone uses it); the last quarter is ours here, between two frames.
enum : U { Lc=0xe0003000u, Cached=1 };
bool byDma;                    // chosen on this machine (measure)
inline U hid2() { U v; asm volatile("mfspr %0,920":"=r"(v)::"memory"); return v; }
inline U dmaLeft() { return (hid2()>>24)&15; }
inline void dma(U memory,U load,U lines=0) { // 0: 128, a page
    asm volatile("mtspr 922,%0\n\tmtspr 923,%1"::"r"((memory&0x1fffffe0u)|lines>>2),"r"(Lc|(load?0x10u:0u)|(lines&3)<<2|2u):"memory");
}
// One page into the queue, or a stretch of it. Interrupts off, so that nothing comes between the four registers.
inline void dmaPage(U to,U from,U lines=0) {
    while(dmaLeft()>12) {}
    dma(from,1,lines); dma(to,0,lines);
}
// Everything through. The engine may still have two lines on their way to the bus when it says so.
inline void dmaWait() {
    while(dmaLeft()) {}
    const U t=now();
    while(now()-t<32) {}
}
void readBats();
inline U frameAt(U slot) { return s.frames[slot]&~U(Cached); }
#if defined(WII_BENCH) || defined(WII_RB_TEST)
// For the bench and the tests: each 1 is the old way again, to compare them in turns in one match (noneOpen: every
// snapshot then has just the pages its frame wrote).
volatile struct { char name[8]; U anyOrder,keepViews,wholePages,noneOpen; } old={{'B','O','R','B','O','L','D','1'}};
#endif
// The page (alias) kept in this slot's image.
void savePage(U slot,U from) {
    if(!byDma) { s.frames[slot]|=Cached; copyPage(frameAt(slot),from); return; }
    storeLines(from);
    if(s.frames[slot]&Cached) { dropLines(frameAt(slot)); s.frames[slot]&=~U(Cached); }
    asm volatile("sync":::"memory");
    const U level=irqOff();
    dmaPage(frameAt(slot),from);
    irqBack(level);
}
const Part whole={0,0,128};
const Part& spanOf(U p) {
    if(!(s.flag[p]&Partial)) return whole;
    U lo=0,hi=s.spans;
    while(lo<hi) { const U mid=(lo+hi)/2; if(s.span[mid].page<p) lo=mid+1; else hi=mid; }
#if defined(WII_BENCH) || defined(WII_RB_TEST)
    if(old.wholePages) return whole;
#endif
    return lo<s.spans && s.span[lo].page==p?s.span[lo]:whole;
}
// The first n of s.open into the images of s.lock, of a page that is only partly in the set just the stretch that has all of
// it: 37 of 239 pages, and a third of their bytes. First everything the caches have to do, then the copies: between two
// copies the same work waits for the bus and takes four times as long.
void savePages(U n) {
    if(!byDma) { for(U i=0;i<n;++i) savePage(s.lock[i],addressOf(s.open[i])-Alias); return; }
    for(U i=0;i<n;++i) {
        const U slot=s.lock[i];
        const Part& z=spanOf(s.open[i]);
        storeLines(addressOf(s.open[i])-Alias+32*z.first,z.lines);
        if(s.frames[slot]&Cached) { dropLines(frameAt(slot)); s.frames[slot]&=~U(Cached); }
    }
    asm volatile("sync":::"memory");
    for(U i=0;i<n;++i) {
        const Part& z=spanOf(s.open[i]);
        const U skip=32*z.first;
        while(dmaLeft()>12) {}
        const U level=irqOff();
        dmaPage(frameAt(s.lock[i])+skip,addressOf(s.open[i])-Alias+skip,z.lines&127);
        irqBack(level);
    }
}
// And back, whole pages. Interrupts off: a handler must not find half a page, nor bring an old line into the cache.
void restorePage(U to,U slot) {
    if(!byDma) { copyPage(to,frameAt(slot)); storeLines(to); return; }
    if(s.frames[slot]&Cached) { storeLines(frameAt(slot)); s.frames[slot]&=~U(Cached); }
    dropLines(to);
    asm volatile("sync":::"memory");
    dmaPage(to,frameAt(slot));
}
// The same for up to `Together` pages, the caches' work first; some 100 microseconds without interrupts.
enum : U { Together=8 };
void restorePages(const U* to,const U* slot,U n) {
    if(!byDma) {
        for(U i=0;i<n;++i) { const U level=irqOff(); restorePage(to[i],slot[i]); irqBack(level); }
        return;
    }
    for(U i=0;i<n;++i) if(s.frames[slot[i]]&Cached) { storeLines(frameAt(slot[i])); s.frames[slot[i]]&=~U(Cached); }
    const U level=irqOff();
    for(U i=0;i<n;++i) dropLines(to[i]);
    asm volatile("sync":::"memory");
    for(U i=0;i<n;++i) dmaPage(to[i],frameAt(slot[i]));
    dmaWait();
    irqBack(level);
}
// (Plain functions: this compiler gives two lambdas of one function the same name, and the linker keeps one.)
inline U trialWord(U k,U i,U w) { return 0x5a000000u^(k<<20)^(i<<12)^w*0x10001u; }
void trialFill(U slot,U k,U i) {
    U* p=(U*)frameAt(slot); s.frames[slot]|=Cached;
    for(U w=0;w<1024;++w) p[w]=trialWord(k,i,w);
}
bool trialSame(U slot,U k,U i) {
    const U* p=(const U*)frameAt(slot); s.frames[slot]|=Cached;
    for(U w=0;w<1024;++w) if(p[w]!=trialWord(k,i,w)) return false;
    return true;
}
void trialCold(U slot) {
    for(U a=frameAt(slot),n=0;n<Page;n+=32) asm volatile("dcbf 0,%0"::"r"(a+n):"memory");
    s.frames[slot]&=~U(Cached);
}
// Once a session, before the first snapshot: both ways to copy on this machine, right and how fast. The sources are
// newer in the cache than in memory and the destinations have old lines in it, as in a match; then once more from cold.
void measure() {
    static bool done;
    enum : U { Trial=8 };
    if(done || s.capacity<2*Trial) return;
    done=true;
    for(U k=0;k<2;++k) {
        if(k && !(hid2()&0x10000000u)) { speed.wrong=1; break; }
        byDma=k!=0;
        U wrong=0,ticks[2];
        for(U i=0;i<Trial;++i) { trialFill(i,k,i); trialFill(Trial+i,k+2,i); }
        U level=irqOff();    // a line that isn't in the locked cache would be a machine check with them on
        for(U i=0;i<Trial;++i) savePage(Trial+i,frameAt(i));
        if(k) dmaWait();
        irqBack(level);
        for(U i=0;i<Trial;++i) { if(!trialSame(Trial+i,k,i)) wrong|=2; trialFill(i,k+4,i); }
        level=irqOff();
        for(U i=0;i<Trial;++i) restorePage(frameAt(i),Trial+i);
        if(k) dmaWait();
        irqBack(level);
        for(U i=0;i<Trial;++i) if(!trialSame(i,k,i)) wrong|=4;
        for(U way=0;way<2;++way) {
            for(U i=0;i<2*Trial;++i) trialCold(i);
            asm volatile("sync":::"memory");
            level=irqOff();
            const U t=now();
            for(U i=0;i<Trial;++i) if(way) restorePage(frameAt(i),Trial+i); else savePage(Trial+i,frameAt(i));
            if(k) dmaWait();
            asm volatile("sync":::"memory");
            ticks[way]=(now()-t)*10*4/243/Trial;  // tenths of a microsecond a page
            irqBack(level);
        }
        for(U i=0;i<2*Trial;++i) if(!trialSame(i,k,i%Trial)) wrong|=8;
        (k?speed.dma:speed.cpu)=ticks[0]<<16|(ticks[1]&0xffff);
        if(k) speed.wrong=wrong;
    }
    byDma=!speed.wrong && (speed.dma>>16)+(speed.dma&0xffff)<(speed.cpu>>16)+(speed.cpu&0xffff);
#ifdef WII_RB_COPY
    byDma=WII_RB_COPY!=0;   // test builds: one of the two
#endif
    speed.byDma=byDma;
}
// ---- Packed images: four fighters (setPlayers(4)) ----------------------------------------------------------------
// No fighter heap is idle with four, so the images have to be small. A page's first store in a snapshot's frame keeps
// its 4 KB raw, as before, but only until the page is packed: then what changed since that copy (the copy XOR the
// page now, the words that differ and the runs of equal ones between them) goes into a ring, and the page is locked
// again, so that its next store keeps a new copy. Each page's records join one to the next: XOR every record since a
// snapshot onto the page (after its raw copy, if it has one, is put back) and it is as at the snapshot, in any order.
// Packing happens while the game waits for the next refresh (idle), at the next snapshot (begin) for the rest, and in
// the trap itself when the raw copies run out. Words outside the rolled-back set are left out, so a page that is only
// partly in the set keeps the rest as it is.
enum : U { RecordMax=4+4*(1024+512) };
inline U ringFree() { return s.ringBytes-(s.pHead-s.pTail); }
inline U ringPage(U off) { return s.frames[s.capacity+1+(off>>12)%s.ringPages]; }
struct Cursor {
    U off,*w,left;
    inline U* at() { if(!left) { w=(U*)(ringPage(off)+(off&4095)); left=(4096-(off&4095))>>2; } --left; off+=4; return w++; }
};
// The oldest snapshots go until n bytes are free; never the one being recorded (then: lost).
bool ringRoom(U n) {
    while(ringFree()<n) {
        if(s.newest-s.oldest<2) { s.lost=true; return false; }
        ++s.oldest; ++stats.dropped;
        s.pTail=s.at[s.oldest&15].first;
    }
    return true;
}
// Offsets stay below 2^32: the ring's own size is taken off all of them now and then.
void normalize() {
    if(s.pTail<0x40000000u) return;
    const U d=s.pTail/s.ringBytes*s.ringBytes;
    s.pTail-=d; s.pHead-=d;
    for(U i=s.oldest;i!=s.newest;++i) s.at[i&15].first-=d;
}
// First range that ends past a (a binary search, as restore has it).
U rangeAt(U a) {
    U lo=0,hi=s.ranges;
    while(lo<hi) { U mid=(lo+hi)/2; if(s.range[mid].hi<=a) lo=mid+1; else hi=mid; }
    return lo;
}
// One record for page q: `was` (alias) XOR the page's alias copy `now`. Interrupts off. Integer only (the trap uses it).
bool pack(U q,const U* was,const U* now) {
    if(ringFree()<RecordMax && !ringRoom(RecordMax)) return false;
    const U base=addressOf(q);
    const bool partial=(s.flag[q]&Partial)!=0;
    auto x=[&](U i) -> U {
        U v=was[i]^now[i];
        if(partial && v) { const U a=base+4*i,r=rangeAt(a); if(r>=s.ranges || s.range[r].lo>a) v=0; }
        return v;
    };
    Cursor c{s.pHead,nullptr,0};
    U* head=c.at();
    U i=0;
    while(i<1024) {
        U z=0;
        while(i<1024 && !x(i)) { ++z; ++i; }
        if(i==1024) break;
        U j=i;
        // A literal run goes on over one equal word between two changed ones: one token less.
        while(j<1024 && (x(j) || (j+1<1024 && x(j+1)))) ++j;
        *c.at()=(z<<16)|(j-i);
        for(;i<j;++i) *c.at()=x(i);
    }
    const U words=(c.off-s.pHead)/4-1;
    if(!words) return true;          // no change at all: no record
    *head=(q<<16)|words;
    s.pHead=c.off;
    ++stats.records;
    return true;
}
// The raw copy in FIFO slot `slot` packed against the page now, and the page locked again. Interrupts off.
void packSlot(U slot) {
    const U q=s.image[slot];
    pack(q,(const U*)s.frames[slot],(const U*)(addressOf(q)-Alias));
    s.flag[q]=(s.flag[q]&~HasRaw)|Locked;
    setPte(q,true);
    asm volatile("sync\n\ttlbie %0\n\tsync"::"r"(addressOf(q)):"memory");
}
// The raw copies' FIFO is full (in the trap): its oldest one is packed.
bool claimPacked(U p,U& slot) {
    if(s.head-s.tail>=s.capacity) {
        packSlot(s.tail%s.capacity); ++s.tail; ++stats.checkpoints;
    }
    slot=s.head%s.capacity;
    s.image[slot]=(unsigned short)p;
    s.flag[p]|=HasRaw;
    ++s.head;
    if(s.head-s.tail>stats.peakImages) stats.peakImages=s.head-s.tail;
    return true;
}
// A page back as its raw copy has it (only the set's bytes).
void putPage(U p,U from) {
    const U to=addressOf(p);
    if(!(s.flag[p]&Partial)) { putBack(to-Alias,from,Page); return; }
    for(U k=rangeAt(to);k<s.ranges && s.range[k].lo<to+Page;++k) {
        U a=s.range[k].lo>to?s.range[k].lo:to,b=s.range[k].hi<to+Page?s.range[k].hi:to+Page;
        putBack(a-Alias,from+(a-to),b-a);
    }
}
// Free slots whose image is in the first memory go to the front, where the next ones are taken. The DMA reads that memory
// three times as fast as the second, and reading the images is most of what going back costs. It has room for about one
// snapshot of two fighters; going back frees that one and the frames played again fill it, so it is mostly the one read
// next time too (9 of 10 pages, before 1 or 2).
// Slots [from,to) have just become free. Interrupts off.
inline bool inFirst(U slot) { return s.frames[slot]<Alias+0x01800000u; }
void gather(U from,U to) {
    if(s.packed) return;
    if(int(s.quick-s.head)<0) s.quick=s.head;
#if defined(WII_BENCH) || defined(WII_RB_TEST)
    if(old.anyOrder) return;
#endif
    if(int(from-s.quick)<0) from=s.quick;
    if(from==to || int(to-from)<0) return;
    U i=from%s.capacity,q=s.quick%s.capacity;
    for(U n=to-from;n--;) {
        if(inFirst(i)) {
            const U a=s.frames[i]; s.frames[i]=s.frames[q]; s.frames[q]=a;
            ++s.quick; if(++q==s.capacity) q=0;
        }
        if(++i==s.capacity) i=0;
    }
}
// The snapshots before `tail` are not needed any more.
void freeTo(U tail) {
    const U was=s.tail;
    s.tail=tail;
    gather(was+s.capacity,tail+s.capacity);
}
// Room for one more image. Interrupts off. The oldest snapshot goes when the pool is full; the one
// being recorded cannot, and then counts as lost.
bool claim(U p,U& slot) {
    if(s.packed) return claimPacked(p,slot);
    if(s.head-s.tail>=s.capacity) {
        if(s.newest-s.oldest<2) { s.lost=true; return false; }
        ++s.oldest; ++stats.dropped;
        freeTo(s.at[s.oldest&15].first);
        if(s.head-s.tail>=s.capacity) { s.lost=true; return false; }
    }
    slot=s.head%s.capacity;
    s.image[slot]=(unsigned short)p;
    ++s.head;
    if(s.head-s.tail>stats.peakImages) stats.peakImages=s.head-s.tail;
    return true;
}
// A locked page is about to be written. Interrupts off.
inline void unlock(U p) {
    s.flag[p]&=~(Locked|View);
    if(s.opened<MaxOpen) s.open[s.opened++]=(unsigned short)p;
    if(s.recording) {
        U slot;
        if(claim(p,slot)) { s.frames[slot]|=Cached; copyPage(frameAt(slot),addressOf(p)-Alias); }
        // Written right after two snapshots in a row: copied with the next ones, without a trap.
        if(!s.packed && (unsigned char)(s.count-s.age[p])==1) s.flag[p]|=0x10;
        s.age[p]=(unsigned char)s.count;
    }
    setPte(p,false);
    asm volatile("sync":::"memory");
}
} // namespace

// The second level cache's features that the game's start leaves off: 64-byte fetches, a second castout buffer, a second
// miss under way. Reading memory is most of what a frame costs, and all of what a snapshot does. As libogc's L2Enhance
// has it, which much homebrew runs with: every cached line to memory, the cache emptied, then the bits. They stay on for
// the session: the processor's manual allows them to be set at any time, not to be taken back.
static U readSpeed(U a) {
    enum : U { Bytes=0x20000 };
    for(U i=0;i<Bytes;i+=32) asm volatile("dcbf 0,%0"::"r"(a+i):"memory");
    asm volatile("sync":::"memory");
    const U t=now();
    for(U i=0;i<Bytes;i+=32) (void)*(volatile U*)(a+i);
    const U ticks=now()-t;
    return Bytes*61/(ticks|!ticks);   // MB/s
}
// What the 64-byte fetches do to the game. It works a skeleton out in the locked cache: the matrices' lines go out of the
// caches, and the DMA puts the new ones into memory only. Its first and last line may be half of 64 bytes whose other half
// is something else's. When that was read in between, the old matrices came back into the second cache with it, and the
// processor went on with them. The last matrix of a fighter is the one the shield hangs on (Mario 285 bones, Link 308,
// Marth 333), 7 times its size while it is up, and its size on the screen comes from the rows in that line: shields
// the size of a fist, or jumping between small and big, for as long as the match's memory lies like that, in every mode.
// So those two lines go out once more right before the DMA. (A session does that for every line, boRbLcStore. View
// matrices are read by the GPU alone.)
static void dropEnds() {
    enum : U { At=0x8015d8c0u,To=0x801d7a38u,Room=0x800009c0u }; // LCStoreData's only way in; behind SkinStub (rb_replay.cpp)
    const U code[6]={
        0x7cc32a14,  // add r6,r3,r5
        0x38c6ffff,  // addi r6,r6,-1
        0x7c0018ac,  // dcbf 0,r3
        0x7c0030ac,  // dcbf 0,r6
        0x7c0004ac,  // sync
        0x48000000u|((To-Room-20)&0x3fffffcu)};
    if(*(const volatile U*)At!=(0x48000000u|(To-At))) return; // there already, or another game's code
    for(U i=0;i<6;++i) ((volatile U*)Room)[i]=code[i];
    DCFlushRange((const void*)Room,24); ICInvalidateRange((const void*)Room,24);
    *(volatile U*)At=0x48000000u|((Room-At)&0x3fffffcu);
    DCFlushRange((const void*)At,4); ICInvalidateRange((const void*)At,4);
}
void l2Features() {
    dropEnds();
    U hid4; asm volatile("mfspr %0,1011":"=r"(hid4));
    if(!(hid4&0x80000000u) || (hid4&0x24200000u)) return;
    const U level=irqOff();
    speed.mem1=readSpeed(0x80400000u)<<16; speed.mem2=readSpeed(0x91000000u)<<16;
    readBats();
    for(U i=0;i<16;i+=2) {
        const U up=s.bat[i],low=s.bat[i+1];
        if(!(up&2) || (low&0x20) || ((up>>28)!=8 && (up>>28)!=9)) continue;
        U a=up&0xfffe0000u,lines=(((up>>2)&0x7ff)+1)*4096;
        asm volatile("mtctr %1\n\t1: dcbf 0,%0\n\taddi %0,%0,32\n\tbdnz 1b":"+b"(a):"r"(lines):"ctr","memory");
    }
    asm volatile(
        "sync\n\tisync\n\t"
        "mfspr 5,1017\n\tclrlwi 5,5,1\n\tmtspr 1017,5\n\tsync\n\t"    // off
        "oris 5,5,0x20\n\tmtspr 1017,5\n\t"                               // emptied
        "1: mfspr 6,1017\n\tandi. 6,6,1\n\tbne 1b\n\t"
        "xoris 5,5,0x20\n\tmtspr 1017,5\n\t"
        "2: mfspr 6,1017\n\tandi. 6,6,1\n\tbne 2b\n\t"
        "sync\n\tmtspr 1011,%0\n\tisync\n\tsync\n\t"
        "oris 5,5,0x8000\n\tmtspr 1017,5\n\tsync\n\tisync"               // and on
        ::"r"(hid4|0x24200000u):"5","6","cr0","memory");
    speed.mem1|=readSpeed(0x80400000u)&0xffff; speed.mem2|=readSpeed(0x91000000u)&0xffff;
    irqBack(level);
}
// The protection fault, in C, called from trapEntry with translation on, interrupts off and its own
// stack. Integer instructions only: the interrupted code may own the FPU. Everything touched here is
// in pages that are never locked (start() checks that).
extern "C" __attribute__((used,noinline)) void boRbTrap(U address) {
    U p=pageOf(address);
#ifdef WII_RB_TEST
    if((s.flag[p]&(Locked|View))==(Locked|View)) { stats.viewPc[stats.viewTraps++&3]=s.entry.srr0; stats.viewAt=address; }
#endif
    if(s.flag[p]&Locked) { unlock(p); ++stats.traps; }
    else ++stats.spurious; // an old TLB entry
    asm volatile("tlbie %0\n\tsync"::"r"(address):"memory");
}
namespace {
// Reached from the stub at 0x300 with translation off, r3 the physical address of s.entry, r3/r4/CR
// in SPRG1-3 (the game's OS leaves those free). Saves what C may change, then runs with translation
// on. Every way back is one rfi to the store that trapped, which runs again.
__attribute__((naked)) void trapEntry() {
    asm volatile(
        "stw 0,0(3)\n\tstw 1,4(3)\n\t"
        "stw 5,8(3)\n\tstw 6,12(3)\n\tstw 7,16(3)\n\tstw 8,20(3)\n\t"
        "stw 9,24(3)\n\tstw 10,28(3)\n\tstw 11,32(3)\n\tstw 12,36(3)\n\t"
        "mflr 0\n\tstw 0,40(3)\n\t"
        "mfxer 0\n\tstw 0,48(3)\n\t"
        "mfsrr0 0\n\tstw 0,52(3)\n\t"
        "mfsrr1 0\n\tstw 0,56(3)\n\t"
        "mfdar 0\n\tstw 0,60(3)\n\t"
        "mfmsr 4\n\tori 4,4,0x30\n\tmtsrr1 4\n\t"
        "lis 4,1f@ha\n\taddi 4,4,1f@l\n\tmtsrr0 4\n\trfi\n\t"
        "1: oris 3,3,0x8000\n\t" // the physical address back to the cached one (0x8... or 0x9...)
        "addi 1,3,1072\n\t"      // the top of s.stack
        "li 4,0\n\tstw 4,0(1)\n\tstw 3,8(1)\n\t"
        "lwz 3,60(3)\n\t"
        "bl boRbTrap\n\t"
        "lwz 3,8(1)\n\t"
        "lwz 0,40(3)\n\tmtlr 0\n\t"
        "lwz 0,44(3)\n\tmtctr 0\n\t"
        "lwz 0,48(3)\n\tmtxer 0\n\t"
        "lwz 5,8(3)\n\tlwz 6,12(3)\n\tlwz 7,16(3)\n\tlwz 8,20(3)\n\t"
        "lwz 9,24(3)\n\tlwz 10,28(3)\n\tlwz 11,32(3)\n\tlwz 12,36(3)\n\t"
        "lwz 1,4(3)\n\t"
        "lwz 0,52(3)\n\tmtsrr0 0\n\t"
        "lwz 0,56(3)\n\tmtsrr1 0\n\t"
        "lwz 0,0(3)\n\t"
        "mfsprg 3,3\n\tmtcr 3\n\t"
        "mfsprg 4,2\n\tmfsprg 3,1\n\t"
        "rfi\n\t");
}
static_assert(__builtin_offsetof(Entry,r5)==8 && __builtin_offsetof(Entry,lr)==40 &&
              __builtin_offsetof(Entry,ctr)==44 && __builtin_offsetof(Entry,dar)==60,"trap frame");
static_assert(__builtin_offsetof(State,stack)==64 && sizeof(Entry)==64,"trap stack");

// The vector's first instruction becomes a branch to 24 words that the OS leaves unused behind its
// own copy (0x398-0x3FF): a protection fault goes to trapEntry, anything else on through the vector.
void writeVector() {
    volatile U* v=(volatile U*)0x80000300u;
    volatile U* w=(volatile U*)0x800003a0u;
    U frame=U(&s.entry)&0x3fffffffu,entry=U(&trapEntry)&0x3fffffffu;
    const U code[24]={
            0x7c7143a6,               // mtsprg 1,r3
            0x7c9243a6,               // mtsprg 2,r4
            0x7c600026,               // mfcr r3
            0x7c7343a6,               // mtsprg 3,r3
            0x7c7202a6,               // mfdsisr r3
            0x74630800,               // andis. r3,r3,0x0800
            0x41820024,               // beq +36
            0x3c600000|(frame>>16),   // lis r3
            0x60630000|(frame&65535), // ori r3,r3
            0x7c8902a6,               // mfctr r4
            0x9083002c,               // stw r4,44(r3)
            0x3c800000|(entry>>16),   // lis r4
            0x60840000|(entry&65535), // ori r4,r4
            0x7c8903a6,               // mtctr r4
            0x4e800420,               // bctr
            0x7c7342a6,               // mfsprg r3,3
            0x7c6ff120,               // mtcr r3
            0x7c9242a6,               // mfsprg r4,2
            0x7c7142a6,               // mfsprg r3,1
            s.vector,                 // the instruction the branch replaced
            0x4bffff14,               // b 0x304 (from 0x3f0)
            0x60000000,0x60000000,0x60000000};
    for(U i=0;i<24;++i) w[i]=code[i];
    DCFlushRange((const void*)w,96); ICInvalidateRange((const void*)w,96);
    v[0]=0x480000a0; // b 0x3a0
    DCFlushRange((const void*)v,4); ICInvalidateRange((const void*)v,32);
}

// Devices write by physical address, past every protection. Two functions of the game start all such
// writes into the set's heaps, and say so first (touch): the locked cache's DMA to memory, which the
// model code uses for its matrices, and IOS requests (disc, SD and USB reads).
//
// The game takes the matrices' old lines out of the caches before it works them out; the DMA puts the new ones into
// memory only. The copy of a page (unlock) in between, here or by a store next to them, reads the old ones back into
// the caches, and the processor then went on with them: about one write in 17 in a test match, a console's rollback
// only. So out with them once more, right before the DMA. IOS's answers need nothing: the game drops those lines when
// the answer is there. Dolphin shows none of it unless AccurateCPUCache is on.
//
// What that DMA writes are view matrices, and nothing else (every call is in the three functions of CalcView below; the
// other user of the locked cache, GameSpy's, doesn't run in a match): bones as the camera sees them, for the GPU only,
// worked out again for every picture from the world matrices, which are kept. So a page with nothing else in it stays as
// it is when the game goes back, and no snapshot copies it: 9 pages a fighter, which were written whole in every frame.
// But the memory may have been something else's at a snapshot, and be something else's again: a model goes away, a
// fighter changes into another. So what was there before the first matrices is kept as ever, and only then is the page a
// View. It is read only all the time, and a View no more as soon as anything else writes to it or the game goes back to
// before (restore).
// CalcView's nine calls of DCInvalidateRange come here: it drops the matrices' old lines before it works them out.
// Through the alias nothing traps.
extern "C" __attribute__((used)) void boRbViews(U a,U n) {
    U lo=(a+Page-1)&~(Page-1),hi=(a+n)&~(Page-1);
    if(lo>=hi || !s.on || s.packed || !gameMemory(a,n)) lo=hi=a+n;
#if defined(WII_BENCH) || defined(WII_RB_TEST)
    if(old.keepViews) lo=hi=a+n;
#endif
    auto drop=(void(*)(U,U))0x801d76bc;
    if(lo>a) drop(a,lo-a);
    if(a+n>hi) drop(hi,a+n-hi);
    for(U at=lo;at<hi;at+=Page) {
        const U p=pageOf(at);
        if((s.flag[p]&InSet) && (s.flag[p]&(Locked|View))!=(Locked|View)) {
            const U level=irqOff();
            if(s.flag[p]&Locked) unlock(p);        // its image; else it has one of this frame
            s.flag[p]=(s.flag[p]&~0x10)|Locked|View;  // not copied with the next snapshot either
            setPte(p,true);
            asm volatile("sync\n\ttlbie %0\n\tsync"::"r"(at):"memory");
            irqBack(level);
        }
        dropLines(at-Alias);
    }
}
inline bool isView(U a) {
#if defined(WII_BENCH) || defined(WII_RB_TEST)
    if(old.keepViews) return false;
#endif
    return s.on && (s.flag[pageOf(a)]&(Locked|View))==(Locked|View);
}
const U viewCalls[][2]={{0x801a3de8,0x480338d5},{0x801a3e1c,0x480338a1},{0x801a3e38,0x48033885},
    {0x801a429c,0x48033421},{0x801a42d0,0x480333ed},{0x801a42ec,0x480333d1},
    {0x801a4a84,0x48032c39},{0x801a4ab8,0x48032c05},{0x801a4ad4,0x48032be9}};
bool sparing;
void spareViews(bool on) {
    if(on==sparing) return;
    if(on) for(auto& c:viewCalls) if(*(const volatile U*)c[0]!=c[1]) return; // another game's code: all kept as before
    sparing=on;
    if(on) {
        const U to=U(&boRbViews),code[4]={0x3d800000|(to>>16),0x618c0000|(to&65535),0x7d8903a6,0x4e800420};
        for(U i=0;i<4;++i) ((volatile U*)ViewStub)[i]=code[i];
        DCFlushRange((const void*)ViewStub,16); ICInvalidateRange((const void*)ViewStub,16);
    }
    for(auto& c:viewCalls) {
        *(volatile U*)c[0]=on?0x48000001u|((ViewStub-c[0])&0x3fffffcu):c[1];
        DCFlushRange((const void*)c[0],4); ICInvalidateRange((const void*)c[0],4);
    }
}
extern "C" __attribute__((used)) void boRbLcStore(U to,U from,U blocks) {
    const U bytes=(blocks?blocks:128)*32;
    for(U a=to;a<to+bytes;a=(a&~(Page-1))+Page) if(!isView(a)) touch(a,1);
    // (Through the alias, where a read only page is none: Dolphin takes this for a store when it emulates the caches.)
    const U lines=s.on && gameMemory(to,bytes)?to-Alias:to;
    for(U a=0;a<bytes;a+=32) asm volatile("dcbf 0,%0"::"r"(lines+a):"memory");
    asm volatile("sync":::"memory");
    // LCStoreBlocks, 0x801d7974, as the game has it.
    U up=((blocks>>2)&31)|(to&0x1fffffffu),low=((blocks<<2)&12)|from|2;
    asm volatile("mtspr 922,%0\n\tmtspr 923,%1"::"r"(up),"r"(low):"memory");
}
extern "C" __attribute__((used)) void boRbRequest(const U* r) {
    if(!r) return;
    if(r[0]==3) touch(r[3],r[4]);
    else if(r[0]==6) touch(r[6],r[7]);
    else if(r[0]==7 && r[4]<16 && r[5]<16) {
        auto v=(const U*)(0x80000000u|(r[6]&0x1fffffffu));
        // The "input" ones too: the SD slot's read command has its data buffer among them.
        for(U i=0;i<r[4]+r[5];++i) touch(v[2*i],v[2*i+1]);
    }
}
__attribute__((naked)) void ipcEntry() {
    asm volatile(
        "stwu 1,-32(1)\n\tmflr 0\n\tstw 0,36(1)\n\tstw 3,8(1)\n\tstw 4,12(1)\n\t"
        "bl boRbRequest\n\t"
        "lwz 3,8(1)\n\tlwz 4,12(1)\n\tlwz 0,36(1)\n\tmtlr 0\n\taddi 1,1,32\n\t"
        // the four instructions the jump replaced, then on behind them
        "stwu 1,-32(1)\n\tmflr 0\n\tcmpwi 3,0\n\tstw 0,36(1)\n\t"
        "lis 12,0x8021\n\tori 12,12,0x2060\n\tmtctr 12\n\tbctr\n\t");
}
const U lcCode[4]={0x54a6f6fe,0x546300fe,0x7cc61b78,0x7cdae3a6};
// The OS switches the floating point registers between threads inside an exception (0x801d8534): it writes
// SRR1, then saves the old thread's registers into that thread's context and a flag into the new one's. Were
// one of them in a read-only page, our trap would come with its own SRR0 and SRR1 and the thread would go on
// with the trap's machine state. After its last store both are written again from the context it returns to.
const U fpuAt=0x801d85a8,fpuWas=0x80a40014,fpuHole=0x800007c0;
const U fpuCode[7]={0x80a4019c,0x60a52000,0x7cbb03a6,0x80a40198,0x7cba03a6,0x80a40014,0x481d7dd4};
void fpuSwitch(bool ours) {
    if(ours) for(U i=0;i<7;++i) ((volatile U*)fpuHole)[i]=fpuCode[i]; // stays afterwards
    const U jumpTo=0x48000000u|((fpuHole-fpuAt)&0x3fffffcu);
    if(ours) { DCFlushRange((const void*)fpuHole,28); ICInvalidateRange((const void*)fpuHole,28); }
    *(volatile U*)fpuAt=ours?jumpTo:fpuWas;
    DCFlushRange((const void*)fpuAt,4); ICInvalidateRange((const void*)fpuAt,4);
}
const U ipcCode[4]={0x9421ffe0,0x7c0802a6,0x2c030000,0x90010024};
bool same(U a,const U* want) {
    for(U i=0;i<4;++i) if(((const volatile U*)a)[i]!=want[i]) return false;
    return true;
}
bool inRam(U a,U n) { return gameMemory(a,n); }
bool add(U a,U n) {
    if(!n) return true;
    if(!inRam(a,n)) { stats.error=0x100; return false; }
    U lo=a&~3u,hi=(a+n+3)&~3u;
    // Sorted, joined with what it meets.
    U i=0;
    while(i<s.ranges && s.range[i].hi<lo) ++i;
    U j=i;
    while(j<s.ranges && s.range[j].lo<=hi) {
        if(s.range[j].lo<lo) lo=s.range[j].lo;
        if(s.range[j].hi>hi) hi=s.range[j].hi;
        ++j;
    }
    if(i==j) {
        if(s.ranges>=MaxRanges) { stats.error=0x101; return false; }
        for(U k=s.ranges;k>i;--k) s.range[k]=s.range[k-1];
        ++s.ranges;
    } else if(j>i+1) {
        for(U k=j;k<s.ranges;++k) s.range[i+1+k-j]=s.range[k];
        s.ranges-=j-i-1;
    }
    s.range[i]={lo,hi};
    return true;
}
bool cut(U lo,U hi) {
    for(U i=0;i<s.ranges;++i) {
        Range r=s.range[i];
        if(r.hi<=lo || r.lo>=hi) continue;
        if(r.lo<lo && r.hi>hi) {
            if(s.ranges>=MaxRanges) { stats.error=0x102; return false; }
            for(U k=s.ranges;k>i+1;--k) s.range[k]=s.range[k-1];
            ++s.ranges;
            s.range[i]={r.lo,lo}; s.range[i+1]={hi,r.hi};
            return true;
        }
        if(r.lo<lo) s.range[i].hi=lo;
        else if(r.hi>hi) s.range[i].lo=hi;
        else {
            for(U k=i+1;k<s.ranges;++k) s.range[k-1]=s.range[k];
            --s.ranges; --i;
        }
    }
    return true;
}
// gp-v29's heaps by their numbers in g_HeapInfos, without the third and fourth fighters' resource
// heaps: in a game of two nothing is ever allocated there, and the images live in them.
const unsigned char heaps[]={2,3,7,8,10,11,12,13,14,15,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,
    34,35,36,38,40,42,45,46,53,54,55,56};      // 20 and 21: the third and fourth fighters', unless the plan borrows them (a 1v1 always does)
// gp-v29's "add", joined. Its sound heaps and group table change only when a fighter is replaced
// (All-Star), which the Wii does not offer.
const U fixed[][2]={
    {0x800030c8,8},{0x80494e00,0x3c0},{0x804953b0,0x20},{0x804977b4,0xc},{0x8049dedc,0xc},
    {0x8049e020,0x40},{0x8049e570,0x30},{0x8049edd8,0x5068},{0x804a3de0,0x60},{0x804a3e60,0x30},
    {0x804a4580,0x40},{0x804a4680,0x20},{0x804a56c0,0x20},{0x804a5700,0x20},{0x804a5740,0x20},
    {0x804a7f40,0x40},{0x804a9a80,0xb20},{0x804aa640,0x40},{0x804aa6e0,0x40},{0x804aa740,0x2e0},
    {0x804adb20,0x140},{0x804adc80,0x100},{0x804afa80,0x20},{0x80584080,0x20},{0x80588000,0x4c0},
    {0x8059c480,0x40},{0x8059c690,8},{0x8059e900,0x40},{0x8059ff58,4},{0x805a0000,0x40},
    {0x805a0080,8},{0x805a00b8,8},{0x805a0100,0x80},{0x805a0280,0x80},{0x805a0340,0x40},
    {0x805a03c0,0x40},{0x805a0420,8},{0x805a7400,0x2000},{0x805b4e80,0x1b4},{0x805b5054,0x10c},
    {0x805b6200,0x200},{0x805b69e0,0x280},{0x805b6d20,0x740},{0x805b7480,0x1e0},{0x805b8a00,0x140},
    {0x805baf04,0x700},{0x805bb608,0x238},{0x805bb860,0x20},{0x805bbfc0,0x4c8},{0x805bf860,0x5760},
    {0x805ca1c0,0xa0},{0x807824d4,4},{0x935f0000,0x2200}};
bool borrowed(U heap);
// The Wii Remotes' driver (Broadcom's, in the SDK) has two pools of buffers in the WiiPad heap, 84 of its 90 KB, and hands
// them out from the radio's interrupts at any time; who has which, and where each list of free ones begins and ends, is in
// its own memory (0x804fd448 on), which is not in the set. Put back alone, the buffers' links end that list early: the next
// one asked for is at address 0, and the console stops, often minutes later (bug #1300). The rest of the heap is the game's
// own, its queue of pads among it, and has to go back.
bool cutRemotePools() {
    enum : U { Starts=0x80525eb8u,Ends=0x80525edcu,Fixed=5,Pools=9 }; // the first five pools are in the driver's own memory
    for(U i=Fixed;i<Pools;++i) {
        const U lo=((const volatile U*)Starts)[i],hi=((const volatile U*)Ends)[i];
        if(lo<hi && gameMemory(lo,hi-lo) && !cut(lo,hi)) return false;
    }
    return true;
}
bool collect() {
    s.ranges=0;
    auto table=(const volatile U*)0x80494958;
    for(auto id:heaps) {
        if(borrowed(id)) continue;
        U a=table[id*4+1],n=table[id*4+2];
        if(!n) continue;
        if(!add(a,n)) return false;
    }
    U m=*(const volatile U*)0x800030c8;
    for(U i=0;m;++i) {
        if(i==64 || !inRam(m,0x40)) { stats.error=0x103; return false; }
        auto mod=(const volatile U*)m;
        U n=mod[3],t=mod[4];
        // (64 was the bound until 2026-12-20: the plugin itself has 68 sections since the rooms of 3 and 4 came, reason 260.)
        if(n>1024 || !inRam(t,8*n)) { stats.error=0x104; return false; }
        // Not this plugin's own data: the connection, the menus and this file live there.
        if(mod[0]!=20560) for(U k=0;k<n;++k) {
            U a=((const volatile U*)t)[2*k],b=((const volatile U*)t)[2*k+1];
            if(a && b && !(a&1) && !add(a,b)) return false;
        }
        m=mod[1];
    }
    for(auto& r:fixed) if(!add(r[0],r[1])) return false;
    // Never written back: the GPU's command ring before the System heap, a thread's stack, the effect
    // draw strategies (built once behind guards outside the set), the frame buffer's slots.
    // The live main-thread frame (observed SP 0x805b4e90) shares
    // a page with the game loop object at 0x805b4fd8. A packed delta
    // applied to a different call frame can overwrite its return address.
    // Keep the object in the set and leave the active stack below it alone.
    if(s.packed && !cut(0x805b4e80,0x805b4fd8)) return false;
    return cutRemotePools() && cut(0x80611f40,0x80611f60) && cut(0x805b7660,0x805b7680) && cut(0x804a3e90,0x804a4408) &&
           cut(0x805b5034,0x805b5054);
}
void mark() {
    for(U i=0;i<Pages;++i) s.flag[i]=s.age[i]=0;
    stats.setBytes=s.spans=0;
    for(U i=0;i<s.ranges;++i) {
        Range r=s.range[i];
        stats.setBytes+=r.hi-r.lo;
        for(U a=r.lo&~(Page-1);a<r.hi;a+=Page) {
            const U p=pageOf(a);
            if(r.lo<=a && r.hi>=a+Page) { s.flag[p]|=InSet; continue; }
            s.flag[p]|=InSet|Partial;
            const U first=r.lo>a?(r.lo-a)>>5:0,end=r.hi<a+Page?(r.hi-a+31)>>5:128;
            Part* z=s.span+s.spans-1;
            if(!s.spans || z->page!=p) { *++z={(unsigned short)p,(unsigned char)first,0}; ++s.spans; }
            z->lines=(unsigned char)(end-z->first);
        }
    }
    stats.ranges=s.ranges;
}
bool clear(U a,U n) {
    for(U p=a&~(Page-1);p<a+n;p+=Page) if(s.flag[pageOf(p)]&InSet) return false;
    return true;
}
void fillTable() {
    for(U i=0;i<HtabBytes/4;++i) s.htab[i]=0;
    for(U p=0;p<Pages;++p) {
        if(p<0x4000?p>=0x1800:false) continue;
        volatile U* e=pteOf(p);
        bool locked=(s.flag[p]&InSet)!=0;
        if(locked) s.flag[p]|=Locked;
        e[1]=pteLow(p,locked);
        e[0]=0x80000000u|((p&0x4000?U(Vsid9):U(Vsid8))<<7)|((addressOf(p)>>22)&0x3f);
    }
    DCFlushRange(s.htab,HtabBytes);
}
void readBats() {
    asm volatile("mfspr %0,536":"=r"(s.bat[0])); asm volatile("mfspr %0,537":"=r"(s.bat[1]));
    asm volatile("mfspr %0,538":"=r"(s.bat[2])); asm volatile("mfspr %0,539":"=r"(s.bat[3]));
    asm volatile("mfspr %0,540":"=r"(s.bat[4])); asm volatile("mfspr %0,541":"=r"(s.bat[5]));
    asm volatile("mfspr %0,542":"=r"(s.bat[6])); asm volatile("mfspr %0,543":"=r"(s.bat[7]));
    asm volatile("mfspr %0,568":"=r"(s.bat[8])); asm volatile("mfspr %0,569":"=r"(s.bat[9]));
    asm volatile("mfspr %0,570":"=r"(s.bat[10])); asm volatile("mfspr %0,571":"=r"(s.bat[11]));
    asm volatile("mfspr %0,572":"=r"(s.bat[12])); asm volatile("mfspr %0,573":"=r"(s.bat[13]));
    asm volatile("mfspr %0,574":"=r"(s.bat[14])); asm volatile("mfspr %0,575":"=r"(s.bat[15]));
}
// BAT 0 and 4 hold the two memories' first blocks. 2, 6 and 7 may hold more of them (a BAT wins over
// the page table, so none may be left over a tracked page). 1, 3 and 5 must be something else: the
// uncached mirrors and the locked cache.
bool batsKnown() {
    readBats();
    U hid4; asm volatile("mfspr %0,1011":"=r"(hid4));
    if(!(hid4&0x02000000u)) return false; // all eight in use
    if((s.bat[0]&0xfffe0003u)!=0x80000003u || (s.bat[1]&0xfffe0000u)) return false;
    if((s.bat[8]&0xfffe0003u)!=0x90000003u || (s.bat[9]&0xfffe0000u)!=0x10000000u) return false;
    for(U i=2;i<=10;i+=4) if((s.bat[i]&3) && ((s.bat[i]>>28)==8 || (s.bat[i]>>28)==9)) return false;
    return true;
}
// The alias of the first memory ends where that memory ends, at 24 MB, as the game's own BATs do. One BAT of 32 MB also gave
// 0x41800000 to 0x41ffffff, where no memory is, and those are the numbers 16 to 32 as floats: behind a branch that it has
// guessed wrong the processor already loads from whatever a register holds (seen at 0x801640ec with 30.3 for a pointer).
// Without a BAT or a page nothing is read then.
void map() {
    U level=irqOff();
    asm volatile("mfspr %0,25":"=r"(s.sdr1)); asm volatile("mfsr %0,8":"=r"(s.sr8));
    asm volatile("mfsr %0,9":"=r"(s.sr9));
    U sdr=(U(s.htab)&0x1fffffffu)|3u;
    // No load or store of data from the first mtspr to the last: the code comes through the IBATs.
    asm volatile(
        "sync\n\tmtspr 25,%0\n\tisync\n\t"
        "mtsr 8,%1\n\tmtsr 9,%2\n\tisync\n\t"
        "li 0,64\n\tmtctr 0\n\tli 5,0\n\t1: tlbie 5\n\taddi 5,5,4096\n\tbdnz 1b\n\tsync\n\t"
        "mtspr 540,%3\n\tmtspr 572,%3\n\tmtspr 574,%3\n\tisync\n\t"
        "mtspr 541,%4\n\tmtspr 540,%5\n\tisync\n\t"
        "mtspr 573,%8\n\tmtspr 572,%9\n\tisync\n\t"
        "mtspr 568,%6\n\tisync\n\t"
        "mtspr 536,%7\n\tisync\n\t"
        ::"r"(sdr),"r"(U(Vsid8)),"r"(U(Vsid9)),"r"(0u),"r"(2u),"r"(0x400001ffu),"r"(0x500007ffu),
          "r"(0x8000007fu),"r"(0x01000002u),"r"(0x410000ffu):"0","5","ctr","memory");
    s.on=true;
    // From here this file reaches its own tables by the BATs as well.
    s.htab=(U*)(U(s.htab)-Alias); s.flag-=Alias; s.age-=Alias;
    s.open=(unsigned short*)(U(s.open)-Alias); s.lock=(unsigned short*)(U(s.lock)-Alias);
    s.image=(unsigned short*)(U(s.image)-Alias);
    s.frames=(U*)(U(s.frames)-Alias); s.range=(Range*)(U(s.range)-Alias);
    s.span=(Part*)(U(s.span)-Alias);
    irqBack(level);
}
void unmap() {
    U level=irqOff();
    U a=s.bat[0],b=s.bat[4],c=s.bat[5],d=s.bat[8],e=s.sdr1,f=s.sr8,g=s.sr9,h=s.bat[12],i=s.bat[13],k=s.bat[14];
    s.on=s.recording=false;
    asm volatile(
        "sync\n\tmtspr 536,%0\n\tisync\n\t"
        "mtspr 568,%3\n\tisync\n\t"
        "li 0,0\n\tmtspr 540,0\n\tisync\n\tmtspr 541,%2\n\tmtspr 540,%1\n\t"
        "mtspr 572,0\n\tisync\n\tmtspr 573,%9\n\tmtspr 572,%7\n\tmtspr 574,%8\n\tisync\n\t" // 574's lower half was never touched
        "mtspr 25,%4\n\tmtsr 8,%5\n\tmtsr 9,%6\n\tisync\n\t"
        "li 0,64\n\tmtctr 0\n\tli 5,0\n\t1: tlbie 5\n\taddi 5,5,4096\n\tbdnz 1b\n\tsync\n\t"
        ::"r"(a),"r"(b),"r"(c),"r"(d),"r"(e),"r"(f),"r"(g),"r"(h),"r"(k),"r"(i):"0","5","ctr","memory");
    irqBack(level);
}
// Where the images live: heaps of the third and the fourth fighter, whom a game of two does not have.
// The first two must be free. The others are taken only when nothing at all is allocated in them, and
// then leave the rolled-back set (collect).
// The plan (setPlayers): which heaps, the ones before `need` required. Two fighters: as before. Three: only the fourth fighter's.
const unsigned char two[Arenas]={0x14,0x15,24,25,29,30,55,56},three[Arenas]={0x15,25,30,56,0,0,0,0};
// Four: no fighter heap is idle. What stays free the whole match outside the set: the Network heap (the tables, the
// first), the stage's and the menu's overlays. A margin of 64 KB stays in each.
const unsigned char four[Arenas]={6,51,52,18,19,20,21,22,23,24,25,40,42,14,31,13,15};
const unsigned char* plan=two; U needed=2;
bool borrowed(U heap) {
    // An active fighter still needs its game state tracked. Only the
    // interior of the snapshot allocation is excluded below.
    if(plan==four && ((heap>=18 && heap<=25) || heap==40 || heap==42 || heap==14 || heap==31 || heap==13 || heap==15)) return false;
    for(U i=0;i<Arenas;++i) if(s.arena[i] && plan[i]==heap) return true;
    return false;
}
bool memory() {
    auto table=(const volatile U*)0x80494958;
    for(U i=0;i<Arenas;++i) {
        const U id=plan[i],free=id?largestFree(id):0;
        U need=Arena;
        if(!id) need=0;
        else if(plan==four && i>=13) need=0; // last resort after counting actual pages
        else if(plan==four && i>=11) {
            // Info and menu heaps retain at least 224 KiB of contiguous
            // headroom. Leave all their other live pages in the snapshot.
            const U cap=id==40?0x40000u:0x20000u;
            need=free>0x40000u?(free-0x38000u)&~31u:0;
            if(need>cap) need=cap;
        } else if(plan==four && i>=7) {
            // Only consider a completely idle secondary resource pool.
            // Keep 96 KiB free and exclude only our allocated pages.
            const U whole=table[4*id+2];
            need=whole>0x20000u && free+0x100>=whole?(free-0x18000u)&~31u:0;
        } else if(plan==four && i>=3) {
            // Reserve at least 384 KiB of the largest contiguous block
            // and borrow no more than 512 KiB per fighter.
            need=free>0x70000u?(free-0x60000u)&~31u:0;
            if(need>0x80000u) need=0x80000u;
        } else if(plan==four) {
            need=free>0x30000u?(free-0x10000u)&~31u:0;
            if(need>Arena) need=Arena;
        } else if(i>=needed) {
            const U whole=table[4*id+2];
            need=whole>0x2000 && free+0x100>=whole?(free-0x100)&~31u:0;
        } else {
            if(i || plan==three) need=(table[4*id+2]-0x200-Costume)&~31u;     // the costume's room stays in the fourth fighter's heap
            if(need>Arena || free<need+0x100) need=0;
        }
        s.arena[i]=need?takeBlock(id,need):nullptr;
        s.arenaBytes[i]=s.arena[i]?need:0;
        if(i<needed && !s.arena[i]) { stats.error=1+i; return false; }
    }
    // A 2-player room with gaps also uses MeshRb. All layouts must
    // reserve the complete store, even if regular 1v1 needs only 4 KB.
    // With four players the alignment gap before the page table can
    // waste 256 KB. Put the metadata in OverlayStage when necessary.
    const U network=U(s.arena[0]), end=network+s.arenaBytes[0];
    U meta=0;
    U a=(network+Page-1)&~(Page-1);
    const U fixedBytes=2*Pages+4*MaxOpen+6*MaxImages+sizeof(Range)*MaxRanges+sizeof(Part)*MaxSpans;
    const U bytes=((fixedBytes+31)&~31u)+0x12c00+((bookBytes()+31)&~31u)+Api::MeshStoreBytes;
    U table2=(a+bytes+HtabBytes-1)&~(U(HtabBytes)-1);
    if(table2+HtabBytes>end && plan==four) {
        table2=(a+HtabBytes-1)&~(U(HtabBytes)-1);
        for(U i=1;i<3;++i) if(s.arena[i]) {
            const U start=(U(s.arena[i])+Page-1)&~(Page-1);
            if(start+bytes<=U(s.arena[i])+s.arenaBytes[i]) { meta=i; a=start; break; }
        }
        if(!meta) { stats.error=8; return false; }
    }
    if(table2+HtabBytes>end) { stats.error=8; return false; }
    const U begin=a;
    s.flag=(unsigned char*)a; a+=Pages;
    s.age=(unsigned char*)a; a+=Pages;
    s.open=(unsigned short*)a; a+=2*MaxOpen;
    s.lock=(unsigned short*)a; a+=2*MaxOpen;
    s.image=(unsigned short*)a; a+=2*MaxImages;
    s.frames=(U*)a; a+=4*MaxImages;
    s.range=(Range*)a; a+=sizeof(Range)*MaxRanges;
    s.span=(Part*)a; a+=sizeof(Part)*MaxSpans;
    s.scratch=(a+31)&~31u; a=s.scratch+0x12c00; // 320x240, 8 bits (rb_replay.cpp)
    s.book=a; a+=(bookBytes()+31)&~31u;
    // Mesh rollback only lives during a match. Reserve its input history
    // here, outside the pages tracked by the snapshotter.
    s.tables=a; a+=Api::MeshStoreBytes;
    if(a-begin!=bytes) { stats.error=8; return false; }
    s.htab=(U*)table2;
    U n=0;
    for(U i=0;i<Arenas;++i) if(s.arena[i]) {
        const U first=i==meta?a:U(s.arena[i]), last=U(s.arena[i])+s.arenaBytes[i];
        for(U p=(first+Page-1)&~(Page-1);p+Page<=last && n<MaxImages;p+=Page)
            if(p<table2 || p>=table2+HtabBytes) s.frames[n++]=(p-Alias)|1;   // 1: Cached, whatever the game had there
    }
    // Only fill a shortfall. Leave at least 512 KiB for items and
    // fighter techniques, 416 KiB for physics and 352 KiB for stage
    // instances. The ordinary plan never touches these heaps.
    if(plan==four && n<480) {
        const U reserve[]={512*1024,512*1024,416*1024,352*1024};
        const U cap[]={192*1024,192*1024,96*1024,64*1024};
        for(U i=13;i<Arenas && n<480;++i) {
            const U index=i-13, free=largestFree(plan[i]);
            if(free<=reserve[index]+Page*2) continue;
            U size=(free-reserve[index]-Page)&~31u;
            if(size>cap[index]) size=cap[index];
            if(size>(481-n)*Page) size=(481-n)*Page;
            void* block=takeBlock(plan[i],size);
            if(!block) continue;
            s.arena[i]=block; s.arenaBytes[i]=size;
            const U lo=(U(block)+Page-1)&~(Page-1);
            for(U p=lo;p+Page<=U(block)+size && n<480;p+=Page) s.frames[n++]=(p-Alias)|1;
        }
    }
    if(n<2) { stats.error=9; return false; }
    stats.images=s.capacity=n;
    // No delta compression in the exception handler. Wait for inputs
    // if the selected fighters leave too little space for one raw frame.
    if(plan==four && n<480) { stats.error=9; return false; }
    s.packed=false;
    if(s.packed) {
        // Keep more hot pages raw to avoid repeatedly trapping in the same frame (16 to 96), one spare (packing's stack), the rest the ring.
        U raw=n/2; raw=raw<16?16:raw>96?96:raw;
        if(n<raw+1+32) { stats.error=9; return false; }
        s.capacity=raw; s.ringPages=n-raw-1; s.ringBytes=s.ringPages*Page;
        stats.images=s.ringPages; stats.rawCap=raw; stats.packed=1;
    }
    return true;
}
} // namespace

// One word of the game's code at a time: a branch to four words of low memory (behind the OS's code in the
// 0x800 vector) that jump to `to`. The game's other threads can be stopped anywhere, also in the middle of a
// patched function or of our own code. One word is either the old or the new one for them; the four words and
// this whole module stay where they are for the session (rb_load.cpp), so they always find their way back. And
// the tables, which do go away with a match, are only used with interrupts off and only while s.on says so.
void hook(unsigned at,unsigned was,unsigned stub,unsigned to) {
    if(to) {
        const U code[4]={0x3d800000|(to>>16),0x618c0000|(to&65535),0x7d8903a6,0x4e800420};
        for(U i=0;i<4;++i) ((volatile U*)stub)[i]=code[i];
        DCFlushRange((const void*)stub,16); ICInvalidateRange((const void*)stub,16);
    }
    *(volatile U*)at=to?0x48000000u|((stub-at)&0x3fffffcu):was;
    DCFlushRange((const void*)at,4); ICInvalidateRange((const void*)at,4);
}
bool active() { return s.on; }
void* store() { return (void*)s.tables; }
void stop() {
    if(s.on) unmap();
    if(s.vector) { U level=irqOff(); U keep=s.vector; s.vector=0; irqBack(level);
        // Through the cached address again: the alias is gone.
        volatile U* v=(volatile U*)0x80000300u;
        level=irqOff();
        v[0]=keep; DCFlushRange((const void*)v,4); ICInvalidateRange((const void*)v,32);
        hook(0x801d7974,lcCode[0],LcStub,0); hook(0x80212050,ipcCode[0],IpcStub,0); patch(false); quietStores(false); fastReverb(false); fastLogic(0); fastDrawing(0); spareViews(false); fpuSwitch(false);
        irqBack(level);
    }
    for(U i=Arenas;i--;) if(s.arena[i]) { giveBlock(s.arena[i]); s.arena[i]=nullptr; }
}
bool setPlayers(unsigned n) {
    if(s.on || n<2 || n>4) return false;
    plan=n==4?four:n==3?three:two; needed=n==2?2:1;
    return true;
}
bool start() {
    if(s.on) return true;
    stats=Stats{};
    if(!memory()) { stop(); return false; }
    if(!collect()) { stop(); return false; }
    if(plan==four) for(U i=3;i<Arenas;++i) if(s.arena[i]) {
        const U lo=(U(s.arena[i])+Page-1)&~(Page-1);
        const U hi=(U(s.arena[i])+s.arenaBytes[i])&~(Page-1);
        if(lo>=hi || !cut(lo,hi)) { stop(); return false; }
    }
    mark();
    if(plan==four) for(U i=0;i<s.capacity;++i)
        if(!clear(frameAt(i)+Alias,Page)) { stats.error=3; stop(); return false; }
    // What the trap itself touches must never trap.
    if(!clear(U(&s),sizeof(s)) || !clear(U(&stats),sizeof(stats)) || !clear(U(s.flag),Page) ||
       !clear(frameAt(0)+Alias,Page) || !clear(frameAt(s.capacity-1)+Alias,Page)) { stats.error=3; stop(); return false; }
    const volatile U* v=(const volatile U*)0x80000300u;
    if(v[0]!=0x7c9043a6u) { stats.error=4; stop(); return false; } // mtsprg 0,r4: the OS's own vector
    if(!same(0x801d7974,lcCode) || !same(0x80212050,ipcCode) || *(const volatile U*)fpuAt!=fpuWas ||
       *(const volatile U*)0x801d854c!=0x7cbb03a6) { stats.error=6; stop(); return false; }
    if(!patchable()) { stats.error=7; stop(); return false; }
    if(!batsKnown()) { stats.error=5; stop(); return false; }
    s.head=s.tail=s.opened=s.count=s.newest=s.oldest=0;
    s.pHead=s.pTail=0;
    s.recording=s.lost=false;
    fillTable();
    // The trap first: this stack's own page is among the locked ones.
    replayReset(s.scratch,0,(void*)s.book);
    memset((void*)s.tables,0,Api::MeshStoreBytes);
    U level=irqOff();
    s.vector=v[0];
    fpuSwitch(true);
    writeVector();
    map();
    hook(0x801d7974,lcCode[0],LcStub,U(&boRbLcStore));
    hook(0x80212050,ipcCode[0],IpcStub,U(&ipcEntry));
    patch(true);
    quietStores(true); fastReverb(true); fastLogic(~0u); fastDrawing(~0u); spareViews(true);
    irqBack(level);
    measure();
    level=irqOff();
    s.quick=s.head; gather(s.head,s.tail+s.capacity);
    irqBack(level);
    return true;
}
// Is the trap exact on this machine? Once a session, before the first match that uses it: seven kinds of
// store into a read-only page of our own (the last two images, never the game's memory). Each must trap
// once, keep the page as it was, happen once and leave the registers right. 0: yes, else 10*kind+what.
// Other pages may trap in between (this stack's, a thread's context): only our own page counts.
static U testOnce() {
    if(!s.on || s.newest!=s.oldest || s.capacity<2) return 1;
    const U e=frameAt(s.capacity-1)+Alias,p=pageOf(e);
    if(s.flag[p]) return 2;
    s.frames[s.capacity-1]|=Cached;   // written as a page of its own below
    U* const a=(U*)(e-Alias);
    const Stats before=stats;
    U bad=0,level=irqOff();
    // The floating point registers are this thread's from here on: no switch comes in the middle.
    asm volatile("fmr 0,0":::"memory");
    auto images=[&](U from,U& slot) { U n=0; for(U i=from;i!=s.head;++i) if(s.image[i%s.capacity]==p) { slot=i%s.capacity; ++n; } return n; };
    for(U kind=1;kind<=7 && !bad;++kind) {
        auto base=[&](U i) { return 0x41100000u+(kind<<12)+i; };
        for(U i=0;i<Page/4;++i) a[i]=base(i);
        s.at[0]={0,0}; s.head=s.tail=s.oldest=0; s.newest=1; s.recording=true;
        settle(); // this stack's own page traps now, not below
        s.flag[p]=InSet|Locked; s.age[p]=0;
        setPte(p,true);
        asm volatile("sync\n\ttlbie %0\n\tsync"::"r"(e):"memory");
        const U first=s.head; U out=0,slot=0;
        switch(kind) {
        case 1: asm volatile("li 10,0x701\n\tstw 10,64(%0)"::"b"(e):"r10","memory"); break;
        case 2: asm volatile("li 28,0x701\n\tli 29,0x702\n\tli 30,0x703\n\tli 31,0x704\n\tstmw 28,4080(%0)"
                    ::"b"(e):"r28","r29","r30","r31","memory"); break;
        case 3: asm volatile("lfd 0,8(%1)\n\tstfd 0,32(%0)"::"b"(e),"b"(a):"fr0","memory"); break;
        case 4: asm volatile("dcbz 0,%0"::"r"(e+64):"memory"); break;
        case 5: asm volatile("mr 11,%1\n\tmr 12,%0\n\t.long 0xe00b0008\n\t.long 0xf00c0030" // psq_l, psq_st
                    ::"r"(e),"r"(a):"r11","r12","fr0","memory"); break;
        case 6: asm volatile("li 10,0x701\n\tmr 12,%1\n\tstwu 10,20(12)\n\tmr %0,12":"=r"(out):"r"(e):"r10","r12","memory"); break;
        case 7: asm volatile("li 10,0x701\n\tmtctr 10\n\tsth 10,24(%1)\n\tmfctr %0":"=r"(out):"b"(e):"r10","ctr","memory"); break;
        }
        const U trapped=images(first,slot);
        *(volatile U*)(e+256)=base(64); // open now: no second trap
        if(trapped!=1) bad=1;
        else if(images(first,slot)!=1) bad=2;
        else if((kind==6 && out!=e+20) || (kind==7 && out!=0x701)) bad=4;
        for(U i=0;i<Page/4 && !bad;++i) {
            U want=base(i);
            if(((const U*)frameAt(slot))[i]!=want) bad=5;
            if(kind==1 && i==16) want=0x701;
            else if(kind==2 && i>=1020) want=0x701+i-1020;
            else if(kind==3 && (i==8 || i==9)) want=base(i-6);
            else if(kind==4 && i>=16 && i<24) want=0;
            else if(kind==5 && (i==12 || i==13)) want=base(i-10);
            else if(kind==6 && i==5) want=0x701;
            else if(kind==7 && i==6) want=(want&0xffff)|0x7010000;
            if(a[i]!=want) bad=6;
        }
        if(bad) bad+=10*kind;
        // Ours out of the list of opened pages again; the game's own ones (the stack's) stay in it.
        U kept=0;
        for(U i=0;i<s.opened;++i) if(s.open[i]!=p) s.open[kept++]=s.open[i];
        s.opened=kept;
        s.flag[p]=0;
        setPte(p,false);
        asm volatile("sync\n\ttlbie %0\n\tsync"::"r"(e):"memory");
    }
    // And the OS's switch of the floating point registers, with the old owner's context in such a page.
    if(!bad) {
        volatile U* const owner=(volatile U*)0x800000d8u; const U mine=((volatile U*)0x800000d4u)[0];
        U msr,after; asm volatile("mfmsr %0":"=r"(msr));
        if((msr&0x2000) && mine) {
            for(U i=0;i<0x2c8/4;++i) a[i]=0;
            // The registers into our own context first: the switch loads them from there again.
            asm volatile("mr 5,%0\n\tmtctr %1\n\tbctrl"::"r"(mine),"r"(0x801d7e9cu):"r0","r3","r4","r5","ctr","lr","cr0","fr0","memory");
            s.flag[p]=InSet|Locked;
            setPte(p,true);
            asm volatile("sync\n\ttlbie %0\n\tsync"::"r"(e):"memory");
            const U first=s.head; U slot=0;
            *owner=e;
            asm volatile("mtmsr %1\n\tisync\n\tfmr 0,0\n\tmfmsr %0":"=r"(after):"r"(msr&~0x2000u):"memory");
            if(images(first,slot)!=1) bad=81;
            else if(after!=msr || *owner!=mine) bad=82;
            else if(!(a[0x1a0/4]&1)) bad=83;
            U kept=0;
            for(U i=0;i<s.opened;++i) if(s.open[i]!=p) s.open[kept++]=s.open[i];
            s.opened=kept;
            s.flag[p]=0;
            setPte(p,false);
            asm volatile("sync\n\ttlbie %0\n\tsync"::"r"(e):"memory");
        }
    }
    s.recording=s.lost=false;
    s.head=s.tail=s.newest=s.oldest=0;
    stats=before;
    irqBack(level);
    return bad;
}
// Three tries: a console must not lose rollback for the session by some chance this test did not think of.
unsigned selfTest() {
    U bad=0,tries=0;
    while(tries<3 && (bad=testOnce())) ++tries;
    stats.retries+=tries;
    return bad;
}
// ---- Packed images: the snapshot functions (four fighters) ----
namespace {
// Runs fn(arg) on the spare page as its stack: the game's thread stacks are in the rolled-back set, and a page being
// packed must not be written by the code that packs it. Interrupts stay on: anything that runs in between does so on
// this stack, which is outside the set (4 KB; nothing here nests deep).
__attribute__((naked,noinline)) U onStack(U (*fn)(U),U arg,U top) {
    asm volatile(
        "mflr 0\n\tstw 1,-8(5)\n\tstw 0,-4(5)\n\taddi 1,5,-64\n\tli 0,0\n\tstw 0,0(1)\n\t"
        "mtctr 3\n\tmr 3,4\n\tbctrl\n\t"
        "lwz 0,60(1)\n\tlwz 1,56(1)\n\tmtlr 0\n\tblr\n\t");
}
inline U spareTop() { return s.frames[s.capacity]+Alias+Page; }
// Raw copies packed while the game waits, oldest first, until the time base passes `until`.
U packUntil(U until) {
    U n=0;
    while(s.head!=s.tail && int(now()-until)<0) {
        const U level=irqOff();
        if(s.head!=s.tail && s.recording) { packSlot(s.tail%s.capacity); ++s.tail; ++n; }
        irqBack(level);
    }
    return n;
}
// Every raw copy of the frame that ends packed, then the new snapshot opened (begin).
U openSnapshot(U frame) {
    U level;
    for(;;) {
        level=irqOff();
        if(s.head==s.tail) break; // interrupts stay off: nothing comes between the last packing and the snapshot
        if(s.recording) packSlot(s.tail%s.capacity);
        ++s.tail;
        irqBack(level);
    }
    if(s.newest!=s.oldest) {
        const U n=s.pHead-s.at[(s.newest-1)&15].first,pages=(n+Page-1)/Page;
        stats.lastBytes=n;
        if(n>stats.mostBytes) stats.mostBytes=n;
        if(pages>stats.most) stats.most=pages;
    }
    if(s.newest-s.oldest>=Span) { ++s.oldest; ++stats.dropped; s.pTail=s.at[s.oldest&15].first; }
    normalize();
    ++s.count;
    U locks=0;
    for(U i=0;i<s.opened;++i) {
        const U p=s.open[i];
        if(!(s.flag[p]&Locked)) { s.flag[p]|=Locked; s.age[p]=(unsigned char)(s.count-1); s.lock[locks++]=(unsigned short)p; }
    }
    s.opened=0;
    s.at[s.newest&15]={frame,s.pHead};
    ++s.newest;
    s.recording=true;
    for(U i=0;i<locks;++i) setPte(s.lock[i],true);
    asm volatile("sync":::"memory");
    dropTlb();
    irqBack(level);
    return 0;
}
}
unsigned idle(unsigned ticks) {
    if(!s.packed || !s.on || !s.recording || s.lost || s.head==s.tail) return 0;
    const U t=now(),n=onStack(packUntil,t+ticks,spareTop());
    stats.packTicks+=now()-t;
    return n;
}
namespace {
bool beginPacked(unsigned frame) {
    if(!s.on || s.lost) return false;
    const U t=now();
    onStack(openSnapshot,frame,spareTop());
    stats.beginTicks=now()-t;
    return !s.lost;
}
void dropRaw() {
    for(U i=s.tail;i!=s.head;++i) s.flag[s.image[i%s.capacity]]&=~HasRaw;
    s.tail=s.head;
}
void confirmPacked(unsigned frame) {
    U level=irqOff();
    while(s.oldest!=s.newest && int(s.at[s.oldest&15].frame-frame)<=0) ++s.oldest;
    if(s.oldest==s.newest) { s.recording=s.lost=false; s.pTail=s.pHead; dropRaw(); }
    else s.pTail=s.at[s.oldest&15].first;
    normalize();
    irqBack(level);
}
bool restorePacked(unsigned frame) {
    if(!s.on || s.lost) return false;
    U k=s.oldest;
    while(k!=s.newest && s.at[k&15].frame!=frame) ++k;
    if(k==s.newest) return false;
    U t=now(),pages=0;
    U level=irqOff();
    s.recording=false; // this file's own stores go by the alias and never trap
    irqBack(level);
    // The raw copies first: each page as its last packing left it.
    for(U i=s.tail;i!=s.head;++i) { const U slot=i%s.capacity; putPage(s.image[slot],s.frames[slot]); ++pages; }
    // Then every change since the snapshot undone.
    Cursor c{s.at[k&15].first,nullptr,0};
    while(c.off!=s.pHead) {
        const U h=*c.at(),q=h>>16,base=addressOf(q)-Alias,end=c.off+4*(h&0xffff);
        U i=0;
        while(c.off!=end) {
            const U token=*c.at();
            i+=token>>16;
            for(U l=token&0xffff;l--;++i) ((U*)base)[i]^=*c.at();
        }
        for(U a=base;a<base+Page;a+=32) asm volatile("dcbst 0,%0"::"r"(a):"memory");
        ++pages;
    }
    asm volatile("sync":::"memory");
    level=irqOff();
    dropRaw();
    s.pHead=s.at[k&15].first; s.newest=k;
    if(s.oldest==s.newest) s.pTail=s.pHead;
    irqBack(level);
    stats.restorePages=pages;
    stats.restoreTicks=now()-t;
    return true;
}
}
unsigned room() { return s.packed?ringFree()/Page:s.capacity-(s.head-s.tail); }
bool has(unsigned frame) {
    for(U i=s.oldest;i!=s.newest;++i) if(s.at[i&15].frame==frame) return !s.lost;
    return false;
}
unsigned base(unsigned frame) {
    if(!s.lost) for(U i=s.newest;i!=s.oldest;) if(int(s.at[--i&15].frame-frame)<=0) return s.at[i&15].frame;
    return ~0u;
}
bool begin(unsigned frame) {
    if(s.packed) return beginPacked(frame);
    if(!s.on || s.lost) return false;
    U t=now(),kept=0;
    U level=irqOff();
#if defined(WII_RB_TEST) || defined(WII_BENCH)
    fastTurn();
#endif
#if defined(WII_RB_TEST) || defined(WII_BENCH)
    drawTurn(frame);
#endif
    if(s.newest!=s.oldest) {
        U n=s.head-s.at[(s.newest-1)&15].first;
        if(n>stats.most) stats.most=n;
    }
    if(s.newest-s.oldest>=Span) {
        ++s.oldest; ++stats.dropped;
        freeTo(s.at[s.oldest&15].first);
    }
    ++s.count;
    // A page written in every frame stays open and is copied below. One in sixteen times it is locked
    // anyway, to find the pages that went quiet. The rest is locked. (Over 3,400 frames of two matches written down, 7 of
    // 215 copies a frame are for a page that had gone quiet; no other rule tried, 2 to 128 frames, fixed or growing with
    // how long a page has been busy, would save 0.02 ms.)
    U locks=0;
    for(U i=0;i<s.opened;++i) {
        U p=s.open[i];
        if((s.flag[p]&0x10) && ((s.count+p)&15)
#if defined(WII_BENCH) || defined(WII_RB_TEST)
            && !old.noneOpen
#endif
            ) s.open[kept++]=(unsigned short)p;
        else s.lock[locks++]=(unsigned short)p;
    }
    s.opened=kept;
    // The new snapshot is open before anything is locked: this function's own stack is in one of these
    // pages, and its next store there traps like any other (interrupts off do not stop that).
    s.at[s.newest&15]={frame,s.head};
    ++s.newest;
    s.recording=true;
    asm volatile("":::"memory");
    for(U i=0;i<locks;++i) {
        U p=s.lock[i];
        s.flag[p]=(s.flag[p]&~0x10)|Locked;
        s.age[p]=(unsigned char)(s.count-1);
        setPte(p,true);
    }
    asm volatile("sync":::"memory");
    dropTlb();
    settle();
    irqBack(level);
    if(byDma) while(dmaLeft()) {} // the frame's own, long through
    U n=0;
    for(;n<kept;++n) {
        U slot;
        level=irqOff();
        const bool ok=claim(s.open[n],slot);
        irqBack(level);
        if(!ok) break;
        s.lock[n]=(unsigned short)slot;
    }
    savePages(n);
    stats.hot+=kept;
    if(byDma) while(dmaLeft()) {}
    stats.beginTicks=now()-t;
    return !s.lost;
}
void confirm(unsigned frame) {
    if(s.packed) { confirmPacked(frame); return; }
    U level=irqOff();
    while(s.oldest!=s.newest && int(s.at[s.oldest&15].frame-frame)<=0) ++s.oldest;
    if(s.oldest==s.newest) { s.recording=s.lost=false; freeTo(s.head); }
    else freeTo(s.at[s.oldest&15].first);
    irqBack(level);
}
#ifdef WII_RB_TEST
// After a way back: is every page again as its first image has it, in all that is in the set? Then junk into the pages of
// view matrices that no snapshot keeps: should the game's logic ever read one, the frames played again come out otherwise.
static void checkRestored(U first,U end) {
    for(U i=first;i!=end;++i) {
        const U slot=i%s.capacity,p=s.image[slot],at=addressOf(p); bool again=at==0x805b5000u;   // the refresh's interrupt counts in there
        for(U k=first;k!=i && !again;++k) again=s.image[k%s.capacity]==p;
        if(again) continue;
        const U from=frameAt(slot);
        if(!(s.frames[slot]&Cached)) dropLines(from);
        for(U k=rangeAt(at);k<s.ranges && s.range[k].lo<at+Page;++k) {
            const U a=s.range[k].lo>at?s.range[k].lo:at,b=s.range[k].hi<at+Page?s.range[k].hi:at+Page;
            for(U w=a;w<b;w+=4) if(*(const U*)(w-Alias)!=*(const U*)(from+w-at)) {
                if(!stats.wrong++) { stats.wrongAt=w; stats.wrongIs=*(const U*)(w-Alias); stats.wrongWas=*(const U*)(from+w-at); stats.wrongNow=now(); }
                break;
            }
        }
        if(!(s.frames[slot]&Cached)) dropLines(from);
        ++stats.proven;
    }
    for(U p=0;p<Pages;++p) if((s.flag[p]&(Locked|View))==(Locked|View)) {
        const U at=addressOf(p)-Alias;
        for(U w=0;w<Page;w+=4) *(U*)(at+w)=0x7fc00000u+w;
        storeLines(at); ++stats.junked;
    }
}
#endif
bool restore(unsigned frame) {
    if(s.packed) return restorePacked(frame);
    if(!s.on || s.lost) return false;
    U k=s.oldest;
    while(k!=s.newest && s.at[k&15].frame!=frame) ++k;
    if(k==s.newest) return false;
    U t=now(),first=s.at[k&15].first,pages=0,near=0;
    U level=irqOff();
    s.recording=false; // this file's own stores go by the alias and never trap
    irqBack(level);
    U n=0,some[Together],kept[Together];
    // The oldest image of a page is its state at the snapshot; later ones are passed over.
    for(U i=first;i!=s.head;++i) {
        U slot=i%s.capacity,p=s.image[slot];
        if(s.flag[p]&0x20) continue;
        level=irqOff(); s.flag[p]|=0x20; irqBack(level);
        ++pages; near+=inFirst(slot);
        const U to=addressOf(p),from=frameAt(slot);
        if(!(s.flag[p]&Partial)) {
            some[n]=to-Alias; kept[n]=slot;
            if(++n==Together) { restorePages(some,kept,n); n=0; }
            continue;
        }
        // Read by the processor: not from a line that was cached before the DMA wrote the image.
        if(!(s.frames[slot]&Cached)) { dropLines(from); s.frames[slot]|=Cached; }
        U lo=0,hi=s.ranges;
        while(lo<hi) { U mid=(lo+hi)/2; if(s.range[mid].hi<=to) lo=mid+1; else hi=mid; }
        for(;lo<s.ranges && s.range[lo].lo<to+Page;++lo) {
            U a=s.range[lo].lo>to?s.range[lo].lo:to,b=s.range[lo].hi<to+Page?s.range[lo].hi:to+Page;
            putBack(a-Alias,from+(a-to),b-a);
        }
    }
    restorePages(some,kept,n);
    asm volatile("sync":::"memory");
    for(U i=first;i!=s.head;++i) {
        U p=s.image[i%s.capacity];
        level=irqOff(); s.flag[p]&=~(0x20|View); irqBack(level);
    }
#ifdef WII_RB_TEST
    { const U from=now(); checkRestored(first,s.head); t+=now()-from; }
#endif
    level=irqOff();
    const U used=s.head,quick=s.quick;
    s.head=s.quick=first; s.newest=k;
    gather(first,used);
    gather(used,quick);
    if(s.oldest==s.newest) freeTo(s.head);
    irqBack(level);
    stats.quick=near;
    stats.restorePages=pages;
    stats.restoreTicks=now()-t;
    return true;
}
#ifdef WII_RB_TEST
volatile unsigned testDelay; // ticks another thread sleeps at every point where it may be stopped in here
static void dawdle() {
    U sp,msr; asm volatile("mr %0,1":"=r"(sp)); asm volatile("mfmsr %0":"=r"(msr));
    if(testDelay && (msr&0x8000) && !(sp>=0x805a5160u && sp<0x805b5160u)) ((void(*)(U,U))0x801e1a80)(0,testDelay);
}
#else
static inline void dawdle() {}
#endif
// Called by any thread. It may be stopped between two pages, and the match may end before it goes on: every
// look at the tables is one stretch with interrupts off that asks first whether they are still there.
void touch(unsigned a,unsigned n) {
    if(!n) return;
    a=0x80000000u|(a&0x1fffffffu);
    dawdle();
    for(U p=a&~(Page-1);p<a+n;p+=Page) {
        if(!inRam(p,1)) return;
        const U i=pageOf(p),level=irqOff();
        const bool on=s.on;
        if(on && (s.flag[i]&Locked)) {
            settle();
            if(s.flag[i]&Locked) {
                unlock(i);
                asm volatile("tlbie %0\n\tsync"::"r"(p):"memory");
                ++stats.touched;
            }
        }
        irqBack(level);
        if(!on) return;
        dawdle();
    }
}
} }
#endif
