// What a frame played again must not do twice: sounds, pictures, rumble, waits for the screen.
// Ports of the desktop's GameplaySession.cpp (OnSoundAlloc, OnSoundAttached, OnSoundStop, ResimHide,
// RunIoWait). Her hooks run in the emulator; these are four calls and two functions of the game that
// point here while rollback is on (patch(true) to patch(false)) and are the game's own otherwise.
#ifdef WII_ROLLBACK_MODULE
#include "wii/rb_replay.h"
#include "wii/rb.h"
#include "wii/rb_game.h"
namespace wii { namespace rb {
using U=unsigned;
namespace {
enum { Frames=16, PerFrame=24, Sounds=48 };
struct Sound { U id,sound,handle,age; };
struct List { U frame,count; Sound at[PerFrame]; };
struct Age { U sound,age; };
// In the third fighter's empty heap with the snapshots, not in the plugin: used only while they are.
struct Book {
    List played[Frames],fresh,earlier; // each frame's newest run, this pass's, the run before not yet met
    Age ages[Sounds];                  // how often a sound object was handed out
};
Book* book;
#define played book->played
#define fresh book->fresh
#define earlier book->earlier
#define ages book->ages
U player,again,againAge,newest,ageNext;
bool passOpen,firstRun,stopping;
bool noSong; // a song that never got ready: no more waits for it in this match (the PC's strm_wait_off)

inline U& word(U a) { return *(U*)a; }
bool ram(U a) { return !(a&3) && gameMemory(a,4); }
// The game's main thread: its stack is the boot stack. Other threads' sounds are not a frame's.
bool mainThread() { U sp; asm volatile("mr %0,1":"=r"(sp)); return sp>=0x805a5160u && sp<0x805b5160u; }
bool listed(U sound,U manager) {
    if(!player) return false;
    U end=player+manager+8,node=word(end);
    for(U i=0;i<256 && ram(node) && node!=end;++i,node=word(node)) if(node-0xb8==sound) return true;
    return false;
}
Age* ageOf(U sound,bool make) {
    for(auto& a:ages) if(a.sound==sound) return &a;
    if(!make) return nullptr;
    Age* a=&ages[ageNext++%Sounds];
    a->sound=sound;
    return a;
}
bool alive(const Sound& e) {
    Age* a=ageOf(e.sound,false);
    return a && a->age==e.age && ram(e.sound) && word(e.sound+0x78)==e.id &&
           (listed(e.sound,0x38) || listed(e.sound,0x60) || listed(e.sound,0x88));
}
bool holds(const List& l,U sound,U age) {
    for(U i=0;i<l.count;++i) if(l.at[i].sound==sound && l.at[i].age==age) return true;
    return false;
}
}
// A sound is about to be allocated: 0 go on, 1 none (it already sounded), else the one that an
// earlier run of this frame started and that still plays: the handle gets it back.
extern "C" __attribute__((used)) U boRbSound(U id,U handle,U archive) {
    if(!passOpen || !mainThread()) return 0;
    player=archive;
    if(firstRun) return 0;
    for(U i=0;i<earlier.count;++i) {
        if(earlier.at[i].id!=id) continue;
        Sound e=earlier.at[i];
        earlier.at[i]=earlier.at[--earlier.count];
        if(!alive(e)) return 1;
        U back=word(e.sound+8);
        if(back && back!=handle && ram(back) && word(back)==e.sound) word(back)=0;
        word(e.sound+8)=0;
        again=e.sound; againAge=e.age;
        return e.sound;
    }
    return 0; // only the corrected input starts it
}
extern "C" __attribute__((used)) void boRbAttached(U handle,U sound,U id) {
    if(!passOpen || !mainThread()) return;
    U age;
    if(again==sound) { age=againAge; again=0; }
    else age=++ageOf(sound,true)->age;
    if(fresh.count<PerFrame) fresh.at[fresh.count++]={id,sound,handle,age};
}
// A frame played again stops a sound that has not started yet in its own time: leave it.
extern "C" __attribute__((used)) U boRbStops(U sound) {
    if(!passOpen || firstRun || stopping || !mainThread()) return 0;
    Age* a=ageOf(sound,false);
    if(!a) return 0;
    if(holds(earlier,sound,a->age)) return 1;
    for(auto& l:played) if(int(l.frame-fresh.frame)>0 && int(l.frame-newest)<=0 && holds(l,sound,a->age)) return 1;
    return 0;
}
void soundsBegin(unsigned frame) {
    List& l=played[frame%Frames];
    firstRun=int(frame-newest)>0;
    earlier.count=0;
    if(firstRun) newest=frame;
    else if(l.frame==frame) earlier=l;
    fresh.frame=frame; fresh.count=0;
    passOpen=true;
}
void soundsEnd() {
    if(!passOpen) return;
    passOpen=false;
    if(!firstRun) {
        // Started by the run that was wrong, not by this one: faded out over three frames.
        stopping=true;
        for(U i=0;i<earlier.count;++i) {
            Sound e=earlier.at[i];
            if(listed(e.sound,0x60) || !alive(e)) continue; // the music plays on
            for(U k=8;k<=12;k+=4) { U h=word(e.sound+k); if(h && (!ram(h) || word(h)!=e.sound)) word(e.sound+k)=0; }
            U vt=word(e.sound);
            if(ram(vt)) ((void(*)(U,int))word(vt+0x18))(e.sound,3);
        }
        stopping=false;
    }
    earlier.count=0;
    played[fresh.frame%Frames]=fresh;
}
namespace {
#define ALLOC(name,high,low) __attribute__((naked)) void name() { asm volatile( \
    "stwu 1,-64(1)\n\tmflr 0\n\tstw 0,68(1)\n\t" \
    "stw 3,8(1)\n\tstw 4,12(1)\n\tstw 5,16(1)\n\tstw 6,20(1)\n\tstw 7,24(1)\n\tstw 8,28(1)\n\tstw 9,32(1)\n\t" \
    "mr 3,8\n\tmr 4,28\n\tmr 5,27\n\tbl boRbSound\n\t" \
    "lwz 0,68(1)\n\tcmplwi 3,1\n\tblt 1f\n\tbeq 2f\n\t" \
    "mr 24,3\n\taddi 1,1,64\n\tlis 0,0x801c\n\tori 0,0,0x9c70\n\tmtlr 0\n\tblr\n\t" /* its success path */ \
    "2: li 3,0\n\tmtlr 0\n\taddi 1,1,64\n\tblr\n\t" \
    "1: mtlr 0\n\tlwz 3,8(1)\n\tlwz 4,12(1)\n\tlwz 5,16(1)\n\tlwz 6,20(1)\n\tlwz 7,24(1)\n\tlwz 8,28(1)\n\tlwz 9,32(1)\n\t" \
    "addi 1,1,64\n\tlis 12," high "\n\tori 12,12," low "\n\tmtctr 12\n\tbctr\n\t"); }
ALLOC(allocSequence,"0x801c","0xb13c")
ALLOC(allocStream,"0x801c","0xb4f4")
ALLOC(allocWave,"0x801c","0xb8ac")
#undef ALLOC
__attribute__((naked)) void attachSound() { asm volatile(
    "stwu 1,-32(1)\n\tmflr 0\n\tstw 0,36(1)\n\tstw 3,8(1)\n\tstw 4,12(1)\n\tmr 5,29\n\tbl boRbAttached\n\t"
    "lwz 3,8(1)\n\tlwz 4,12(1)\n\tlwz 0,36(1)\n\tmtlr 0\n\taddi 1,1,32\n\t"
    "lis 12,0x801c\n\tori 12,12,0xa79c\n\tmtctr 12\n\tbctr\n\t"); }
__attribute__((naked)) void stopSound() { asm volatile(
    "stwu 1,-32(1)\n\tmflr 0\n\tstw 0,36(1)\n\tstw 3,8(1)\n\tstw 4,12(1)\n\tbl boRbStops\n\t"
    "cmpwi 3,0\n\tlwz 3,8(1)\n\tlwz 4,12(1)\n\tlwz 0,36(1)\n\tmtlr 0\n\taddi 1,1,32\n\tbnelr\n\t"
    "stwu 1,-48(1)\n\tmflr 0\n\tstw 0,52(1)\n\tlis 0,0x4330\n\t"
    "lis 12,0x801b\n\tori 12,12,0xc694\n\tmtctr 12\n\tbctr\n\t"); }

// ---- pictures ----
// The render's start copies the picture the pass before drew to a free screen buffer, waiting for the
// screen when there is none, and clears the frame buffer (fn_80023AE4). A frame played again neither
// shows anything nor waits. The last one before the new frame draws what the new frame's start will
// show, so it needs a clean frame buffer: the same copy, into a small texture nobody reads.
U scratch; bool hide;
// The less-lag codes (tools/wii/lag_codes.py) copy a picture at the end of its own frame and only clear when the next one
// starts to draw. Project+'s code handler writes their branches again in every frame, so they cannot be hooked here:
// they look for a key in the frame buffer object (Ours) and come to RenderStub and EndStub while it is there. `undrawn`: frames
// played again drew over the picture that was shown last, so the next new frame clears without copying it once more.
enum : U { Screen=0x805b5030u, ClearNext=0x75, Order=0x76, Ours=0x77 };
bool less,undrawn;
struct Cleared { unsigned char* at; unsigned char was,now; } cleared[19];
U clearedCount;
U skinAt; // setUpSkinningMtx in sora_melee, 0: not as we know it, and it always runs
}
static void clearOnly(U buffer);
extern "C" __attribute__((used)) U boRbRenderStart(U buffer) {
    if(less) {
        if(rerun) { undrawn=true; return 1; }
        auto order=(volatile unsigned char*)(buffer+Order);
        *(volatile unsigned char*)(buffer+ClearNext)=*order!=2;
        if(*order!=1) { if(atRender) atRender(); return 0; } // the end of a frame: the game's own copy, without the clear
        clearOnly(buffer);
        return 1;
    }
    if(!rerun) { if(atRender) atRender(); return 0; }
    if(!hide) ((void(*)(U))0x80023ecc)(buffer);
    return 1;
}
// GXCopyDisp, called by fn_80023ECC alone among the patched calls.
extern "C" __attribute__((used)) void boRbCopy(U to,U clear) {
    if(!rerun && !undrawn) { ((void(*)(U,U))0x801f1d24)(to,clear); return; }
    U app=Screen; // gfFrameBuffer: +0x34 and +0x36, the size copied
    ((void(*)(U,U,U,U))0x801f1564)(0,0,*(unsigned short*)(app+0x34),*(unsigned short*)(app+0x36));
    ((void(*)(U,U,U,U))0x801f15c8)(320,240,1,1); // half size, 8 bits: 76,800 bytes
    ((void(*)(U,U))0x801f1e60)(scratch,1);
}
// What the `start` code does for a new frame: the picture copied last goes to its buffer once more, to clear the frame
// buffer behind it (0xf1: none was copied yet). After frames played again it is their drawing that is there: only cleared.
static void clearOnly(U buffer) {
    auto b=(volatile unsigned char*)buffer;
    if(b[6]!=0xf1) {
        const unsigned char next=b[7];
        b[7]=b[6];
        ((void(*)(U))0x80023ecc)(buffer);
        b[7]=next;
    }
    undrawn=false;
}
// The `end` code asks: 1, this frame was played again, no picture and no wait.
extern "C" __attribute__((used)) U boRbEnd() { return rerun?1:0; }
// ---- skins ----
// From a model's finished bones renderPre works out the matrices its skin is drawn with (setUpSkinningMtx, each fighter,
// item and weapon). Only the drawing reads them, so a frame nobody sees does without. The bones themselves stay, also the
// pass over all of them at the end of a turn: a fighter that comes back into play gets a new pose between that pass and
// its next turn, and its hurtboxes still have to find the old one. Left out, that was a desync. docs/wii.md.
extern "C" __attribute__((used)) U boRbSkin() { return rerun && hide?0:skinAt+4; }
namespace {
// In place of setUpSkinningMtx: asks above, and on with the game's own, whose first instruction is the last but one.
__attribute__((naked)) void skins() { asm volatile(
    "stwu 1,-32(1)\n\tmflr 0\n\tstw 0,36(1)\n\tstw 3,8(1)\n\tbl boRbSkin\n\t"
    "mr. 12,3\n\tlwz 3,8(1)\n\tlwz 0,36(1)\n\tmtlr 0\n\taddi 1,1,32\n\tbeqlr\n\t"
    "mtctr 12\n\tlwz 3,12(3)\n\tbctr\n\t"); }
__attribute__((naked)) void renderStart() { asm volatile(
    "stwu 1,-32(1)\n\tmflr 0\n\tstw 0,36(1)\n\tstw 3,8(1)\n\tbl boRbRenderStart\n\t"
    "cmpwi 3,0\n\tlwz 3,8(1)\n\tlwz 0,36(1)\n\tmtlr 0\n\taddi 1,1,32\n\tbnelr\n\t"
    "stwu 1,-16(1)\n\tmflr 0\n\tstw 0,20(1)\n\tstw 31,12(1)\n\t"
    "lis 12,0x8002\n\tori 12,12,0x3af4\n\tmtctr 12\n\tbctr\n\t"); }

struct Call { U at,was,to; };
struct Entry { U at,was[4],to; };
// Calls by `bl`: too far from this plugin, so through four words each in the part of the 0x400
// exception vector behind the OS's own code there, which nothing runs.
const Call calls[]={
    {0x801c9aac,0x48001691,U(&allocSequence)},{0x801c9b54,0x480019a1,U(&allocStream)},
    {0x801c9bfc,0x48001cb1,U(&allocWave)},{0x801c9c78,0x48000b25,U(&attachSound)},
    {0x80023fe0,0x481cdd45,U(&boRbCopy)}};
const Entry entries[]={
    {0x801bc684,{0x9421ffd0,0x7c0802a6,0x90010034,0x3c004330},U(&stopSound)},
    {0x80023ae4,{0x9421fff0,0x7c0802a6,0x90010014,0x93e1000c},U(&renderStart)}};
enum : U { CodesFrom=0x80566528u, CodesTo=0x80580000u }; // Project+'s code list (the card's gc.txt)
// A C2 code's branch at `at`, to a body that begins with these words.
bool codeAt(U at,U first,U second) {
    const U w=word(at);
    if((w&0xfc000003u)!=0x48000000u) return false;
    const U to=at+(U(int(w<<6)>>6)&~3u);
    return to>=CodesFrom && to<CodesTo-8 && word(to)==first && word(to+4)==second;
}
bool lessLagCodes() {
    return word(0x80023afc)==0x60000000 && word(0x80023fd0)==0x889e0075 && word(0x8002ba70)==0x60000000 &&
           codeAt(0x80023ae4,0x89830077,0x280c00a5) && codeAt(0x80023c98,0x806dbbdc,0x89830077);
}
enum : U { Hole=0x800004a0u, CallCount=sizeof(calls)/sizeof(*calls) };
// Where the match's module has it. Another build of the game's may have it elsewhere: then nothing is left out.
void findSkin() {
    skinAt=0;
    for(U m=word(0x800030c8),i=0;m && i<64;m=word(m+4),++i) if(word(m)==27) {
        const U at=(word(word(m+16)+8)&~3u)+0x9de8;
        if(word(at)==0x8063000c && word(at+4)==0x2c030000 && word(at+8)==0x4d820020) skinAt=at;
    }
}
enum : U { SkinStub=0x800009b0u };
bool patched; // the holes' words stay for the session (rb_mem.cpp, hook)
void put(U at,const U* w,U n) {
    for(U i=0;i<n;++i) ((volatile U*)at)[i]=w[i];
    DCFlushRange((const void*)at,4*n); ICInvalidateRange((const void*)at,4*n);
}
void jumpTo(U at,U to) {
    const U code[4]={0x3d800000|(to>>16),0x618c0000|(to&65535),0x7d8903a6,0x4e800420};
    put(at,code,4);
}
}
bool patchable() {
    for(auto& c:calls) if(word(c.at)!=c.was) return false;
    const bool codes=lessLagCodes();
    for(auto& e:entries) for(U i=codes && &e==&entries[1]?1:0;i<4;++i) if(word(e.at+4*i)!=e.was[i]) return false;
    less=codes;
    return true;
}
// Interrupts off.
void patch(bool on) {
    if(on==patched) return;
    patched=on;
    for(U i=0;i<CallCount;++i) {
        U hole=Hole+16*i,code=on?0x48000001|((hole-calls[i].at)&0x3fffffc):calls[i].was;
        if(on) jumpTo(hole,calls[i].to);
        put(calls[i].at,&code,1);
    }
    hook(entries[0].at,entries[0].was[0],StopStub,on?entries[0].to:0);
    if(on) findSkin();
    // The module goes with the match, maybe before this is switched off: only where our jump still is.
    if(skinAt && (on || word(skinAt)==(0x48000000u|((SkinStub-skinAt)&0x3fffffcu)))) hook(skinAt,0x8063000c,SkinStub,on?U(&skins):0);
    if(!less) { hook(entries[1].at,entries[1].was[0],RenderStub,on?entries[1].to:0); return; }
    if(on) { jumpTo(RenderStub,entries[1].to); jumpTo(EndStub,U(&boRbEnd)); }
    undrawn=false;
    *(volatile unsigned char*)(Screen+Ours)=on?0xa5:0; // last: the jumps are there
}
bool lessLag() { return less; }
unsigned bookBytes() { return sizeof(Book); }
void replayReset(unsigned scratchTexture,unsigned firstFrame,void* memory) {
    book=(Book*)memory;
    memset(book,0,sizeof(Book));
    for(auto& l:played) l.frame=firstFrame-1;
    fresh.count=earlier.count=0; newest=firstFrame-1; player=again=ageNext=0;
    passOpen=stopping=hide=noSong=false; clearedCount=0; scratch=scratchTexture;
}
// The scene's nine layers and the shadow pass off: their drawing only. The
// effects still draw, which is when the game frees the finished ones. Put back at the next loop top,
// unless the game wrote the byte itself.
void hideScene(bool on) {
    if(!on) {
        for(U i=0;i<clearedCount;++i) if(*cleared[i].at==cleared[i].now) *cleared[i].at=cleared[i].was;
        clearedCount=0; hide=false;
        return;
    }
    U root=word(0x8059ff80);
    hide=true;
    if(!ram(root) || !ram(root+0x50c)) return;
    auto clear=[](unsigned char* p,unsigned char now) { cleared[clearedCount++]={p,*p,now}; *p=now; };
    for(U k=0;k<9;++k) {
        auto flags=(unsigned char*)(root+0x399+0x18*k),copy=(unsigned char*)(root+0x4f8+2*k);
        if(*flags&0x80) clear(flags,*flags&0x7f);
        if(copy[0] && copy[1]<0x80) clear(copy+1,0xff);
    }
    auto shadow=(unsigned char*)(root+0x464);
    if(*shadow&0x40) clear(shadow,*shadow&~0x40);
}
// A load asked for in a frame is done before the next one, on every machine and in every run of the
// frame: the files' two queues, the sound loader, a song being prepared.
namespace {

U songs() {
    U n=0,end=player+0x60+8,node=word(end);
    for(U i=0;i<16 && ram(node) && node!=end;++i,node=word(node)) {
        U f=word(node-0xb8+0x190),error=word(node-0xb8+0x194);
        if(f>>24 && (f>>16&255) && !(f&255) && !(error>>24)) ++n;
    }
    return n;
}
U loading() {
    U n=0;
    if(U m=word(0x8059fff4)) for(U o=8;o<=12;o+=4) {
        U q=word(m+o),u=q?word(q+0x18):0;
        if(u) n+=word(u)&0xffff;
    }
    if(U snd=word(0x805a01d0)) {
        if(U l=word(snd+0xb98)) { U a=word(l+0xcc8),b=word(l+0xccc); if(a<=0x95 && b<=0x95) n+=a+b; }
        if(player && !noSong) n+=songs();
    }
    return n;
}
}
unsigned waitForLoads() {
    U waits=0;
    while(loading() && waits<600) {
        ((void(*)(U))0x80022f84)(word(0x8059fff4)); // hands requests on, retires finished ones
        if(!loading()) break;
        ((void(*)())0x801e892c)();                  // VIWaitForRetrace
        ++waits;
        // The PC gives a song 600 retraces, which pass quickly there. Here each is 1/60 s and the opponent
        // leaves after seven: one second, once a match.
        if(waits==60 && player && songs()) noSong=true;
    }
    return waits;
}
} }
#endif
