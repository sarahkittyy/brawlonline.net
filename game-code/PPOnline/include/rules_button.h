#pragma once
#include <sy_core.h>
#include <types.h>

namespace RulesButton {
    // The room CSS's RULES button (docs/design/room-rules.md decision 4; docs/game-code.md §14
    // "RULES button"): a third button in the bar next to PUBLIC / PRIVATE and FFA / TEAMS, made
    // and hit-tested as Brawl makes and hit-tests those two (rules_button.cpp); words in the bar on a
    // character select without Brawl's online art (word_buttons.h).
    void install(CoreApi* api);
    // Every frame on the room CSS: show / hide the button; enabled = false draws it greyed and
    // the hand passes over it (non-hosts normally get enabled = true: they press it to view the
    // rules read-only). Not called (or show = false) on the other CSSs.
    void tick(bool show, bool enabled);
    // True once per A press on the button (the game's own handling of that press is skipped).
    // Never while the rules menu is open (muSelCharTask+0x630). The caller opens the menu
    // (online_menu.cpp tickRoom: RoomRules::open(), which also plays the decide sound).
    bool pressed();
    // The CSS is gone: both buttons' label copies are about to be freed (Labels::releaseCopies).
    void forgetCopies();
    // The hand at `pos` is on RULES or SIT OUT (a shown, enabled model).
    bool under(u8* task, const float* pos);
}

namespace SitOutButton {
    // The room CSS's SIT OUT / PLAY button (the user's, 2026-10-18; rules_button.cpp): under
    // RULES, level with FFA / TEAMS. It reads SIT OUT while the player plays and PLAY while they
    // sit out; enabled = false greys it (in the player's own game, while a set is on).
    // RulesButton::install installs it too.
    void tick(bool show, bool enabled, bool sittingOut);
    // True once per A press on it (the game's own handling of that press is skipped).
    bool pressed();
}

namespace GamesButton {
    // The Unranked / Ranked CSS's games button (docs/design/game-switch.md §4.6; rules_button.cpp):
    // next to LEAVE, left of the own window (RANKED / QUEUE, the rating). It reads "3 GAMES" while the search plays the launcher's list
    // (`count` games, this one included) and this game's name while it plays this game only
    // (`onlyThis`): `own`, the launcher's name for it, in capitals ("COBALT", "REX"; Project+'s P+,
    // vBrawl's BRAWL, REX Raturdays' RATURDAY), or "1 GAME" for none or one the label cannot hold;
    // enabled = false greys it (while a search runs). Every frame of an online CSS (show = false
    // elsewhere). RulesButton::install installs it too.
    void tick(bool show, bool enabled, int count, bool onlyThis, const char* own);
    // True once per A press on it (the game's own handling of that press is skipped).
    bool pressed();
}
