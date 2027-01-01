// A new frame's picture with less work for the processor. What is drawn stays the same: the graphics chip gets the same
// commands. Left out is what nothing looks at, and memory that will be needed is asked for a little earlier.
//
// The scene is drawn in some seven passes (layers, the shadows), and each began with fn_801AC7C0: it worked out the
// matrices of 32 cameras and 32 fogs and went through 128 lights, 65 microseconds a pass on the stand-in. One camera is
// real, one or two others and one fog are ever asked for. Now those are worked out when something asks.
#ifdef WII_ROLLBACK_MODULE
#include "wii/rb_replay.h"
#include "wii/rb_game.h"
#define SMALL __attribute__((minsize,noinline))
namespace wii { namespace rb {
using U=unsigned;
namespace {
// The scene's root (nw4r's ScnRoot): which camera, 32 cameras of 268 bytes, 32 fogs of 48, the lights.
enum : U { Current=0xf4, Cameras=0xf8, CameraBytes=268, Fogs=0x2278, FogBytes=48, Lights=0x2878, LightBytes=68 };
// What the materials read (G3DState): the fogs, with the one the chip has now in the second word, and the lights.
enum : U { FogNow=0x804a4f00u, LightsNow=0x804a5514u };
U scene,cameras,fogs;   // the root the passes' cameras and fogs still have to be taken from, a bit for each
U lit;                  // lights from this one on are off in every scene so far
inline U& word(U a) { return *(U*)a; }
inline void set(U a,U v) { if(word(a)!=v) word(a)=v; } // a page that stays as it is needs no snapshot
inline U bit(U n) { return 1u<<n; }
inline U currentCamera() { return scene+Cameras+CameraBytes*(*(unsigned char*)(scene+Current)); }
SMALL void takeCamera(U i,U now) {
    U camera=scene+Cameras+CameraBytes*i;
    ((void(*)(U*,U,U))0x801a0fd8)(&camera,i,now);
}
// The second loop of fn_801AC7C0 for one fog.
SMALL void takeFog(U i) {
    U fog=scene+Fogs+FogBytes*i,camera=currentCamera();
    set(fog+12,word(camera+180)); set(fog+16,word(camera+184));          // near and far
    if(const U type=word(fog)) set(fog,(type&~8u)|(word(camera+168)==1?8:0));
    if(*(unsigned char*)(fog+24)==1) {                                    // its range follows the screen's width
        float x,width,projection[16];
        ((void(*)(U*,float*))0x801a7e1c)(&camera,projection);
        ((void(*)(U*,float*,float*,float*,float*,float*,float*))0x801a7b70)(&camera,&x,nullptr,&width,nullptr,nullptr,nullptr);
        ((void(*)(U*,U,U,float*))0x801b5f14)(&fog,U(int(width))&65535,U(int(x+0.5f*width))&65535,projection);
    }
    ((void(*)(U*,U))0x801a0dd8)(&fog,i);
}
inline bool lightOn(U lights,U i) { return word(word(lights+4)+LightBytes*i)&4; }
// fn_801A0F3C: the scene's lights, turned the way the camera looks; the first eight that are on go to the chip.
SMALL void takeLights(U from) {
    const U to=LightsNow,n=*(unsigned short*)from,sets=*(unsigned short*)(from+2);
    if(lit<n) lit=n;
    if(*(unsigned short*)to<n || *(unsigned short*)(to+2)<sets) { ((void(*)(U))0x801a0f3c)(from); return; }
    U a=word(from+4),b=word(to+4);
    const U* p=(const U*)word(from+8); U* q=(U*)word(to+8);
    for(U i=0;i<n;++i,a+=LightBytes,b+=LightBytes) {
        const U flags=word(a);
        if(flags&4) { for(U k=0;k<LightBytes;k+=4) word(b+k)=word(a+k); }
        else if(word(b)&4) word(b)&=~4u;
        q[i]=p[i];
    }
    p=(const U*)word(from+12); q=(U*)word(to+12);
    for(U i=0;i<3*sets;++i) q[i]=p[i];
    const U view=((U(*)())0x801a1084)();
    for(U k=36;k<44;++k) *(signed char*)(to+k)=-1;
    word(to+16)=~0u; for(U k=20;k<36;k+=4) word(to+k)=0;
    ((void(*)(U,U,U))0x801b6898)(to,view,lit<n?lit:n); // turns them
    for(U i=0,sent=0;i<lit && sent<8;++i) {
        if(!lightOn(to,i)) continue;
        *(unsigned char*)(to+36+sent)=(unsigned char)i;
        ((void(*)(U,U))0x801f2418)(word(to+4)+LightBytes*i+4,bit(sent)); ++sent;
    }
}
}
extern "C" __attribute__((used)) void boRbScene(U root) {
    scene=root; cameras=fogs=~0u;
    const U now=*(unsigned char*)(root+Current);
    takeCamera(now,1); cameras&=~bit(now);
    const U loaded=word(FogNow+4);   // the chip has it: a pass whose fog is the same does not send it again
    if(loaded<32) { takeFog(loaded); fogs&=~bit(loaded); }
    takeLights(root+Lights);
}
extern "C" __attribute__((used)) void boRbCamera(U i) { if(i<32 && (cameras&bit(i))) { cameras&=~bit(i); takeCamera(i,0); } }
extern "C" __attribute__((used)) void boRbFog(U i) { if(i<32 && (fogs&bit(i))) { fogs&=~bit(i); takeFog(i); } }
namespace {
#define NAKED __attribute__((naked,noinline,used)) void
// In fn_801AC7C0 (r28 the root), behind what it gives the chip: on to its end.
NAKED sceneEntry() { asm volatile("mr 3,28\n\tbl boRbScene\n\tlis 12,0x801a\n\tori 12,12,0xc9b0\n\tmtctr 12\n\tbctr"); }
// A camera by its number in r0 (fn_8019E1D0, fn_8019E5B4: r29 and r30 are not in use yet), called in place of a mulli.
NAKED cameraEntry() { asm volatile("mr 30,0\n\tmflr 29\n\tmr 3,30\n\tbl boRbCamera\n\tmtlr 29\n\tmulli 0,30,48\n\tblr"); }
// The same for a fog the chip has not (fn_801A0E7C, r31).
NAKED fogEntry() { asm volatile("stwu 1,-16(1)\n\tmflr 0\n\tstw 0,20(1)\n\tmr 3,31\n\tbl boRbFog\n\tlwz 0,20(1)\n\tmtlr 0\n\t"
    "addi 1,1,16\n\tmulli 0,31,48\n\tblr"); }
// ---- Into low memory, beside the game: each ends in a branch back to the word after its place ------------------------
// fn_801EC284, a row of matrices: the one three further on.
NAKED nextMatrix() { asm volatile("li 0,144\n\tli 3,176\n\tdcbt 4,0\n\tdcbt 4,3\n\t.long 0x11ab685c\n\tnop"); }
// Three loops over a material's eight textures: one or two are used, and the empty ones were asked for one by one.
// fn_801A04EC, their matrices (r23 which, r28 its four bits' place). Back to 0x801a0564 for a used one, 0x801a0780 at the end.
NAKED matrixLoop() { asm volatile(
    "lwz 4,0(21)\n\tli 0,0\n\tcmpwi 4,0\n\tbeq 1f\n\tlwz 0,0(4)\n\tlis 3,0x1111\n\tori 3,3,0x1111\n\tand 0,0,3\n\t1: srw. 0,0,28\n\tbeq 3f\n\t"
    "2: andi. 3,0,1\n\tbeq 4f\n\t.long 0x48000000\n\t4: " // the used one
    "stw 31,0(26)\n\taddi 23,23,1\n\taddi 27,27,52\n\taddi 26,26,4\n\taddi 25,25,20\n\taddi 24,24,3\n\taddi 28,28,4\n\tsrwi 0,0,4\n\tb 2b\n\t"
    "3: stw 31,0(26)\n\taddi 23,23,1\n\taddi 26,26,4\n\tcmplwi 23,8\n\tblt 3b\n\tnop"); }
// fn_8019F1C0, the textures (r28 which). Back to 0x8019f21c, 0x8019f408.
NAKED textureLoop() { asm volatile(
    "lwz 5,8(1)\n\tlwz 0,0(5)\n\tclrlwi 0,0,24\n\tsrw. 0,0,28\n\tbeq 2f\n\t"
    "1: andi. 3,0,1\n\tbeq 4f\n\t.long 0x48000000\n\t4: addi 28,28,1\n\taddi 27,27,32\n\tsrwi 0,0,1\n\tb 1b\n\t2: nop"); }
// fn_8019F428, their palettes (r30 which). Back to 0x8019f484, 0x8019f554.
NAKED paletteLoop() { asm volatile(
    "lwz 5,8(1)\n\tlwz 0,0(5)\n\tclrlwi 0,0,24\n\tsrw. 0,0,30\n\tbeq 2f\n\t"
    "1: andi. 3,0,1\n\tbeq 4f\n\t.long 0x48000000\n\t4: addi 30,30,1\n\taddi 29,29,12\n\tsrwi 0,0,1\n\tb 1b\n\t2: nop"); }
// fn_801A1A48, a material and its shape (r3, r4; r8 the model's own copies of its parts): each of them missed the caches.
NAKED nextMaterial() { asm volatile(
    "lwz 10,0(4)\n\tli 11,32\n\tdcbt 0,10\n\tdcbt 11,10\n\tcmpwi 1,8,0\n\tbeq 1,1f\n\t"
    "lwz 10,40(8)\n\tli 11,168\n\tdcbt 0,10\n\tdcbt 11,10\n\tlwz 10,0(8)\n\tdcbt 0,10\n\tlwz 10,28(8)\n\tdcbt 0,10\n\t"
    "lwz 10,4(8)\n\tcmpwi 1,10,0\n\tbne 1,2f\n\t1: lwz 10,0(3)\n\taddi 10,10,320\n\t2: dcbt 0,10\n\tmr 25,3\n\tnop"); }
// fn_801A3D68: the next bone's flags.
NAKED nextNode() { asm volatile("li 4,0xe4\n\tdcbt 3,4\n\tlwz 0,20(3)\n\tnop"); }
// used: where the branch to nowhere goes, end: where the last word goes (0: the next word). Far: the code stays here, and
// what lies beside the game is a jump to it; Call: a jump that comes back by itself.
enum : U { Far=1, Call=2 };
struct Graft { U at,was; void (*code)(); U used,end; };
const Graft grafts[]={
    {0x801ac830,0x3b7c00f8,sceneEntry,Far,0},
    {0x8019e210,0x1c000030,cameraEntry,Call,0},
    {0x8019e5fc,0x1c000030,cameraEntry,Call,0},
    {0x801a0ef0,0x1c1f0030,fogEntry,Call,0},
    {0x801ec334,0x11ab685c,nextMatrix,0,0},
    {0x801a0530,0x80950000,matrixLoop,0x801a0564,0x801a0780},
    {0x8019f208,0x7f84e378,textureLoop,0x8019f21c,0x8019f408},
    {0x8019f470,0x7fc4f378,paletteLoop,0x8019f484,0x8019f554},
    {0x801a1a60,0x7c791b78,nextMaterial,0,0},
    {0x801a4020,0x80030014,nextNode,0,0}};
enum : U { Room=0x800014c0u, RoomEnd=0x80001700u, Parts=sizeof grafts/sizeof *grafts, Scene=4 }; // the first four are one
U is;
inline U branch(U at,U to) { return 0x48000000u|((to-at)&0x3fffffcu); }
SMALL void put(U at,U w) { *(volatile U*)at=w; DCFlushRange((const void*)at,4); ICInvalidateRange((const void*)at,4); }
}
#if defined(WII_RB_TEST) || defined(WII_BENCH)
volatile struct { char magic[8]; U want,is; } drawing={{'B','O','D','R','A','W','0','1'},0x7fffffffu,0x7fffffffu}; // to take turns in a match
#endif
// Interrupts off; `want` has a bit for the scene and one for each of the others. Code that is not the game's own is left alone,
// and what is in low memory stays there for the session: a thread may be stopped in it.
SMALL void fastDrawing(U want) {
    U room=Room;
    if(want && !is) {
        cameras=fogs=0; lit=0;
        for(U i=*(unsigned short*)LightsNow;i && !lit;--i) if(lightOn(LightsNow,i-1)) lit=i;
    }
    for(U i=0;i<Parts;++i) {
        const Graft& g=grafts[i]; const U to=U(g.code),now=branch(g.at,room)|(g.used==Call);
        const U far[5]={0x3d800000|(to>>16),0x618c0000|(to&65535),0x7d8903a6,0x4e800420,0x60000000u};
        const U* w=g.used==Far || g.used==Call?far:(const U*)g.code;
        U at=room;
        for(;*w!=0x60000000u;++w,at+=4) if(want && !is && at<RoomEnd) put(at,*w==0x48000000u?branch(at,g.used):*w);
        room=at+4;
        const bool fits=room<=RoomEnd,on=(want>>(i<Scene?0:i+1-Scene)&1) && fits;
        if(want && !is && fits) put(at,branch(at,g.end?g.end:g.at+4));
        if(word(g.at)==(on?g.was:now)) put(g.at,on?now:g.was);
    }
    is=want;
}
#if defined(WII_RB_TEST) || defined(WII_BENCH)
// The highest bit: two frames with what the other bits ask for, two without.
void drawTurn(unsigned frame) {
    const U want=(drawing.want>>31) && (frame&2)?0:drawing.want&0x7fffffffu;
    if(want!=drawing.is) { fastDrawing(want); drawing.is=want; }
}
#endif
} }
#endif
