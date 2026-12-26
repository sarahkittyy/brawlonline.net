#pragma once
#include "wii/chat_crypto.h"
// plugins/bo-chat.bin: this install's chat identity (docs/chat-protocol.md section 1), made once by the program
// that links the Wii or by the launcher, never by the game: a game that runs from USB cannot write.
//   0 "BWC1"   4 the Ed25519 seed (32 random bytes, never changed)   36 32 random bytes, new at every launch
//   68 CRC-32 of the first 68 bytes, big-endian
namespace wii { namespace chat {
struct StoredKey {
    unsigned char magic[4],seed[32],fresh[32],checksum[4];
    bool valid() const {
        if(magic[0]!='B'||magic[1]!='W'||magic[2]!='C'||magic[3]!='1') return false;
        const unsigned char* b=(const unsigned char*)this;
        unsigned crc=~0u,any=0;
        for(unsigned i=0;i<68;++i) { crc^=b[i]; for(unsigned j=0;j<8;++j) crc=crc>>1^(crc&1?0xedb88320u:0); }
        crc=~crc;
        for(unsigned i=0;i<4;++i) if(checksum[i]!=((crc>>(24-8*i))&255)) return false;
        for(unsigned i=0;i<32;++i) any|=seed[i];
        return any!=0;
    }
};
static_assert(sizeof(StoredKey)==72,"bo-chat.bin");
// The game's side, once, where files may be read (the menus). `secret` is the play key: with no file the identity
// is made of it and of the time, and lasts until the game is closed. Never logged.
#ifdef WII_CHAT_MODULE
void start(const char* uid,const char* secret);   // the plugin has its own: chat_api.h
#endif
bool kept();                                  // the identity came from the file
} }
