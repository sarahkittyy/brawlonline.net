#pragma once
#include <types.h>
#include "variant.h"

// Brawl's own ITEM and STAGE buttons for a character select without Brawl's online art (REX:
// its sc_selcharacter.pac has the two models with no textures and no rect), so a room's PUBLIC /
// FFA, RULES and SIT OUT are the same bordered buttons as on P+ on every build (card 1321,
// 2026-12-07; source/variant/button_art.cpp).
//
// The buttons' models and label textures are read from the player's own disc: the BRRES of the
// vanilla character select (/menu2/sc_selcharacter_en.pac, its ARC entry with file index 50) that
// holds MenSelchrState0005 / 0006 and MenSelchrWifi00Button11 / 12, read with the SDK's DVD calls
// a piece at a time (the game's file system would want the whole 3.9 MB file in one block). It is
// read once per boot and kept in the plugin's own pool; each character select works on a copy of
// it (room_css.cpp draws the labels into the copy's models). Until it is there the room's buttons
// are not shown; if it cannot be had, they are words (word_buttons.h).
//
// Build::cssModel hands these out as the character select's ITEM and STAGE, so room_css.cpp,
// online_menu.cpp and rules_button.cpp treat them as they treat P+'s; they are placed where the
// build's layout puts its buttons (layout.cssButtons: each one's rect in hand units).
namespace ButtonArt {
#if PPON_WORD_BUTTONS
    // Every frame on a character select (before the buttons' ticks): reads the art, makes the
    // models on a character select without the art, places and lights them.
    void tick();
    // Our ITEM (Build::CSS_ITEM) or STAGE (Build::CSS_STAGE) on this character select, or NULL.
    u8* model(u8* task, int which);
    // A character select without the art that is waiting for it: neither words nor buttons yet.
    bool pending(u8* task);
    // Where a button goes (RULES, PUBLIC, SIT OUT, FFA: WordButtons' words), as MuObject::setPos's
    // offset from its model's own place; false where the character select has its own art.
    bool offset(u8* task, int word, float* pos);
    // The hand on our PUBLIC or FFA (hand buttons 0x19 / 0x1A), its rect into `rect`; 0 for none.
    int at(u8* task, const float* pos, float* rect);
    // Whether the room shows PUBLIC and FFA (online_menu.cpp roomButtons).
    void header(bool show);
    // This character select's copy of the entry as a ResFile (room_css.cpp makes the panels' state
    // boxes from its MenSelchrState0000), or NULL until it is there.
    u32* resFile(u8* task);
    // Whether `p` (a model's MDL0) is in that copy.
    bool inCopy(u8* task, const void* p);
    void taskGone(u8* task);       // muSelCharTask's destructor: ours are deleted first
    void forgetCopies();           // the menus' copies are about to be freed (Labels::releaseCopies)
#else
    static inline void tick() {}
    static inline u8* model(u8*, int) { return 0; }
    static inline bool pending(u8*) { return false; }
    static inline bool offset(u8*, int, float*) { return false; }
    static inline int at(u8*, const float*, float*) { return 0; }
    static inline void header(bool) {}
    static inline u32* resFile(u8*) { return 0; }
    static inline bool inCopy(u8*, const void*) { return false; }
    static inline void taskGone(u8*) {}
    static inline void forgetCopies() {}
#endif
}
