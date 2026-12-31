#pragma once
#include "wii/mm.h"
#include "wii/udp.h"
#include "wii/game_ticket.h"
namespace wii {
enum TicketState { Off, Connecting, AwaitingAck, InQueue, Draining, Matched,
                   Cancelled, Timeout, Disconnected, Rejected, InvalidReply, NoMemory, IoError,
                   Punching, Settling, RawReady, AwaitingLogin, Authenticated };
struct Match {
    Endpoint opponent;
    unsigned localPort, remotePort; // controller slots, one-based
    unsigned localToken, remoteToken;
    bool host;
    char id[128];
    // PPOM units, including the terminator. No borrowed packet pointers.
    unsigned short peerName[16],peerCode[9];
};
// Single owner. Call after the UDP worker has bound its port. Time in monotonic ms.
// Poll until terminal, then close UDP on failure or keep the same socket on success.
TicketState beginTicket(Transport& net, unsigned now, const Identity& user, Request mode,
                        const char* lan, const unsigned char* code, unsigned count,
                        const SearchAgain* again=nullptr);
TicketState pollTicket(unsigned now);
// Start only after Matched. Continue calling pollTicket until RawReady.
TicketState beginPeer(unsigned now);
void cancelTicket();
#if defined(WII_STAGING) || defined(WII_PLAYER)
// Borrowed by the game thread only between RawReady and cancellation.
char* roomScratch(unsigned bytes);
#endif
const Match* ticketResult();
// What the PC client shows when a search ends: mm's own text, or its own for a network failure.
const char* ticketError();
// The whole answer of a room game, Ranked or 2v2 search, from Matched on. Null in the other modes.
const GameTicket* gameTicket();
// After a failed punch: the players (in-game ports, bits) that were never reached.
unsigned unreachablePorts();
// Of a message's string (json) or plain text; a plain text's line break stays one (online_menu.cpp, STATUS_BREAK).
void displayText(unsigned short* dst,unsigned units,const char* utf8,unsigned bytes,bool json);
TicketState parseReply(const char* bytes, unsigned n, TicketState stage, const char* uid, Match& result);
}
