#pragma once
namespace wii {
struct Identity {
    const char *uid, *playKey, *connectCode, *displayName;
    const char *version, *engineVersion, *game;
    // Optional lower-case hex Ed25519 public key. Never include the private seed.
    const char *chatKey = nullptr;
    bool blind = false;                       // Ranked shows no name of the opponent (prefs.h)
};
enum Request { Hello, Unranked, Direct, RoomGame, Ranked, Twos };
// A search that goes on after a match that did not happen (Ranked, 2v2): who to avoid, and which.
struct SearchAgain {
    bool requeue;
    unsigned char avoidCount;
    char avoid[3][48],after[128];
};
// Encode a normalized ASCII connect code into caller-owned bytes. Zero on failure.
unsigned lookupBytes(const char* code, unsigned char* out, unsigned capacity);
// Direct takes the full-width Shift-JIS lookup bytes from the keypad.
// Returns JSON length excluding NUL, or zero. Discard the buffer on failure.
unsigned encode(char* out, unsigned capacity, const Identity& id, Request kind,
                const char* lan, const unsigned char* code, unsigned count,
                const SearchAgain* again=nullptr);
// A room's or party's code (4 letters) as the keypad's full-width Shift-JIS bytes: 8 of them.
unsigned roomBytes(const char* code, unsigned char* out, unsigned capacity);
}
