#pragma once
// Whether the game reads two GameCube pads alike: then a wrong guess needs no frame played again. The PC's rules
// (core InputEquivalence.cpp, GitHub PR #113 by kalomaze); tests/test_wii_same_pads.py holds the two together.
namespace wii { namespace rb {
struct PadReader {
    bool stick,cstick,triggers;      // the code that reads them is the one that was checked
    const unsigned char* actions;    // per port 12 bytes, the first two what L and R do
    bool same(const unsigned char* played,const unsigned char* real,unsigned port) const;
};
void readPadCode();                  // as a match begins: which of it this Project+ has
bool samePads(const unsigned char* played,const unsigned char* real,unsigned port);
} }
