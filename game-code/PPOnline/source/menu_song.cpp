// The menus' song plays on from one menu to the next (bug report #1203, 2026-12-31: "can we make it so
// the menu music doesnt reset so frequently").
//
// Every menu that opens draws a song of Menu.tlst (0x8007923C, its "PlayID" report) and asks sndSystem
// for it, which leaves the music alone only when that id plays already. With one song in the list it
// always does; with several, each menu began another song: the main menu's was cut off by the character
// select's after half a second. So a menu's draw gives the song that plays, when its list has it
// (hkPickBgm, training_room.cpp). The song is known by its file, not by its id: P+ numbers every list's
// songs of the card from F000, so one id is another song in another list (bug reports #147 and #620).
//
// The stage select fades the song out on its pick. Online the character select comes back for a moment
// before the match, and began a song of its own there. Online the stage select leaves the song alone:
// the match's setup ends it (OnlineMatch::setupMatch).
#include "menu_song.h"

#include "online.h"

extern "C" {
    extern u8 g_onlineCss;
}

namespace MenuSong {

    static const u32 SOUND_SYSTEM = 0x805A01D0, SONG_ID = 0x6E4;   // g_sndSystem; -1: no song
    static const u32 TLST = 0x8053F200, TLST_MAGIC = 0x544C5354, TLST_MAX = 128;
    static const u32 NONE = 0xFFFFFFFF;

    static u32 s_id = NONE;   // the song that plays, as sndSystem has it (vBrawl's: own_songs.cpp's carrier)
    static u32 s_key;         // ... and as a list has it (keyOf)

    typedef void (*StopFn)(void* snd, int fadeFrames);
    static StopFn s_origStop = 0;

    static u8* soundSystem()
    {
        const u32 snd = *(u32*)SOUND_SYSTEM;
        return Online::isPtr(snd) ? (u8*)snd : 0;
    }

    // Each player's list is their own, and the ids of the card's songs (0xF000 up) go by their place in
    // it, so those go by their file's name (+8 of the entry, an offset into the names, whose own is at
    // +10 of the list). Replays know a game's song by it too (bug report #1127; PPOM SKINS songPicked).
    u32 keyOf(const u8* tl, const u8* e)
    {
        const u32 id = *(const u32*)e;
        const u16 at = *(const u16*)(e + 8);
        if (id < 0xF000 || at == 0xFFFF) return id;
        u32 h = 0x811C9DC5;   // FNV-1a
        for (const u8* p = tl + *(const u16*)(tl + 10) + at; *p && p < tl + 0x1000; p++) h = (h ^ *p) * 0x01000193;
        return h | 0x80000000;
    }

    u32 current()
    {
        const u8* snd = soundSystem();
        return snd ? *(const u32*)(snd + SONG_ID) : NONE;
    }

    void asked(u32 id, u32 before)
    {
        const u32 now = current();
        if (now == before) return;   // the song that played plays on
        s_id = NONE;
        const u8* tl = (const u8*)TLST;
        const u32 n = *(const u32*)(tl + 4);
        if (now == NONE || *(const u32*)tl != TLST_MAGIC || n > TLST_MAX) return;
        for (u32 i = 0; i < n; i++) {
            const u8* e = tl + 0xC + 16 * i;
            if (*(const u32*)e != id) continue;
            s_id = now;
            s_key = keyOf(tl, e);
            return;
        }
    }

    int kept(const u8* tl, u32 n)
    {
        if (s_id == NONE || current() != s_id || Online::inScene("scMelee")) return -1;
        for (u32 i = 0; i < n; i++) {
            const u8* e = tl + 0xC + 16 * i;
            if (e[7] != 0 && keyOf(tl, e) == s_key) return (int)i;   // (not one the player just switched off)
        }
        return -1;
    }

    static void hkStop(void* snd, int fadeFrames)
    {
        if (g_onlineCss && Online::inScene("scSelStage")) return;
        s_origStop(snd, fadeFrames);
    }

    void stop(int fadeFrames)
    {
        u8* snd = soundSystem();
        if (snd && s_origStop) s_origStop(snd, fadeFrames);
    }

#ifdef WII_PLAYER
    // (Elsewhere own_songs.cpp has these two, and tells asked().)
    typedef int (*PlayFn)(void* snd, u32 id, int a, int b);
    typedef int (*PrepareFn)(void* snd, u32 id, int a);
    static PlayFn s_origPlay = 0;
    static PrepareFn s_origPrepare = 0;

    static int hkPlay(void* snd, u32 id, int a, int b)
    {
        const u32 before = current();
        const int r = s_origPlay(snd, id, a, b);
        asked(id, before);
        return r;
    }

    static int hkPrepare(void* snd, u32 id, int a)
    {
        const u32 before = current();
        const int r = s_origPrepare(snd, id, a);
        asked(id, before);
        return r;
    }
#endif

    void install(CoreApi* api)
    {
        api->syReplaceFunc(0x80073F84, reinterpret_cast<void*>(hkStop), (void**)&s_origStop);
#ifdef WII_PLAYER
        api->syReplaceFunc(0x80073DB0, reinterpret_cast<void*>(hkPlay), (void**)&s_origPlay);
        api->syReplaceFunc(0x80074018, reinterpret_cast<void*>(hkPrepare), (void**)&s_origPrepare);
#endif
    }
}
