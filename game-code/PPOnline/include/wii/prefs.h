#pragma once
// The player's own settings on a console: plugins/bo-prefs.bin, written by the app's Options > Preferences
// (wii/app/preferences.h) and read by the plugin once, at the main menu (source/wii/prefs.cpp). The PC's are in the launcher.
//
// 0 is the default everywhere, so no file, or the shorter one of an older app, is a console as it was. A new setting takes
// the next byte; none is ever moved. The app writes back the bytes it does not know.
namespace wii {
struct Prefs {
    enum : unsigned { Magic=0x424f5046 };     // "BOPF"
    enum : unsigned char { RandomCpu=0,OwnCpu=1,FirstCpu=2 };
    unsigned magic;
    unsigned char hold;                       // Pause Behavior: Hold
    unsigned char noShake,redFlash,potato;    // Disable Screen Shake, Red Flash on L-Cancel Failure, Potato Mode
    unsigned char noChat;                     // Disable Chat
    unsigned char blind;                      // Ranked Opponent: Blind
    unsigned char results;                    // the results screen after an online match
    unsigned char cpu;                        // who is in the waiting room: 0 the Sandbag, else 1 + a CPU's level (0-9)
    unsigned char cpuKind;                    // that CPU's character: RandomCpu, OwnCpu, else FirstCpu + its gmCharacterKind
    unsigned char spare[19];
};
static_assert(sizeof(Prefs)==32,"bo-prefs.bin");
#ifdef WII_PLAYER
namespace prefs {
extern Prefs on;
void read();
// This player's pad as the match is about to take it, once a frame: with Hold, START only after 50 frames. Only for
// Wii Remotes and Classic Controllers: a GameCube controller's is held back in its read, by Project+'s own code.
void holdStart(unsigned char* pad);
}
#endif
}
