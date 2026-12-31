#pragma once
// The launcher's GameCube controller: the console's first port, or any controller on a Wii U's GameCube adapter
// (gcadapter.c). Everything here reads channel 0 through PAD_ScanPads, PAD_ButtonsDown, PAD_ButtonsHeld and
// PAD_StickX/Y, so those four names are the two together from here on.
#include <gccore.h>
extern "C" {
#include "gcadapter.h"
}
namespace gcpads {
static u16 now,before;
static s8 x,y;
static void scan() {
    PAD_ScanPads();
    before=now; now=0; x=y=0;
    for(int port=0;port<4;++port) {
        u16 b; s8 stick[4]; u8 trigger[2];
        if(!bo_gca_read(port,&b,stick,trigger)) continue;
        now|=b;
        if(!x && !y) { x=stick[0]; y=stick[1]; }
    }
}
static u16 held(int c) { return PAD_ButtonsHeld(c)|now; }
static u16 down(int c) { return PAD_ButtonsDown(c)|(now&~before); }
static s8 stickX(int c) { const s8 v=PAD_StickX(c); return v>20 || v<-20 ? v : x; }
static s8 stickY(int c) { const s8 v=PAD_StickY(c); return v>20 || v<-20 ? v : y; }
}
#define PAD_ScanPads() gcpads::scan()
#define PAD_ButtonsHeld(c) gcpads::held(c)
#define PAD_ButtonsDown(c) gcpads::down(c)
#define PAD_StickX(c) gcpads::stickX(c)
#define PAD_StickY(c) gcpads::stickY(c)
