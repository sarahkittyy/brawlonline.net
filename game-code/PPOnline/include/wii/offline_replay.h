#pragma once
// Replays of offline matches on a console: source/wii/offline_replay.inc.
namespace wii { namespace offline {
void stage();                                 // a match's stage is being made, and it is no online match's
void step();                                  // the game is about to play a step: with every one, in every scene
void made();                                  // the step is played, its tasks too
} }
