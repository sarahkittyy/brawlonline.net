#pragma once

#include <sy_core.h>

// The menus' song plays on from one menu to the next (menu_song.cpp).
namespace MenuSong {
    void install(CoreApi* api);

    // What a song of the list at `tl` is known by in any list (its entry `e`).
    u32 keyOf(const u8* tl, const u8* e);

    // sndSystem is about to be asked for a song / was asked for the song `id` of the list in memory.
    u32 current();
    void asked(u32 id, u32 before);

    // The place in the list of the song that plays now, which a menu's draw keeps; -1: draw one.
    int kept(const u8* tl, u32 n);

    // The song fades out, in any scene.
    void stop(int fadeFrames);
}
