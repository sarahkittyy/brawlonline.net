#pragma once

// What the plugin carries for builds other than Project+ itself (docs/design/plugin-every-build.md).
// Since 2026-12-06 (card 1266: the plugin working for every game) there is one
// plugin for every build: PPOnline.rel with every switch below on. Until then the one source was built
// three times (pplus, pex, rex) only to keep REX's code out of Project+'s Network heap; PR #87's loader
// gives the plugin a pool of its own in IOS-reserved MEM2, so that reason is gone, and the full plugin
// played P+'s, Cobalt's and REX's online sets and loaded P+'s biggest costumes online (card 1267).
//
// Each switch's code still finds its thing by what the running game has, never by the build's name:
// on a build without it (P+'s BootToCSS is there, its CSS has Brawl's online art, ...) it does
// nothing. The switches stay as the map of which code is for which kind of build, and so that a
// build of the plugin without one can still be made for a test (-DPPON_<NAME>=0).
//
// What a switch turns on is a file of its own in source/variant (word_buttons.cpp, rebuild_rules.cpp,
// restore_online.cpp, other_fonts.cpp, brawlex.cpp, old_stage_select.cpp, models_by_name.cpp), behind
// a header whose functions do nothing when it is off.
#define PPON_VARIANT 0
#ifndef PPON_BRAWLEX
#define PPON_BRAWLEX 1
#endif
#ifndef PPON_OLD_STAGE_SELECT
#define PPON_OLD_STAGE_SELECT 1
#endif
#ifndef PPON_MOVED_ROSTER
#define PPON_MOVED_ROSTER 1
#endif
#ifndef PPON_MODELS_BY_NAME
#define PPON_MODELS_BY_NAME 1
#endif
#ifndef PPON_OWN_BOOT
#define PPON_OWN_BOOT 1
#endif
#ifndef PPON_WORD_BUTTONS
#define PPON_WORD_BUTTONS 1
#endif
#ifndef PPON_RESTORE_ONLINE
#define PPON_RESTORE_ONLINE 1
#endif
#ifndef PPON_REBUILD_RULES
#define PPON_REBUILD_RULES 1
#endif
#ifndef PPON_OTHER_FONTS
#define PPON_OTHER_FONTS 1
#endif
// "(X) STRIKE" on a stage select without P+'s legend (sss_strike_hint.cpp).
#ifndef PPON_STRIKE_HINT
#define PPON_STRIKE_HINT 1
#endif
// The player's own settings (the launcher's Settings > Game, the Wii app's Preferences): potato mode (potato.cpp), no screen shake and the red
// flash on a missed L-cancel (screen_shake.cpp, red_flash.cpp).
#ifndef PPON_LAUNCHER_LOOKS
#define PPON_LAUNCHER_LOOKS 1
#endif

// BrawlEx: its roster file ("RSTC": what RANDOM draws from), QuickLava's Hidden Alt Costume Sets
// (alt costumes by request bytes), and a Code Menu of up to 256 value lines (P+'s has 85).
#ifndef PPON_BRAWLEX
#define PPON_BRAWLEX 0
#endif
// P+'s older stage select design (pointers to the tables, the counts in the page records).
#ifndef PPON_OLD_STAGE_SELECT
#define PPON_OLD_STAGE_SELECT 0
#endif
// BrawlEx's roster file moved out of the character select's task (REX's CSSFix.asm).
#ifndef PPON_MOVED_ROSTER
#define PPON_MOVED_ROSTER 0
#endif
// BrawlEx's own character select task: its models found by name, not at P+ v3.2's places.
#ifndef PPON_MODELS_BY_NAME
#define PPON_MODELS_BY_NAME 0
#endif
// A build without P+'s BootToCSS: the game's own way from the boot to the title and the menus.
#ifndef PPON_OWN_BOOT
#define PPON_OWN_BOOT 0
#endif
// A character select without Brawl's online art: the room's buttons as words in the bar.
#ifndef PPON_WORD_BUTTONS
#define PPON_WORD_BUTTONS 0
#endif
// A main menu whose PLAY ONLINE button was moved off the screen: brought back.
#ifndef PPON_RESTORE_ONLINE
#define PPON_RESTORE_ONLINE 0
#endif
// A character select whose own rules button is not Brawl's and whose archive has no rules menu:
// the room's menu made the vanilla way, from the build's main-menu archive, in a borrowed heap.
#ifndef PPON_REBUILD_RULES
#define PPON_REBUILD_RULES 0
#endif
// A keypad font with the ASCII '#' and no full-width one, and no 32x32 bold font for the labels.
#ifndef PPON_OTHER_FONTS
#define PPON_OTHER_FONTS 0
#endif
