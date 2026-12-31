#pragma once
#include <gf/gf_memory_pool.h>
#include <memory.h>
// Code blocks: parts of the plugin that do not live in the Network heap with it. Each is a REL of its own
// (PPOnlineModule.mk), packed inside PPOnline.rel before the plugin (tools/gamecode/reltool.py pack --block), so
// the one signed file carries everything. The packer writes every block's place, size and CRC-32 into the
// plugin's own table; a block that is not byte for byte the one this plugin was packed with is refused.
namespace wii { namespace block {
enum : unsigned { Chat=0x43484154 /* "CHAT" */,Rooms=0x524f4f4d /* "ROOM" */ };
enum : unsigned { MaxBlocks=4 };
enum Error : unsigned { Ok,NotPacked,NoRoomToRead,NotRead,Damaged,BadShape,NoRoom,BadLink,Refused };
struct Code {
    const void* api;                          // what the block's _prolog returned; null: not loaded
    unsigned char* base;                      // the block: its sections, .bss, then `extra` bytes
    unsigned char* extra;                     // 32-byte aligned, zero
    unsigned bytes,error;
};
// Where a block may go, best first. `keep`: what must stay free in that heap afterwards.
struct Home { int heap; unsigned keep; };
// The Sound heap (5): 726 KB of it are free from the boot menu on and stay free, to the byte, through every menu,
// loading, match and result; it never moves and is not in the rollback's state (measured 2026-12-20). The fighters'
// heaps are the rollback's, StockResource (61) has 128,704 bytes free, as constant.
constexpr Home SoundHeap={5,0x38000};          // of it 96 KB for the rollback's module (rb_load.cpp), as long as it isn't there
// PPOnline.rel as read from the card, in a heap with room to spare, until close(). open() waits for
// the card, so only on a menu (best the main menu), never in a match or while a stage loads. One serves every block.
// The whole file: the game's card reader takes the file's size and fails for a part of it (tried 2026-12-20).
struct File { unsigned char* data; unsigned error; };
// heap 0: the menu's own, else a fighter's. The rollback, which loads as a match starts, names one that is idle (21).
void open(File& file,int heap=0);             // a failure is load()'s answer too, so always go on to load() and close()
void close(File& file);
// Checks, links and starts a block. False: nothing is left allocated, `error` says why, and the plugin goes on without it.
// The block's `const void* _prolog(const void* host,unsigned char* extra)` may return null to refuse (a wrong version): Refused.
bool load(Code& code,const File& file,unsigned tag,const Home* homes,unsigned homeN,unsigned extra,const void* host);
// Only when nothing of it can run any more (no thread, no callback, no pointer kept).
inline void unload(Code& code) { if(code.base) free(code.base); code.api=nullptr; code.base=code.extra=nullptr; code.bytes=0; }
unsigned freeIn(int heap);                    // its largest free piece; 0: no such heap now
} }
