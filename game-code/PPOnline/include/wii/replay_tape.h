#pragma once
// A match's inputs in memory while it is played, and the .brep file (docs/design/replays.md §4) they become after it.
// Nothing of the game or the console in here (tests/test_wii_replay.py runs it on a PC).
//
// While the match runs only frame() and sum() are called, once for each frame that is final: they compare 64 bytes a
// player with the frame before and keep what changed. Everything slow (the format, the compression, the checksums of
// the file, the card) waits for write().
namespace wii {
struct ReplayTape {
    using Byte=unsigned char;
    enum : unsigned {
        Pad=64,Words=Pad/4,
        Chunk=60,                             // frames in one FRMS chunk, as the PC's
        Every=8,                              // a console has a checksum of every eighth frame only (rb_match.inc)
        FrameMost=4*(1+Words*5)               // what one frame can take
    };
    // `ports`: who plays, bits by in-game port. The buffer is the caller's, 4-aligned.
    void begin(Byte* buffer,unsigned bytes,unsigned ports);
    char* text(unsigned& room);               // where the next text goes: INFO, then SETP. Before the first frame
    void keep(unsigned n) { texts[textN++]=n; up+=n; }
    // The next frame's pads as the game played them, 64 bytes each by in-game port; `gone`: ports whose player has left.
    void frame(const void* pads,unsigned gone);
    void sum(unsigned after,unsigned value);  // the state's checksum after frame `after`; only every eighth is kept
    unsigned used() const { return up+cap-down; }

    // The whole file through `sink`, in order. `work`: WorkFor(ports) bytes, 4-aligned. False: the sink refused.
    typedef bool (*Sink)(void* to,const void* data,unsigned n);
    static unsigned RawFor(unsigned players) { return 8+Chunk*(Pad*players+4)+2; }
    static unsigned WorkFor(unsigned players) { return RawFor(players)*9/8+16+RawFor(players)+16; }
    bool write(const Byte (&uid)[16],const char* endg,unsigned endgN,Byte* work,Sink sink,void* to) const;

    Byte* buf; unsigned cap,up,down;          // the frames grow up from the texts, the checksums down from the end
    unsigned texts[2],textN;
    unsigned frames,ports,players;
    bool full;                                // no room any more: the replay ends there
    unsigned last[4][Words];
};
unsigned replayCrc(unsigned crc,const void* data,unsigned n);                     // CRC-32 as zlib's, from 0
unsigned replayDeflate(const unsigned char* in,unsigned n,unsigned char* out);    // a zlib stream; at most n*9/8+16 bytes
}
