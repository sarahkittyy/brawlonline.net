// Brawl's own ITEM and STAGE buttons on a character select without Brawl's online art (button_art.h;
// variant.h PPON_WORD_BUTTONS, as word_buttons.cpp, which this replaces where it can).
//
// The art. Brawl's sc_selcharacter_en.pac on the disc (LZ, 3.9 MB; 5.2 MB unpacked) is an ARC of
// 13 entries; the one with file index 50 is a 226 KB BRRES with the two buttons' models
// (MenSelchrState0005_TopN / 0006_TopN, their __0 animations, colL / colR nodes) and their label
// textures (MenSelchrWifi00Button11 / 12, IA4 48x24; P+'s file has the same art as CMPR). It is
// read from the disc with the SDK's own DVD calls (DVDOpen, DVDReadAsyncPrio: 128 KB a read, one
// read out at a time, in the Network heap), not through the game's file system: P+'s File Patch
// Code reads a whole file into one block whatever length is asked (3.9 MB: on REX's room CSS only
// Fighter1Resoruce has that, which the room's rules menu needs then), and a block it cannot get
// stops the game for good ("Alloc Buffer failed"). Each read is unpacked the frame it lands (LZ10
// or LZ11, a 4 KB history, only up to the end of that entry), and the entry alone is kept: once
// per boot in the plugin's own pool (IOS-reserved MEM2 past the game's, PPOnlineLoader
// pluginHeap: not in the rollback region set, which takes the module's .data / .bss only), else
// in a menu copy that is read again for the next character select.
//
// The models. Each character select without the art gets a copy of the entry (Labels::copyBlock:
// room_css.cpp draws the labels into its models, so the kept one stays as read), ResFile::Init'ed,
// and the two models made from it as sel_char makes its own (MuObject::create, changeAnimN __0,
// rate 0, into the scene group task+0x6C), deleted in the task's destructor before Brawl deletes
// its own. Build::cssModel returns them as the task's ITEM and STAGE. Each is moved (setPos) so
// that its rect's middle is the middle of the build's rect for that button (layout.cssButtons, hand
// units); the place a model has without an offset is measured once, from its first rect.
#include "variant.h"
#if PPON_WORD_BUTTONS
#include <OS/OSCache.h>
#include <OS/OSError.h>
#include <gf/gf_heap_manager.h>
#include <gf/gf_memory_pool.h>
#include <string.h>
#include "build.h"
#include "button_art.h"
#include "labels.h"
#include "layout.h"
#include "word_buttons.h"

// Tests (through PPOnlineMain.map): the art's state (0 not asked, 1 reading, 2 kept, 3 none),
// reads, bytes unpacked, where it is kept (the pool's block, or 0: a menu copy), models made and
// deleted, each model's place without an offset (hand units: ITEM x y, STAGE x y), the hand
// buttons found on them, and the character select they are on with the two models (MuObjects;
// 0 until placed: Build::cssModel's ITEM and STAGE then).
struct ButtonArtDebug {
    u32 state;
    u32 reads;
    u32 unpacked;
    u32 kept;
    u32 made;
    u32 deleted;
    float native[4];
    u32 hits;
    u32 task;
    u32 obj[2];
};
extern "C" __attribute__((used)) ButtonArtDebug g_buttonArt = {0, 0, 0, 0, 0, 0, {0, 0, 0, 0}, 0, 0, {0, 0}};

