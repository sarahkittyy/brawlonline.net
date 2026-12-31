#pragma once
#include "wii/lobby.h"
#include "ppom.h"
namespace wii {
// Call only after filling a fresh SS_LOBBY session with the ticket's validated
// rules and accounts. The caller owns PPOM and the scene transition.
// Consume the game's own lock-in only once per change. The local controller
// number is private, only the controller family crosses the network.
bool selectFromGame(Lobby&,const PPOM::Local&,unsigned& seen);
bool stageSession(const Lobby& lobby, PPOM::Session& session);
}
