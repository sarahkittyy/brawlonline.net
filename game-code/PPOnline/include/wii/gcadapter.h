#pragma once
// Nintendo's GameCube Controller Adapter for the Wii U (WUP-028) and its copies: GameCube controllers on a
// console without GameCube ports (a Wii U in Wii mode, a later Wii, a Wii mini), over USB. gcadapter.cpp.
namespace wii { namespace gca {
struct PadStatus { unsigned short button; signed char stick[4]; unsigned char trigger[2],analog[2]; signed char err; unsigned char pad; };
static_assert(sizeof(PadStatus)==12,"PADStatus");
void tick();                                 // the game's frame: starts it once, when the Sound heap is there
unsigned fill(PadStatus* status);            // after the SDK's PADRead: ports it left empty; their channel bits
void rumble(int chan,bool on);
} }
