#pragma once
#include "wii/lobby.h"
#include "ppom.h"
namespace wii {
// Attach only after network startup and account validation. Configuration
// is borrowed until detach. The owner must then close and rebind UDP.
struct Menu {
    // The account owner keeps the validated profile alive through detach.
    // Only expose it to PPOM after the network worker has bound its socket.
    Transport* opening;
    unsigned openedAt;
    const char* loginNotice;
    bool connect(Transport&,const Identity&,const char*,unsigned ms);
    Transport* net;
    const Identity* account;
    const char* lan;
    TicketState ticket;
    Request requestedMode;
    bool inRoom,needsClose,signedOut;   // signedOut: no account on this Wii (player.cpp): the ONLINE page offers the sign-in
    unsigned now,lockSeen;
    bool attach(Transport&,const Identity&,const char*);
    void detach();
    void fillPlayers(PPOM::Session& session) const;
    void tick(PPOM::Mailbox&,unsigned ms,PPOM::Local* local=nullptr);
};
// Request the game's own launcher route. Direct requires a canonical
// connect code. Unranked clears any previous invite before publishing.
bool queueInvite(PPOM::Local&,Request,const char* code);
extern Menu menu;
}