namespace ButtonArt {
    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < 0x94000000); }

    typedef int (*DvdOpenFn)(const char* path, void* info);
    typedef int (*DvdReadAsyncFn)(void* info, void* dst, s32 size, s32 offset, void* callback, s32 prio);
    typedef int (*DvdCloseFn)(void* info);
    typedef void (*CacheFn)(const void* buf, u32 len);
    typedef void (*FreeFn)(void* p);
    typedef void* (*AllocFn)(int heap, u32 size);
    typedef void* (*PoolAllocFn)(void* pool, u32 size, int align);
    typedef void (*ResInitFn)(void* resFile);
    typedef u8* (*CreateFn)(void* modelRes, const char* name, int priority, void* texRes, int heap);
    typedef void (*NameFn)(u8* obj, const char* name);
    typedef void (*RateFn)(void* anim, float rate);
    typedef void (*ObjFloatFn)(u8* obj, float f);
    typedef void (*SetPosFn)(u8* obj, float* pos);
    typedef void (*SetVisFn)(void* scnMdl, bool vis);
    typedef void (*RectFn)(u8* obj, float* rect, const char* left, const char* right);
    // The SDK's dvdfs.o in Brawl's main.dol (rev 1 and rev 2 alike; DVDReadPrio, 0x801F67F0, is
    // HLE.cpp's BrawlbackDVDReadPrioSleepHook's).
    static const DvdOpenFn DVD_OPEN = (DvdOpenFn)0x801F6278;
    static const DvdReadAsyncFn DVD_READ_ASYNC = (DvdReadAsyncFn)0x801F6708;   // DVDReadAsyncPrio
    static const DvdCloseFn DVD_CLOSE = (DvdCloseFn)0x801F6524;
    static const CacheFn DC_INVALIDATE = (CacheFn)0x801D76BC;              // DCInvalidateRange
    static const FreeFn HEAP_FREE = (FreeFn)0x80024A4C;                    // gfHeapManager::free
    static const AllocFn HEAP_ALLOC = (AllocFn)0x800249E4;                 // gfHeapManager::alloc(HeapType, size)
    static const PoolAllocFn POOL_ALLOC = (PoolAllocFn)0x80025C58;         // gfMemoryPool::alloc(pool, size, align)
    static const ResInitFn RES_INIT = (ResInitFn)0x8018EA08;               // nw4r::g3d::ResFile::Init
    static const CreateFn MU_CREATE = (CreateFn)0x800B2394;                // MuObject::create(ResFile*, name, ...)
    static const NameFn CHANGE_ANIM = (NameFn)0x800B534C;                  // MuObject::changeAnimN
    static const RateFn SET_UPDATE_RATE = (RateFn)0x80028650;              // gfModelAnimation::setUpdateRate
    static const ObjFloatFn SET_FRAME_MATCOL = (ObjFloatFn)0x800B7A18;     // MuObject::setFrameMatCol
    static const SetPosFn SET_POS = (SetPosFn)0x800B6838;                  // MuObject::setPos
    static const RectFn GET_RECT = (RectFn)0x800B68F0;                     // between nodes colL / colR
    static const SetVisFn SET_VIS = (SetVisFn)0x80043D20;                  // nwSMSetVisibility

    static const char PATH[] = "/menu2/sc_selcharacter_en.pac";
    static const int HEAP_NETWORK = 6, MENU_HEAP = 0x2A, MODEL_PRIORITY = 0x0A;
    static const u32 CHUNK = 0x20000;              // a read
    // The reads' block: the DVDFileInfo (+0x0C its command's state, +0x34 the file's length), then
    // up to 32 bytes left over from the last read (a token cut by its end), then the read's bytes.
    static const u32 INFO = 0x40, CARRY = 0x20;
    static const s32 DVD_END = 0, DVD_FATAL = -1, DVD_CANCELED = 10;
    static const s16 ENTRY_INDEX = 50;             // the ARC entry with the buttons
    static const u32 MAX_ENTRY = 0x80000;
    static const int GIVE_UP_FRAMES = 60 * 20;     // a read that never lands: words
    static const char* const MODELS[2] = {"MenSelchrState0005_TopN", "MenSelchrState0006_TopN"};
    static const char* const ANIMS[2] = {"MenSelchrState0005_TopN__0", "MenSelchrState0006_TopN__0"};
    static const int HAND_BUTTON[2] = {0x19, 0x1A};       // Brawl's ITEM and STAGE

    enum { ST_IDLE, ST_READING, ST_KEPT, ST_NONE };

    // ---- The plugin's pool --------------------------------------------------------------------
    // Where PPOnlineLoader made it (loader.cpp pluginHeap): the game's MEM2 end + 0x20000, after
    // the Network heap the loader made there on a build without one (REX). The gfMemoryPool is at
    // its start; this module is inside it.
    static void* pluginPool()
    {
        u32 start = *(u32*)0x80003120 + 0x20000;
        if (!isPtr(start)) return NULL;
        void* net = g_HeapInfos[HEAP_NETWORK].m_memoryPool;
        u32 at = (u32)net == start ? start + 0x143800 : start;
        u32 self = (u32)&g_buttonArt;
        if (self < at || self >= at + 0x100000) return NULL;
        u32 sentinel = *(u32*)(at + 0x20);
        if (sentinel < at || sentinel >= at + 0x100000) return NULL;
        return (void*)at;
    }

    // ---- Reading and unpacking ----------------------------------------------------------------
    static struct {
        int state;
        u8* raw;               // the reads' block (Network heap), until the art is there
        u8* info;              // its DVDFileInfo
        u8* dst;               // where a read lands (32-aligned, CARRY bytes after the info)
        bool opened;
        bool reading;          // a read is out (its block is not ours to free until it ends)
        u32 fileLen;
        u32 readOff;           // the next read's offset
        u32 left;              // bytes carried over, just before dst
        int frames;            // since the read began
        // LZ
        u8 type;               // 0x10 or 0x11
        u32 outPos, outTotal;
        u8 flags;
        int bits;
        // the ARC as it comes out
        u32 nextHdr;
        u8 hdr[0x20];
        u8 head[8];
        u8* dest;
        u32 capStart, capSize;
        bool inPool;
        bool done, bad;
        bool dropped;          // its menu copy was freed before it was all there: the read is let go
    } s;
    static u8* s_ring = NULL;   // the LZ history (4 KB of the Network heap while reading: not in the
                                // module's .bss, which every rollback frame saves)

    static void arcByte(u8 b)
    {
        const u32 pos = s.outPos;
        if (pos < 8) {
            s.head[pos] = b;
            if (pos == 3 && (s.head[0] != 'A' || s.head[1] != 'R' || s.head[2] != 'C' || s.head[3] != 0)) s.bad = true;
            return;
        }
        if (pos < 0x40) return;
        if (pos >= s.nextHdr && pos < s.nextHdr + 0x20) {
            s.hdr[pos - s.nextHdr] = b;
            if (pos != s.nextHdr + 0x1F) return;
            s16 idx = (s16)(s.hdr[2] << 8 | s.hdr[3]);
            u32 size = (u32)s.hdr[4] << 24 | (u32)s.hdr[5] << 16 | (u32)s.hdr[6] << 8 | s.hdr[7];
            if (size > 0x1000000) {
                s.bad = true;
                return;
            }
            if (idx == ENTRY_INDEX && !s.dest) {
                if (size < 0x40 || size > MAX_ENTRY) {
                    s.bad = true;
                    return;
                }
                void* pool = pluginPool();
                u8* d = pool ? (u8*)POOL_ALLOC(pool, size, 32) : NULL;
                s.inPool = isPtr((u32)d);
                if (!s.inPool) d = Labels::copyBlock(size);
                if (!d) {
                    s.bad = true;
                    return;
                }
                s.dest = d;
                s.capStart = s.nextHdr + 0x20;
                s.capSize = size;
            }
            s.nextHdr = (s.nextHdr + 0x20 + size + 0x1F) & ~0x1Fu;
            return;
        }
        if (s.dest && pos >= s.capStart && pos < s.capStart + s.capSize) {
            s.dest[pos - s.capStart] = b;
            if (pos == s.capStart + s.capSize - 1) s.done = true;
        }
    }

    static inline void put(u8 b)
    {
        s_ring[s.outPos & 0xFFF] = b;
        arcByte(b);
        s.outPos++;
    }

    // Unpacks what `in` holds, up to a token that is not all there (unless `last`: the file's
    // end); returns the bytes taken.
    static u32 unpack(const u8* in, u32 n, bool last)
    {
        u32 p = 0;
        if (s.type == 0) {
            if (n < 8 || (in[0] != 0x10 && in[0] != 0x11)) {
                s.bad = true;
                return 0;
            }
            s.type = in[0];
            s.outTotal = (u32)in[1] | (u32)in[2] << 8 | (u32)in[3] << 16;
            p = 4;
            if (s.outTotal == 0) {
                s.outTotal = (u32)in[4] | (u32)in[5] << 8 | (u32)in[6] << 16 | (u32)in[7] << 24;
                p = 8;
            }
        }
        while (!s.done && !s.bad) {
            if (s.outPos >= s.outTotal) {
                s.bad = true;   // the end, and no such entry
                break;
            }
            if (s.bits == 0) {
                if (p >= n) {
                    if (last) s.bad = true;
                    break;
                }
                s.flags = in[p++];
                s.bits = 8;
            }
            // (the token's bytes: 1 a literal, 2 a reference, LZ11's longer ones 3 or 4)
            u32 need = !(s.flags & 0x80) ? 1 : s.type == 0x10 || p >= n ? 2 : (in[p] >> 4) == 0 ? 3 : (in[p] >> 4) == 1 ? 4 : 2;
            if (p + need > n) {
                if (last) s.bad = true;   // the file ends inside a token
                break;
            }
            if (s.flags & 0x80) {
                u32 len, disp;
                if (s.type == 0x10) {
                    len = (u32)(in[p] >> 4) + 3;
                    disp = ((u32)(in[p] & 0xF) << 8 | in[p + 1]) + 1;
                    p += 2;
                } else {
                    u32 ind = in[p] >> 4;
                    if (ind == 0) {
                        len = ((u32)(in[p] & 0xF) << 4 | in[p + 1] >> 4) + 0x11;
                        disp = ((u32)(in[p + 1] & 0xF) << 8 | in[p + 2]) + 1;
                        p += 3;
                    } else if (ind == 1) {
                        len = ((u32)(in[p] & 0xF) << 12 | (u32)in[p + 1] << 4 | in[p + 2] >> 4) + 0x111;
                        disp = ((u32)(in[p + 2] & 0xF) << 8 | in[p + 3]) + 1;
                        p += 4;
                    } else {
                        len = ind + 1;
                        disp = ((u32)(in[p] & 0xF) << 8 | in[p + 1]) + 1;
                        p += 2;
                    }
                }
                if (disp > s.outPos) {
                    s.bad = true;
                    break;
                }
                for (u32 i = 0; i < len && !s.done && !s.bad; i++) put(s_ring[(s.outPos - disp) & 0xFFF]);
            } else {
                put(in[p++]);
            }
            s.flags <<= 1;
            s.bits--;
        }
        return p;
    }

    static bool holds(const u8* b, u32 size, const char* name)
    {
        u32 n = strlen(name);
        for (u32 i = 0; i + n <= size; i++) {
            u32 k = 0;
            while (k < n && b[i + k] == (u8)name[k]) k++;
            if (k == n) return true;
        }
        return false;
    }

    // The disc's label textures are IA4 (a texel a byte: 0xFF the white letters, 0xF1 the dark
    // outline and border, 0x01 clear); P+'s file has the same art as CMPR, which every label of
    // the plugin draws into (Labels::renderInBox, rainbowInBox, rules_button.cpp's grey). So each
    // is made CMPR in place, once (half the bytes: it fits), before any model binds it: white,
    // black, their grey and clear, in CMPR's 3-colour mode as renderInBox writes.
    static u8* findTex(u8* bres, u32 size, const char* name)
    {
        u32 n = strlen(name);
        for (u32 off = 0; off + 0x40 <= size; off += 0x20) {
            u8* t = bres + off;
            if (*(u32*)t != 0x54455830 /* TEX0 */) continue;
            s32 no = *(s32*)(t + 0x14);
            if (no <= 0 || off + (u32)no + n + 1 > size) continue;
            const char* tn = (const char*)t + no;
            u32 k = 0;
            while (k < n && tn[k] == name[k]) k++;
            if (k == n && tn[n] == 0) return t;
        }
        return NULL;
    }

    static bool toCmpr(u8* tex)
    {
        const int w = *(u16*)(tex + 0x1C), h = *(u16*)(tex + 0x1E);
        if (*(u32*)(tex + 0x20) == 14) return true;   // (CMPR already)
        if (*(u32*)(tex + 0x20) != 2 || *(u32*)(tex + 0x10) != 0x40 || w != 48 || h != 24) return false;
        u8 ia[48 * 24];
        const u8* src = tex + 0x40;
        for (int y = 0; y < h; y++) {
            for (int x = 0; x < w; x++) ia[y * w + x] = src[((y >> 2) * (w / 8) + (x >> 3)) * 32 + (y & 3) * 8 + (x & 7)];
        }
        u8* out = tex + 0x40;
        for (int by = 0; by < h / 8; by++) {
            for (int bx = 0; bx < w / 8; bx++) {
                u8* blk = out + (by * (w / 8) + bx) * 32;
                for (int sb = 0; sb < 4; sb++) {
                    int sx = bx * 8 + (sb & 1) * 4, sy = by * 8 + (sb >> 1) * 4;
                    u32 idx = 0;
                    for (int yy = 0; yy < 4; yy++) {
                        for (int xx = 0; xx < 4; xx++) {
                            u8 v = ia[(sy + yy) * w + sx + xx];
                            int a = v >> 4, i = v & 15;
                            u32 k = a < 8 ? 3 : i >= 12 ? 1 : i >= 5 ? 2 : 0;
                            idx = (idx << 2) | k;
                        }
                    }
                    *(u16*)(blk + sb * 8) = 0x0000;
                    *(u16*)(blk + sb * 8 + 2) = 0xFFFF;
                    *(u32*)(blk + sb * 8 + 4) = idx;
                }
            }
        }
        *(u32*)(tex + 0x20) = 14;
        return true;
    }

    // The reads' block and the file, once no read is out; false while one still is.
    static bool drain()
    {
        if (s.reading) {
            s32 st = *(s32*)(s.info + 0xC);
            if (st != DVD_END && st != DVD_FATAL && st != DVD_CANCELED) return false;
            s.reading = false;
        }
        if (s.opened) DVD_CLOSE(s.info);
        s.opened = false;
        if (s.raw) HEAP_FREE(s.raw);
        s.raw = s.info = s.dst = NULL;
        if (s_ring) HEAP_FREE(s_ring);
        s_ring = NULL;
        return true;
    }

    static void fail()
    {
        s.dest = NULL;   // (a menu copy is freed with the others; the pool's block is not given back)
        drain();         // (a read still out: when it ends, read())
        s.state = ST_NONE;
        g_buttonArt.state = ST_NONE;
        OSReport("[PPOnline] button art: not from the disc's %s (at %u of %u)\n", PATH, s.outPos, s.outTotal);
    }

    static void issue()
    {
        u32 n = s.fileLen - s.readOff;
        if (n > CHUNK) n = CHUNK;
        n = (n + 31) & ~31u;   // (whole 32-byte units: the SDK reads up to 32 past the end)
        DC_INVALIDATE(s.dst, n);
        s.reading = DVD_READ_ASYNC(s.info, s.dst, (s32)n, (s32)s.readOff, NULL, 2) != 0;
        g_buttonArt.reads++;
        if (!s.reading) fail();
    }

    static void read()
    {
        // A read nobody wants any more (given up, or its copy freed): its block once it ends.
        if (s.raw && (s.state != ST_READING || s.dropped) && !drain()) return;
        if (s.state == ST_READING && s.dropped) {
            s.state = ST_IDLE;
            g_buttonArt.state = ST_IDLE;
        }
        if (s.state == ST_IDLE) {
            memset(&s, 0, sizeof(s));
            s.state = ST_READING;
            s.nextHdr = 0x40;
            g_buttonArt.state = ST_READING;
            s_ring = (u8*)HEAP_ALLOC(HEAP_NETWORK, 0x1000);
            s.raw = (u8*)HEAP_ALLOC(HEAP_NETWORK, 32 + INFO + CARRY + CHUNK);
            if (!s_ring || !s.raw) {
                fail();
                return;
            }
            s.info = (u8*)(((u32)s.raw + 31) & ~31u);
            s.dst = s.info + INFO + CARRY;
            memset(s.info, 0, INFO);
            s.opened = DVD_OPEN(PATH, s.info) != 0;
            s.fileLen = s.opened ? *(u32*)(s.info + 0x34) : 0;
            if (!s.opened || s.fileLen < 0x40) {
                fail();
                return;
            }
            issue();
            return;
        }
        if (s.state != ST_READING) return;
        if (++s.frames > GIVE_UP_FRAMES) {
            fail();
            return;
        }
        s32 st = *(s32*)(s.info + 0xC);
        if (st == DVD_FATAL || st == DVD_CANCELED) {
            s.reading = false;
            fail();
            return;
        }
        if (st != DVD_END) return;   // (still reading)
        s.reading = false;
        u32 n = s.fileLen - s.readOff;
        if (n > CHUNK) n = CHUNK;
        const bool last = s.readOff + n >= s.fileLen;
        u8* in = s.dst - s.left;
        u32 have = s.left + n;
        u32 took = unpack(in, have, last);
        s.readOff += n;
        g_buttonArt.unpacked = s.outPos;
        if (s.bad || (!s.done && (last || have - took > CARRY))) {
            fail();
            return;
        }
        if (!s.done) {
            s.left = have - took;
            for (u32 i = 0; i < s.left; i++) (s.dst - s.left)[i] = in[took + i];   // (backwards by n: no overlap trouble)
            issue();
            return;
        }
        drain();
        if (*(u32*)s.dest != 0x62726573 /* bres */ || !holds(s.dest, s.capSize, MODELS[0]) ||
            !holds(s.dest, s.capSize, MODELS[1])) {
            fail();
            return;
        }
        static const char* const LABELS[2] = {"MenSelchrWifi00Button11", "MenSelchrWifi00Button12"};
        for (int k = 0; k < 2; k++) {
            u8* tex = findTex(s.dest, s.capSize, LABELS[k]);
            if (!tex || !toCmpr(tex)) {
                fail();
                return;
            }
        }
        DCFlushRange(s.dest, s.capSize);
        s.state = ST_KEPT;
        g_buttonArt.state = ST_KEPT;
        g_buttonArt.kept = s.inPool ? (u32)s.dest : 0;
        OSReport("[PPOnline] button art: %u bytes from the disc's %s in %d frames, kept in %s\n", s.capSize, PATH,
                 s.frames, s.inPool ? "the plugin's pool" : "a menu copy");
    }

    // ---- The models ---------------------------------------------------------------------------
    static struct {
        u8* task;              // the character select they belong to
        u8* copy;              // this character select's copy of the entry
        u32 res;               // its ResFile
        u8* obj[2];            // ITEM, STAGE
        bool placed[2];
        bool lit[2];
        int age[2];            // frames since it was made
        float set[2][2];       // the offset given
    } m;
    // Each model's rect's middle without an offset: the disc's model's own place, the same on
    // every character select, measured once per boot (a few frames after it is made: on its first
    // frame the character select's camera may not be set yet, and the rect was 7 units off).
    static float s_native[2][2];
    static bool s_nativeKnown[2];
    static const int MEASURE_AFTER = 4;
    static bool s_hdrShow = false;

    static u8* cssTask()
    {
        u32 mgr = *(u32*)0x805A0060;
        if (!isPtr(mgr)) return NULL;
        u32 scene = *(u32*)(mgr + 4);
        if (!isPtr(scene)) return NULL;
        u32 task = *(u32*)(scene + 0x400);
        return isPtr(task) ? (u8*)task : NULL;
    }

    static bool handOnIt(u8* task, int id)
    {
        int n = *(int*)(task + 0x648);
        for (int i = 0; i < n && i < 4; i++) {
            u8* a = *(u8**)(task + 0x44 + 4 * i);
            if (!isPtr((u32)a)) continue;
            u8* hand = *(u8**)(a + 0x1A8);
            if (isPtr((u32)hand) && *(int*)(hand + 0xAC) == id) return true;
        }
        return false;
    }

    static u8* make(u8* task, int k)
    {
        u8* obj = MU_CREATE(&m.res, MODELS[k], MODEL_PRIORITY, &m.res, MENU_HEAP);
        if (!isPtr((u32)obj)) return NULL;
        CHANGE_ANIM(obj, ANIMS[k]);
        void* anim = *(void**)(obj + 0x14);
        if (isPtr((u32)anim)) SET_UPDATE_RATE(anim, 0.0f);
        u8* group = *(u8**)(task + 0x6C);
        u8* scn = *(u8**)(obj + 0x10);
        if (isPtr((u32)group) && isPtr((u32)scn)) {
            typedef bool (*InsertFn)(u8*, u32, u8*);
            ((InsertFn)(*(u32*)(*(u32*)group + 0x34)))(group, *(u32*)(group + 0xE4), scn);
        }
        if (isPtr((u32)scn)) SET_VIS(scn, false);   // (until placed: then online_menu.cpp hideHeaderArt's)
        g_buttonArt.made++;
        return obj;
    }

    static void makeAll(u8* task)
    {
        if (!m.copy) {
            m.copy = s.inPool ? Labels::copyBlock(s.capSize) : s.dest;
            if (!m.copy) return;
            if (s.inPool) {
                memcpy(m.copy, s.dest, s.capSize);
                DCFlushRange(m.copy, s.capSize);
            }
            m.res = (u32)m.copy;
            RES_INIT(&m.res);
        }
        for (int k = 0; k < 2; k++) {
            if (m.obj[k]) continue;
            m.obj[k] = make(task, k);
            m.placed[k] = m.lit[k] = false;
            m.age[k] = 0;
        }
    }

    // The colour animation's frame controller (MuObject+0x14 -> +0x18), as rules_button.cpp's.
    static u8* clrAnim(u8* obj)
    {
        u8* anim = *(u8**)(obj + 0x14);
        if (!isPtr((u32)anim)) return NULL;
        u8* ctl = *(u8**)(anim + 0x18);
        return isPtr((u32)ctl) && isPtr(*(u32*)ctl) ? ctl : NULL;
    }

    static void light(int k, bool on)
    {
        u8* ctl = clrAnim(m.obj[k]);
        if (!ctl) return;
        typedef float (*GetFn)(u8*);
        typedef void (*SetFn)(u8*, float);
        u32 vt = *(u32*)ctl;
        float frame = ((GetFn)(*(u32*)(vt + 0x2C)))(ctl);
        if (on) {
            if (frame == 0.0f) ((SetFn)(*(u32*)(vt + 0x28)))(ctl, 1.0f);
        } else if (frame > 0.0f) {
            SET_FRAME_MATCOL(m.obj[k], 0.0f);
            ctl = clrAnim(m.obj[k]);
            if (ctl) ((SetFn)(*(u32*)(*(u32*)ctl + 0x28)))(ctl, 0.0f);
        }
        m.lit[k] = on;
    }

    // The build's rect for a word's button (layout.cssButtons [3..6]: left, right, top, bottom):
    // its middle.
    static bool target(int word, float* mid)
    {
        const float* r = WordButtons::rect(word);
        if (!(r[1] > r[0]) || !(r[2] > r[3])) return false;
        mid[0] = (r[0] + r[1]) * 0.5f;
        mid[1] = (r[2] + r[3]) * 0.5f;
        return true;
    }

    static void place(int k)
    {
        if (!m.placed[k]) {
            if (!s_nativeKnown[k]) {
                // Its own place, from its rect (the offset is still 0).
                if (++m.age[k] < MEASURE_AFTER) return;
                float r[4];
                GET_RECT(m.obj[k], r, "colL", "colR");
                if (!(r[1] - r[0] > 0.5f) || !(r[2] - r[3] > 0.5f)) return;
                s_native[k][0] = (r[0] + r[1]) * 0.5f;
                s_native[k][1] = (r[2] + r[3]) * 0.5f;
                s_nativeKnown[k] = true;
                g_buttonArt.native[k * 2] = s_native[k][0];
                g_buttonArt.native[k * 2 + 1] = s_native[k][1];
            }
            m.placed[k] = true;
            m.set[k][0] = m.set[k][1] = 1e9f;
            g_buttonArt.task = (u32)m.task;
            g_buttonArt.obj[k] = (u32)m.obj[k];
        }
        float mid[2];
        if (!target(k ? WordButtons::FFA : WordButtons::PUBLIC, mid)) return;
        float p[3] = {mid[0] - s_native[k][0], mid[1] - s_native[k][1], 0.0f};
        if (p[0] == m.set[k][0] && p[1] == m.set[k][1]) return;
        SET_POS(m.obj[k], p);
        m.set[k][0] = p[0];
        m.set[k][1] = p[1];
    }

    void tick()
    {
        u8* task = cssTask();
        if (!task || !WordButtons::artlessCss(task)) return;
        read();
        if (task != m.task) {
            m.task = task;   // (the old ones went with their task: taskGone)
            m.obj[0] = m.obj[1] = NULL;
            g_buttonArt.obj[0] = g_buttonArt.obj[1] = 0;
            m.copy = NULL;
            m.res = 0;
        }
        if (s.state != ST_KEPT) return;
        makeAll(task);
        for (int k = 0; k < 2; k++) {
            if (!m.obj[k]) continue;
            place(k);
            bool on = s_hdrShow && m.placed[k] && *(u32*)(task + 0x630) == 0 && handOnIt(task, HAND_BUTTON[k]);
            if (on || m.lit[k]) light(k, on);
        }
    }

    u8* model(u8* task, int which)
    {
        if (!task || task != m.task) return NULL;
        int k = which == Build::CSS_ITEM ? 0 : which == Build::CSS_STAGE ? 1 : -1;
        return k >= 0 && m.placed[k] ? m.obj[k] : NULL;
    }

    bool pending(u8* task)
    {
        if (!task || !WordButtons::artlessCss(task)) return false;
        if (s.state == ST_NONE) return false;
        return !model(task, Build::CSS_ITEM) || !model(task, Build::CSS_STAGE);
    }

    bool offset(u8* task, int word, float* pos)
    {
        // RULES and SIT OUT are ITEM's model (rules_button.cpp), PUBLIC ITEM and FFA STAGE.
        int k = word == WordButtons::FFA ? 1 : 0;
        if (!model(task, k ? Build::CSS_STAGE : Build::CSS_ITEM)) return false;
        float mid[2];
        if (!target(word, mid)) return false;
        pos[0] = mid[0] - s_native[k][0];
        pos[1] = mid[1] - s_native[k][1];
        pos[2] = 0.0f;
        return true;
    }

    int at(u8* task, const float* pos, float* rect)
    {
        if (!s_hdrShow || *(u32*)(task + 0x630) != 0) return 0;
        for (int k = 0; k < 2; k++) {
            u8* obj = model(task, k ? Build::CSS_STAGE : Build::CSS_ITEM);
            if (!obj) continue;
            float r[4];
            GET_RECT(obj, r, "colL", "colR");
            if (!(r[0] <= pos[0] && r[1] >= pos[0] && r[3] <= pos[1] && r[2] >= pos[1])) continue;
            if (rect)
                for (int i = 0; i < 4; i++) rect[i] = r[i];
            g_buttonArt.hits++;
            return HAND_BUTTON[k];
        }
        return 0;
    }

    u32* resFile(u8* task)
    {
        return task && task == m.task && m.copy && m.res ? &m.res : NULL;
    }

    bool inCopy(u8* task, const void* p)
    {
        if (!resFile(task)) return false;
        return (u32)p >= (u32)m.copy && (u32)p < (u32)m.copy + s.capSize;
    }

    void header(bool show) { s_hdrShow = show; }

    void taskGone(u8* task)
    {
        if (!task || task != m.task) return;
        for (int k = 0; k < 2; k++) {
            if (!m.obj[k]) continue;
            // As the task deletes its own (vtable at +0x5C, entry +8, 1 = delete); the scene group
            // is gone by now (rules_button.cpp hkTaskDtor).
            typedef void (*DelFn)(u8*, int);
            ((DelFn)(*(u32*)(*(u32*)(m.obj[k] + 0x5C) + 8)))(m.obj[k], 1);
            m.obj[k] = NULL;
            g_buttonArt.obj[k] = 0;
            g_buttonArt.deleted++;
        }
        g_buttonArt.task = 0;
        m.task = NULL;
        m.copy = NULL;
        m.res = 0;
    }

    void forgetCopies()
    {
        m.copy = NULL;
        m.res = 0;
        // Kept in a menu copy (no room in the pool): read again for the next character select.
        if (s.state == ST_KEPT && !s.inPool) {
            s.dest = NULL;
            s.state = ST_IDLE;
            g_buttonArt.state = ST_IDLE;
        }
        // A read under way into a menu copy loses its copy: it is let go (read() frees what is
        // still out when it lands, then starts again on the next character select).
        if (s.state == ST_READING && s.dest && !s.inPool) {
            s.dest = NULL;
            s.dropped = true;
        }
    }
}
#endif
