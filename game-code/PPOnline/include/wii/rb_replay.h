#pragma once
// Frames played again: source/wii/rb_replay.cpp.
namespace wii { namespace rb {
bool patchable();                  // the game's code is what these hooks expect
void patch(bool on);               // interrupts off
void quietStores(bool on);         // interrupts off: rb_quiet.cpp
void fastReverb(bool on);          // interrupts off: rb_reverb.cpp
void fastLogic(unsigned which);    // interrupts off: rb_speed.cpp, a bit for each place
void fastTurn();                   // bench builds: the places the bench asks for
void fastDrawing(unsigned want);   // interrupts off: rb_draw.cpp
void drawTurn(unsigned frame);     // bench builds: what the bench asks for
enum : unsigned { LcStub=0x800008b0u,IpcStub=0x800008c0u,StopStub=0x800008d0u,RenderStub=0x800008e0u,TaskStub=0x800008f0u,
                 EndStub=0x800004f0u,ViewStub=0x800007e0u }; // behind the calls' own (rb_replay.cpp, Hole)
void hook(unsigned at,unsigned was,unsigned stub,unsigned to); // rb_mem.cpp. to 0: the game's own word back
unsigned bookBytes();              // what replayReset's memory must hold
void replayReset(unsigned scratchTexture,unsigned firstFrame,void* memory);
void soundsBegin(unsigned frame);  // before a pass
void soundsEnd();                  // at the loop top after it
void hideScene(bool on);           // before and after a pass whose picture nobody sees
// The card has the less-lag codes (tools/wii/lag_codes.py): a picture is copied at the end of its own frame, so a frame
// that is played again never has to draw. False: the game's own order, one frame later.
bool lessLag();
unsigned waitForLoads();           // at every loop top of a session. The retraces waited
} }
