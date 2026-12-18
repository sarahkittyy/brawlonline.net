#pragma once
#include <sy_core.h>
#include <types.h>

class MuMsg;

namespace Online {
    void install(CoreApi* api);

    // Scene helpers (gfSceneManager chain, docs/brawl-memory-map.md section 1).
    const char* currentSceneName();
    bool inScene(const char* name);

    // A pointer into the game's memory (MEM1 or MEM2).
    inline bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < 0x94000000); }

    // Rumble (online.cpp, PADControlMotor and WPADControlMotor): mapped, only pad `from`'s
    // rumble (the local player's port's pad in the match: GameCube 0-3, Wii Remote 4-7) reaches a
    // controller, pad `to` (theirs, 0-7); `from` 0xFF: none. Not mapped: every pad's own.
    void setRumblePorts(bool mapped, u8 from, u8 to);

    // Message system.
    const char* msbinLine(const void* msbin, int line, int* outLen);
    bool msbinLineContains(const void* msbin, int line, const char* needle);
    // MuMsg::attachScnMdlSimple (window `window` of `msg` on text node `node` of `scnMdl`), taking
    // that window's draw callback out of the model's callback chain first when it is there
    // (online.cpp: attached twice, the chain was a loop).
    void attachMsgWindow(MuMsg* msg, u32 window, u32 scnMdl, u32 node, float size);
}

namespace Text {
    // Replacement for a MuMsg::printIndex call, or NULL to print the original.
    const char* overrideFor(MuMsg* msg, u32 window, u32 line, const void* msbin, u32 caller);
    // Print `text` into a message window keeping the original line's style tags.
    void printStyled(MuMsg* msg, u32 window, const void* msbin, u32 line, const char* text);
    // The k-th (0, 1) character to draw for `c` when a font has no glyph for it (an ASCII
    // character's fullwidth form, then a lookalike; a fullwidth one's ASCII), or 0 (online.cpp).
    u16 fallbackChar(u16 c, int k);
}
