#pragma once
#include "wii/json.h"
// A match's rules as mm sends them (`rules` of a ticket or a room's state), kept as the bytes the
// game reads from SESSION. The same checks, limits and texts as the PC client's MatchRules.cpp.
namespace wii {
struct MatchRules {
    unsigned char main[32];      // PPOM::Rules; main[0] 1: there are rules
    unsigned char special[9];    // PPOM::Special rows[8], staminaType
    unsigned char brawl[3];      // scoreDisplay, hideDamage, mkClause
    unsigned char icsFdClause,ledgeGrabLimit;
    bool valid() const { return main[0]==1; }
    bool equals(const MatchRules& b) const;
    bool stockControl() const { return main[19]!=0; }
    bool stamina() const { return special[0]==2; }
};
// `owner`: the object with the "rules" member. Returns null when it was read (no rules: valid()
// is false), else the text the PC shows; the rules are then cleared.
const char* readRules(const Json& owner,MatchRules& out);
// The bytes the game's rules menu posted: false when one is out of range.
bool checkRules(MatchRules& rules);
void writeRules(JsonOut& o,const MatchRules& rules);    // the value of "rules" in room-rules
}
