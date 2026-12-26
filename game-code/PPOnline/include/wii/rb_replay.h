#pragma once
// Frames played again: source/wii/rb_replay.cpp.
namespace wii { namespace rb {
bool patchable();                  // the game's code is what these hooks expect
void patch(bool on);               // interrupts off
void quietStores(bool on);         // interrupts off: rb_quiet.cpp
enum : unsigned { LcStub=0x800008b0u,IpcStub=0x800008c0u,StopStub=0x800008d0u,RenderStub=0x800008e0u,TaskStub=0x800008f0u };
void hook(unsigned at,unsigned was,unsigned stub,unsigned to); // rb_mem.cpp. to 0: the game's own word back
unsigned bookBytes();              // what replayReset's memory must hold
void replayReset(unsigned scratchTexture,unsigned firstFrame,void* memory);
void soundsBegin(unsigned frame);  // before a pass
void soundsEnd();                  // at the loop top after it
void hideScene(bool on);           // before and after a pass whose picture nobody sees
unsigned waitForLoads();           // at every loop top of a session. The retraces waited
} }
