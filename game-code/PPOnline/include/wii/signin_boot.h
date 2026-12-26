#pragma once
// The game's request for the launcher's sign-in screen (chat_ui.cpp signin): the same record as the launcher's
// console/signin_boot.h. Written through the uncached mapping just before the Brawl Online channel (00010001-BOWI)
// starts; its forwarder starts apps/brawl-wii-check/boot.dol, which reads the record once and clears it.
namespace wii { namespace signinboot {
enum : unsigned { Choose=1,Phone=2,OnWii=3 };
enum : unsigned { Magic=0x424f5349 /* "BOSI" */,Address=0xD3100000 /* MEM2 0x13100000, uncached */ };
inline unsigned checkOf(unsigned choice) { return Magic^choice^0xa5a5a5a5u; }
} }
