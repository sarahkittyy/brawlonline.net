// A player's own songs on vBrawl (bug report #1032, 2026-12-24).
//
// A song in a tracklist is the disc's (its id is a sound of Brawl's archive) or a file on the card:
// ids from 0xF000 up, with the file's name in the entry. Playing the second kind is Project+'s
// "Custom Sound Engine", which every build has but vBrawl: there the archive has no such sound, and
// nothing plays. The launcher's Music tab writes such entries for the songs a player adds
// (docs/design/music.md).
//
// Here a song of Brawl's own carries the file: two streams of the Subspace Emissary's have their path
// in the archive pointed at the player's file, and their id is played instead. The engine then
// opens, loops and fades it as any song of its own. Two, in turn: a start of the id that already
// plays does nothing (snd+0x6E4), so one carrier could not go from one added song to the next.
// When the game asks for a carrier itself, it has its own path back.
//
// The engine opens a stream on the disc even when the card's file is what it then reads (File
// Patch Code 3's stream hooks), and gives up on a path the disc has not. So the disc is asked for
// the carrier's own file there.
//
// Every song goes through one of two functions, playBGM (0x80073DB0: starts it) and its twin
// (0x80074018: prepares it, for a match). A build with the Custom Sound Engine is left alone.
#include "own_songs.h"
#include "menu_song.h"

#include <string.h>

namespace OwnSongs {

    static const u32 CSE = 0x801C73D8, CSE_NONE = 0x38600000;   // li r3,0: Brawl's own word there
    static const u32 TLST = 0x8053F200, TLST_MAGIC = 0x544C5354, TLST_MAX = 128;
    static const u32 FIRST_CARD_ID = 0xF000;
    static const u32 SOUND_SYSTEM = 0x805A01D0;
    static const u32 INFO_AT = 0x130;       // in the sound system: the archive reader's INFO block, past its header
    static const u32 INFO_MAGIC = 0x494E464F;
    static const u32 CARRIERS = 2;
    static const u32 CARRIER_ID[CARRIERS] = {0x281F, 0x2820};   // strm/Y01.brstm, strm/Y02.brstm
    static const u32 PATH_MAX = 160;

    struct Carrier {
        char path[PATH_MAX];   // the player's file; empty: never used
        u32 ownPath;           // what the archive had
        u8 ownVolume;
    };
    static Carrier s_carriers[CARRIERS];
    static u32 s_last = CARRIERS - 1;

    typedef int (*PlayFn)(void* snd, u32 id, int a, int b);
    typedef int (*PrepareFn)(void* snd, u32 id, int a);
    static PlayFn s_origPlay = 0;
    static PrepareFn s_origPrepare = 0;
    typedef int (*DiscEntryFn)(const char* path);   // DVDConvertPathToEntrynum: -1 for none
    static DiscEntryFn s_origDiscEntry = 0;

    static bool inMemory(u32 a) { return (a >= 0x80000000 && a < 0x81800000) || (a >= 0x90000000 && a < 0x94000000); }

    static u32 infoBase()
    {
        const u32 snd = *(u32*)SOUND_SYSTEM;
        if (!inMemory(snd)) return 0;
        const u32 base = *(u32*)(snd + INFO_AT);
        return inMemory(base - 8) && *(u32*)(base - 8) == INFO_MAGIC ? base : 0;
    }

    // A table of the INFO block: its count, then a (type, offset) for each entry.
    static u32 entryOf(u32 base, u32 table, u32 index)
    {
        const u32 t = base + *(u32*)(base + table);
        return index < *(u32*)t ? base + *(u32*)(t + 8 + 8 * index) : 0;
    }

    struct Place { u32* path; u8* volume; };

    static bool placeOf(u32 id, u32 base, Place* out)
    {
        const u32 sound = entryOf(base, 0x04, id);
        const u32 file = sound ? entryOf(base, 0x1C, *(u32*)(sound + 4)) : 0;
        if (!file) return false;
        out->path = (u32*)(file + 0x10);
        out->volume = (u8*)(sound + 0x14);
        return true;
    }

    static u8* listEntry(u32 id)
    {
        u8* const tl = (u8*)TLST;
        const u32 n = *(u32*)(tl + 4);
        if (*(u32*)tl != TLST_MAGIC || n > TLST_MAX) return NULL;
        for (u32 i = 0; i < n; i++)
            if (*(u32*)(tl + 0xC + 16 * i) == id) return tl + 0xC + 16 * i;
        return NULL;
    }

