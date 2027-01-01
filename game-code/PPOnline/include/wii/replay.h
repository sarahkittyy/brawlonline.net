#pragma once
// Replays on a console: every online game as a .brep in "Brawl Online Replays" on the SD card, the file the PC client
// writes (docs/design/replays.md, docs/wii.md "Replays"). Lives in the plugin: the blocks' heap has no room for it.
//
// While the match runs it only keeps what changed in the pads of each frame that is final (replay_tape.h). It never sees a
// frame that is guessed or played again, so rollback costs nothing extra. The file is made and written once the match has
// left the screen, by a thread that runs only when the game has nothing to do.
namespace wii {
struct Identity;
struct Replays {
    void begin(const Identity& user);         // at the main menu, once: is it switched on, is there an SD card
    // At the match's first frame, when everyone agreed on its setup: `key` is what the setup hash was made of (hi, lo).
    void start(const unsigned char* key,unsigned n,unsigned hi,unsigned lo);
    // Frame f (0 is game frame 120) is final: the pads it was played with, 64 bytes each by in-game port.
    void frame(unsigned f,const void* pads,unsigned gone);
    void sum(unsigned after,unsigned value);  // the state's checksum after frame `after`
    void end(unsigned game,bool timedOut);    // the result is final; `game`: its game frame
    void tick(unsigned ms);                   // every frame of the game
};
extern Replays replays;
struct Clock { unsigned year,month,day,hour,minute,second; };
Clock consoleTime();                          // what the console's clock shows
extern bool pingHidden;                       // the app's other switch, read in begin too (match_hud.cpp drawPing)
}
