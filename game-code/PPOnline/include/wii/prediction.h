#pragma once
namespace wii {
// Single remote controller. Only predict forward from a contiguous confirmed
// prefix. The session retains older confirmed frames for replay and resimulation.
struct Prediction {
    enum { Window=7 };
    struct Pad { unsigned char data[64]; };
    struct Guess { int frame; unsigned sequence; Pad pad; };
    Guess guesses[8];
    Pad real,future[Window];
    int confirmed,through;
    unsigned debt;
    unsigned used,worse;                      // guesses a suggestion changed, suggestions the judge found worse
    bool ignored;
    using Judge=unsigned (*)(const unsigned char*,const unsigned char*,const unsigned char*);
    Judge judge;
    void reset(Judge cost=nullptr);
    bool suggest(int frame,unsigned seq,const unsigned char* pad);
    const unsigned char* predict(int frame);
    // -2 = noncontiguous, -1 = no correction, otherwise first frame to replay.
    int confirm(int frame,const unsigned char* pad);
private:
    const Guess* newest(int frame,bool exact) const;
    void fill(int frame);
};
}