    static bool pathOf(const u8* entry, char* out)
    {
        const u16 at = *(const u16*)(entry + 8);
        if (at == 0xFFFF) return false;
        const char* name = (const char*)(TLST + *(u16*)(TLST + 10) + at);
        u32 n = 0;
        for (const char* p = "strm/"; *p; p++) out[n++] = *p;
        while (*name && n < PATH_MAX - 7) out[n++] = *name++;
        if (*name) return false;
        for (const char* p = ".brstm"; *p; p++) out[n++] = *p;
        out[n] = 0;
        return true;
    }

    static bool same(const char* a, const char* b)
    {
        while (*a && *a == *b) a++, b++;
        return *a == *b;
    }

    // The song of a call: `id` is what is played in its place, `entry` the list's entry, which has
    // that id while the call runs (vBrawl's code looks a song's settings up by it).
    struct Call { u32 id; u8* entry; u32 listed; };

    static Call begin(u32 id)
    {
        Call c = {id, NULL, id};
        if (*(u32*)CSE != CSE_NONE) return c;
        const u32 base = infoBase();
        if (!base) return c;
        Place place;
        for (u32 i = 0; i < CARRIERS; i++) {
            if (id != CARRIER_ID[i] || !s_carriers[i].path[0] || !placeOf(id, base, &place)) continue;
            if (*place.path == (u32)s_carriers[i].path - base) {
                *place.path = s_carriers[i].ownPath;
                *place.volume = s_carriers[i].ownVolume;
            }
            s_carriers[i].path[0] = 0;
        }
        u8* const entry = id >= FIRST_CARD_ID ? listEntry(id) : NULL;
        char path[PATH_MAX];
        if (!entry || !pathOf(entry, path)) return c;
        // The one that plays it already keeps it.
        u32 i = same(s_carriers[s_last].path, path) ? s_last : (s_last + 1) % CARRIERS;
        if (!placeOf(CARRIER_ID[i], base, &place)) return c;
        Carrier& k = s_carriers[i];
        const u32 ours = (u32)k.path - base;
        if (*place.path != ours) {
            k.ownPath = *place.path;
            k.ownVolume = *place.volume;
        }
        for (u32 n = 0; n < PATH_MAX; n++) k.path[n] = path[n];
        *place.path = ours;
        *place.volume = entry[6];
        s_last = i;
        c.id = CARRIER_ID[i];
        c.entry = entry;
        *(u32*)entry = c.id;
        return c;
    }

    static void end(const Call& c)
    {
        if (c.entry) *(u32*)c.entry = c.listed;
    }

    static int hkPlay(void* snd, u32 id, int a, int b)
    {
        const u32 before = MenuSong::current();
        const Call c = begin(id);
        const int r = s_origPlay(snd, c.id, a, b);
        end(c);
        MenuSong::asked(id, before);
        return r;
    }

    static int hkPrepare(void* snd, u32 id, int a)
    {
        const u32 before = MenuSong::current();
        const Call c = begin(id);
        const int r = s_origPrepare(snd, c.id, a);
        end(c);
        MenuSong::asked(id, before);
        return r;
    }

    static u32 length(const char* s)
    {
        u32 n = 0;
        while (s[n]) n++;
        return n;
    }

    static int hkDiscEntry(const char* path)
    {
        const int entry = s_origDiscEntry(path);
        const u32 base = entry < 0 ? infoBase() : 0;
        const u32 n = base ? length(path) : 0;
        for (u32 i = 0; i < CARRIERS && n; i++) {
            const Carrier& k = s_carriers[i];
            const u32 own = length(k.path);
            if (!own || own > n || !same(path + n - own, k.path)) continue;
            char disc[PATH_MAX + 16];   // the archive's folder ("/sound/"), then the carrier's file
            const char* const file = (const char*)(base + k.ownPath);
            const u32 folder = n - own;
            if (folder + length(file) >= sizeof(disc)) break;
            for (u32 c = 0; c < folder; c++) disc[c] = path[c];
            strcpy(disc + folder, file);
            return s_origDiscEntry(disc);
        }
        return entry;
    }

    void install(CoreApi* api)
    {
        api->syReplaceFunc(0x801F5F08, reinterpret_cast<void*>(hkDiscEntry), (void**)&s_origDiscEntry);
        api->syReplaceFunc(0x80073DB0, reinterpret_cast<void*>(hkPlay), (void**)&s_origPlay);
        api->syReplaceFunc(0x80074018, reinterpret_cast<void*>(hkPrepare), (void**)&s_origPrepare);
    }
}
