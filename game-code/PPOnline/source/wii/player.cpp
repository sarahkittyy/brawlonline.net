#ifndef WII_STAGING
#include "wii/build_info.h"
#include "wii/player.h"
#include "wii/menu.h"
#include "wii/rooms_api.h"
#include "wii/chat_api.h"
#include "online.h"
#include <gf/gf_file_io_handle.h>
#include <gf/gf_heap_manager.h>
#include <gf/gf_memory_pool.h>
#include <memory.h>
#ifdef WII_LOCAL   // the private test server on this PC (tools64/mko64l.py); never in a release
#include <OS/OSError.h>
#define localLog(...) OSReport("[BO-Local] " __VA_ARGS__)
#else
#define localLog(...) ((void)0)
#endif
#ifdef WII_ROLLBACK
#include "wii/rb_api.h"
#include "wii/suggest.h"
#endif
namespace wii {
extern unsigned liveAuth;
namespace {
PlayerProfile profile;
Identity player;
Transport* socket;
bool tried;
unsigned retryAt;
char lan[22];
bool readProfile() {
    gfFileIOHandle file;
    file.read("plugins/bo-player.bin",Heaps::MenuInstance,0);
    void* p=file.getBuffer();
    bool ok=p && file.getSize()==sizeof(profile);
    if(ok) {
        memcpy(&profile,p,sizeof(profile));
        ((PlayerProfile*)p)->clear();
        ok=profile.valid();
    }
    if(p) free(p);
    file.release();
    if(!ok) profile.clear();
    return ok;
}
}
Transport* startPlayerUdp(char* endpoint);
void playerTick(unsigned ms) {
    if(!tried && Online::inScene("muMenuMain")) {
        tried=true;
#ifdef WII_ROLLBACK
        rb::readSwitch();
#endif
        suggest::readSwitch();
        if(!readProfile()) {
            localLog("missing profile\n");
            liveAuth=1;
            menu.signedOut=true;
            menu.loginNotice="Not signed in. Press A to sign in.";
            return;
        }
        player={profile.uid,profile.key,profile.code,profile.name,WII_VERSION,"0.1.0-wii",profile.game};
    }
    if(!player.uid) return;
    // The block signs in: at once when it is there, never when it is refused.
    static bool begun,chatting;
    static unsigned since;
    if(!since && roomsCode::api) since=ms?ms:1;   // from here on, not from boot: the menu is later than 2 s and the key was never waited for
    if(!chatting && Online::inScene("muMenuMain")) chatting=chat::start(player.uid,player.playKey);
    if(!begun) chat::tick(ms,false);          // the key is made in here; from the sign-in on the room block does it (net_game.cpp chatTick)
    player.chatKey=chat::chatKey();
    // hello carries the chat key, made about 140 ms after the start. Without one nobody waits longer than 2 s: no chat then, the rest plays.
    if(roomsCode::api && !begun && (player.chatKey || ms-since>2000)) { begun=true; roomsCode::api->begin(player); }
    if(socket && socket->state()==Failed && !menu.inRoom) {
        menu.detach();
        if(!stopUdp()) return;
        socket=nullptr;
        retryAt=ms+30000;
        menu.loginNotice="Check Wii internet. Retrying in 30 seconds.";
    }
    if(!socket) {
        if(retryAt && int(ms-retryAt)<0) return;
        menu.loginNotice="Connecting to Brawl Online...";
        socket=startPlayerUdp(lan);
        retryAt=socket ? 0 : ms+30000;
    }
    // Cleanup is requested by the game when a player backs out. Rebind
    // only after leaving the battle so its disconnect UI gets the error.
    if(socket && menu.needsClose && !menu.inRoom &&
       PPOM::g_block.local.screen!=PPOM::SCREEN_MATCH) {
        menu.detach();
        if(!stopUdp()) { menu.needsClose=true; return; }
        socket=nullptr;
        retryAt=0;
        return;
    }
    if(!socket || socket->state()!=Searching || menu.net || menu.opening || menu.needsClose) return;
    // The socket is for searches. The sign-in is the permanent connection's hello (rooms.cpp),
    // which stays open beside it; each ticket is checked again by mm.
    const char* why=roomsCode::api?roomsCode::api->error():"";
    if(roomsCode::online()) liveAuth=17;
    else if(*why) menu.loginNotice=why;
    else if(!roomsCode::refused) return;
    if(menu.connect(*socket,player,lan,ms)) {
        if(roomsCode::online() || roomsCode::refused) { menu.loginNotice=nullptr; localLog("accepted\n"); }
    }
}
}
#endif
