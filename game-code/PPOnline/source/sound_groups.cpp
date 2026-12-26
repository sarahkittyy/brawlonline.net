// P+'s stage soundbanks leave the sound archive's tables patched (bug reports #24, #190, #191,
// #365, #481: "the balloon popping caused a desync/pause" on a Smashville alt).
//
// P+'s ReplacementSoundbankEngine.asm (hooks inside SoundArchiveLoader::LoadGroup, 0x801C81B8 and
// 0x801C8370) loads a group from pf/sfx/<bank>_<stage file>.sawnd when there is one, falling back
// to <bank>.sawnd, then to the disc. Loading a .sawnd rewrites the group's lengths in the archive's
// INFO section, which the game keeps for the whole boot: the group's header and data lengths
// (group +0x14..+0x1C), each of its entries (file id, offsets, lengths) and each file's header and
// data lengths. Nothing writes the disc's values back. Bank 0x64 is Smashville's: Clock Town, Onett
// R, Venom R and Hyrule Temple Z bring their own copy of it (064_*.sawnd), a 1,184-byte header and
// 87,184 bytes of sound where the disc's is 1,760 and 1,181,408. Smashville and its other alts
// have none, so after one of those stages the next Smashville read only the first 87 KB of its
// sounds and a cut header, and the balloon's pop played a sound from outside them:
// nw4r::snd ReadWaveInfo (0x801D3790) read a bad pointer and the game hung on every machine in the
// same frame. Played from a fresh boot, the same game's replay did not crash; with bank 0x64's
// tables patched as Onett R leaves them, it hung at the same frame and PC.
//
// So LoadGroup keeps each file's id and lengths the first time a load changes them (what the
// disc's group had before), and writes the group's tables back from them before each later load of
// that group: a stage with its own .sawnd gets them patched again by P+, one without plays the
// disc's bank as the disc has it. The tables are written as P+ writes them, files packed one after
// another, which is how the disc's are laid out (all but two of P+ v3.2.1's stage banks, and those
// two have no .sawnd; a bank laid out otherwise is not kept). Only P+'s stage banks (0x4C-0xAF, the range it looks for <bank>_<stage>.sawnd in:
// stages, minigames and items) are kept: the others load the same <bank>.sawnd every time.
//
// REX's extra banks (0x144 and up; SFXExpand.asm "SoundBank Expansion System" v3.2) had no sound at
// all after a fighter was loaded again with its bank still queued (bug report #1105; most likely #590 too). Those
// banks have no group in the archive, so REX keeps a copy of one per bank in a dictionary: made when
// the bank's group info is read (0x801C7918, in ReadGroupInfo) unless there is one already, erased
// when the bank's memory is freed. The game asks for a bank (reading its group info) on the main
// thread and queues the load behind the frees, so a fighter taken out and loaded again while another
// bank was loading was asked for while its old copy was still there, and then the queued free erased
// it. LoadGroup's .sawnd hook (0x801C81B8) looks the copy up one call before LoadGroup reads the
// group info itself: it found a group of 0 files, took the .sawnd's header for 9 bytes, and the
// patch loop read a file id from the wrong place and wrote two lengths over the start of the
// archive's INFO section. After that no sound or song could start until the game was closed.
// So a bank's group info is read once more before LoadGroup, which makes the copy again.
#include "sound_groups.h"

namespace SoundGroups {

    static const u32 FIRST_BANK = 0x4C, LAST_BANK = 0xAF;
    static const u32 MAX_FILES = 4;     // stage banks have 1-2 files
    // A bank's copy: [bank << 16 | files], then per file its id, header length and data length.
    // 64 words: 16 one-file banks (P+ v3.2.1's card has 13 stage banks with .sawnds).
    static const u32 MAX_WORDS = 1 + 3 * MAX_FILES, POOL_WORDS = 64;
    static u32 s_pool[POOL_WORDS];
    static u32 s_used;

    static u32 word(u32 a) { return *(u32*)a; }
    // A reference vector at INFO + `vec` (a count, then 8-byte references whose +4 is an offset
    // from INFO): item i, or 0.
    static u32 refAt(u32 info, u32 vec, u32 i) { return i < word(info + vec) ? info + word(info + vec + 8 + 8 * i) : 0; }

    // The group object of `bank` in the archive's INFO section (after its magic and size, as P+
    // finds it: SoundArchiveLoader +0x18 the SoundArchive, its +4 the file reader, the reader's
    // +0x28), and the INFO section in `info`; 0 if it is not there.
    static u32 groupOf(void* loader, u32 bank, u32& info)
    {
        const u32 arc = word((u32)loader + 0x18);
        if (arc < 0x80000000) return 0;
        info = word(word(arc + 4) + 0x28);
        if (info < 0x80000000) return 0;
        const u32 g = refAt(info, word(info + 0x24), bank);
        const u32 n = g ? word(info + word(g + 0x24)) : 0;
        return n && n <= MAX_FILES ? g : 0;
    }

