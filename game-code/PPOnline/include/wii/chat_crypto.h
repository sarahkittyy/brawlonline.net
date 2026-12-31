#pragma once
// Chat's cryptography (docs/chat-protocol.md section 4): the PC client's ChatCrypto.cpp on the console,
// byte for byte, without a heap. One thread at a time (chat's worker): the bigger buffers are static.
// An Ed25519 or X25519 step takes milliseconds, so never call these from the game's own thread.
namespace wii { namespace chatcrypto {
typedef unsigned char byte;
enum : unsigned { MaxGroup=96,UidBytes=36,MaxText=300,MaxBox=512,PlainHeader=1+8+64,BoxOverhead=24+16,
    MaxPlain=PlainHeader+MaxText };
void identityPublic(byte out[32],const byte seed[32]);                // Ed25519
void groupPublic(byte out[32],const byte secret[32]);                 // X25519
// The signature over this group's X25519 key, and the pair key with another member's. Both refuse (false)
// what the PC refuses: a bad signature, a shared secret of zeros.
void signGroupKey(byte sig[64],const byte seed[32],const byte pub[32],const char* group,const byte kx[32]);
bool verifyGroupKey(const byte pub[32],const byte sig[64],const char* group,const byte kx[32]);
bool pairKey(byte out[32],const byte secret[32],const byte own[32],const byte theirs[32],const char* group);
// A message: signed once, then one box per reader. `uid`s are 36 characters.
void signMessage(byte sig[64],const byte seed[32],const byte pub[32],const char* group,const char* from,
    unsigned long long seq,const char* text,unsigned n);
bool verifyMessage(const byte pub[32],const byte sig[64],const char* group,const char* from,
    unsigned long long seq,const char* text,unsigned n);
// Returns the box's size. `nonce` must be fresh for every box.
unsigned seal(byte box[MaxBox],const byte key[32],const byte nonce[24],const char* group,const char* from,
    const char* to,unsigned long long seq,const byte sig[64],const char* text,unsigned n);
struct Opened { unsigned long long seq; byte sig[64]; unsigned n; char text[MaxText+1]; };   // text: not cleaned, not checked
enum class Open : byte { Ok, Box, Plain };                            // Box: not for us or changed; Plain: malformed inside
Open open(Opened& out,const byte key[32],const char* group,const char* from,const char* to,const byte* box,unsigned n);

void toHex(char* out,const byte* bytes,unsigned n);                   // 2n characters and a NUL
bool fromHex(byte* out,const char* hex,unsigned digits);              // `digits` even, either case
void wipe(void* data,unsigned n);
bool equal(const byte* a,const byte* b,unsigned n);                   // the same time for any contents
// Random bytes from everything put in so far (BLAKE2b in both directions, so what came out never tells
// what comes next). See chat_random.cpp for what goes in.
struct Random {
    byte state[32]; unsigned count;
    void add(const void* data,unsigned n);
    void take(byte* out,unsigned n);
};
} }
