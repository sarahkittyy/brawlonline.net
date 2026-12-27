#pragma once
// The game's request for the sign-in screen. A player who is not signed in and picks "With a code" (Phone) or "On this
// Wii" in the game (game-code PPOnlineChat, signin_game.cpp) is sent here: the game writes this record and starts
// the Brawl Online channel (00010001-BOWI), whose forwarder starts this app. Memory is not cleared by a title launch;
// the record sits in MEM2 where neither the forwarder (program 0x92000000, booter 0x93000000, arguments 0x93200000)
// nor IOS (0x933E0000 up) nor this app's early start writes. Read once, through the uncached mapping, then cleared.
// The same layout is in game-code/PPOnline/include/wii/signin_boot.h.
namespace signinboot {
enum : unsigned { Choose=1,Phone=2,OnWii=3 };
enum : unsigned { Magic=0x424f5349 /* "BOSI" */,Address=0xD3100000 /* MEM2 0x13100000, uncached */ };
struct Record { unsigned magic,choice,check,zero; };
inline unsigned checkOf(unsigned choice) { return Magic^choice^0xa5a5a5a5u; }
// 0: no request; else Choose, Phone or OnWii.
inline unsigned take() {
#ifdef SIGNIN_BOOT_HOST
    return 0;
#else
    volatile Record* r=(volatile Record*)Address;
    const unsigned magic=r->magic,choice=r->choice,check=r->check,zero=r->zero;
    if(magic==Magic) { r->magic=0; r->choice=0; r->check=0; r->zero=0; }
    return magic==Magic && check==checkOf(choice) && !zero && choice>=Choose && choice<=OnWii?choice:0;
#endif
}
}