    // Each file's id, header and data length now (the group's entries), into `out`; its words, or
    // 0 when the tables are not packed as restore writes them (then the copy could not give them
    // back as they were: two of the disc's stage banks, 0x67 and 0x76, none with a .sawnd).
    static u32 capture(u32 info, u32 g, u32 bank, u32* out)
    {
        const u32 vec = word(g + 0x24), n = word(info + vec), files = word(info + 0x1C);
        u32 head = 0, data = 0;
        bool packed = true;
        out[0] = bank << 16 | n;
        for (u32 k = 0; k < n; k++) {
            const u32 e = refAt(info, vec, k);
            const u32 f = refAt(info, files, word(e));
            const u32 h = word(e + 8), d = word(e + 0x10);
            out[1 + 3 * k] = word(e);
            out[2 + 3 * k] = h;
            out[3 + 3 * k] = d;
            packed = packed && f && word(e + 4) == head && word(e + 0xC) == data && word(f) == h && word(f + 4) == d;
            head += h; data += d;
        }
        packed = packed && word(g + 0x14) == head && word(g + 0x18) == word(g + 0x10) + head && word(g + 0x1C) == data;
        return packed ? 1 + 3 * n : 0;
    }

    // The group's tables from a copy, packed as ReplacementSoundbankEngine writes a .sawnd's.
    static void restore(u32 info, u32 g, const u32* rec)
    {
        const u32 vec = word(g + 0x24), files = word(info + 0x1C);
        u32 head = 0, data = 0;
        for (u32 k = 0; k < (rec[0] & 0xFFFF); k++) {
            const u32 id = rec[1 + 3 * k], h = rec[2 + 3 * k], d = rec[3 + 3 * k];
            u32* e = (u32*)refAt(info, vec, k);
            u32* f = (u32*)refAt(info, files, id);
            if (!e || !f) return;
            e[0] = id; e[1] = head; e[2] = h; e[3] = data; e[4] = d;
            f[0] = h; f[1] = d;
            head += h; data += d;
        }
        u32* gw = (u32*)g;
        gw[5] = head;              // +0x14 header length
        gw[6] = gw[4] + head;      // +0x18 data offset: after the header (+0x10)
        gw[7] = data;              // +0x1C data length
    }

    static const u32 FIRST_EXTRA_BANK = 0x144;   // the disc's archive has groups below it
    // nw4r::snd::detail::SoundArchiveFile::ReadGroupInfo(u32, SoundArchive::GroupInfo*) const
    typedef bool (*ReadGroupInfoFn)(void* file, u32 bank, u32* out);
    static const ReadGroupInfoFn readGroupInfo = (ReadGroupInfoFn)0x801C78A0;

    typedef void* (*LoadGroupFn)(void* loader, u32 bank, void* allocatable, void** waveBuffer, u32 blockSize);
    static LoadGroupFn s_origLoadGroup;

    static void* hkLoadGroup(void* loader, u32 bank, void* allocatable, void** waveBuffer, u32 blockSize)
    {
        u32 info = 0, words = 0, before[MAX_WORDS];
        const u32 g = (bank >= FIRST_BANK && bank <= LAST_BANK) ? groupOf(loader, bank, info) : 0;
        if (g) {
            u32 i = 0;
            while (i < s_used && s_pool[i] >> 16 != bank) i += 1 + 3 * (s_pool[i] & 0xFFFF);
            if (i < s_used) restore(info, g, &s_pool[i]);
            else words = capture(info, g, bank, before);
        }
        if (bank >= FIRST_EXTRA_BANK) {
            const u32 arc = word((u32)loader + 0x18);
            u32 out[16];   // the GroupInfo, unused
            if (arc >= 0x80000000) readGroupInfo((void*)word(arc + 4), bank, out);
        }
        void* result = s_origLoadGroup(loader, bank, allocatable, waveBuffer, blockSize);
        if (words && s_used + words <= POOL_WORDS) {
            u32 after[MAX_WORDS];
            capture(info, g, bank, after);
            for (u32 i = 0; i < words; i++) {
                if (before[i] != after[i]) {   // a .sawnd changed them: keep the disc's
                    for (u32 j = 0; j < words; j++) s_pool[s_used + j] = before[j];
                    s_used += words;
                    break;
                }
            }
        }
        return result;
    }

    void install(CoreApi* api)
    {
        // nw4r::snd::detail::SoundArchiveLoader::LoadGroup(u32, SoundMemoryAllocatable*, void**, u32)
        api->syReplaceFunc(0x801C8180, reinterpret_cast<void*>(hkLoadGroup), (void**)&s_origLoadGroup);
    }
}
