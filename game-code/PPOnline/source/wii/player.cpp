#ifndef WII_STAGING
#include "wii/build_info.h"
#include "wii/player.h"
#include "wii/network.h"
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
// The profile as the app writes it (wii/app/signin.h save), with the game's own file functions, so that the next start is
// signed in too. False: nothing was kept, and this sign-in lasts until the game closes. A game on USB is never
// written: its driver (usb_gct.h) reports writes as done and drops them, so only the SD driver's own table will do.
bool saveProfile() {
    const unsigned* driver=(const unsigned*)0x8041f3b8;
    if(driver[5]!=0x803ee5d8 || driver[6]!=0x803ee610) return false;
    alignas(32) static unsigned char data[448];
    const char* const parts[2]={(const char*)0x80406920,"pf/plugins/bo-player.bin"};   // the file patch codes' folder: "/Project+/"
    char path[64];
    unsigned n=0;
    for(const char* c:parts) while(*c && n+1<sizeof path) path[n++]=*c++;
    path[n]=0;
    typedef void (*Mutex)(void*);
    void* const files=(void*)0x80494910;      // gfFileIO's
    ((Mutex)0x801debb4)(files);
    void* f=((void*(*)(const char*,const char*))0x803ebeb8)(path,"w");
    bool ok=false;
    if(f) {
        memcpy(data,&profile,sizeof profile);
        ok=((unsigned(*)(const void*,unsigned,unsigned,void*))0x803ebf98)(data,1,sizeof profile,f)==sizeof profile;
        ok=!((int(*)(void*))0x803ebe8c)(f) && ok;
        ((PlayerProfile*)data)->clear();
    }
    ((Mutex)0x801dec90)(files);
    localLog("profile %s\n",ok?"saved":"not saved");
    return ok;
}
}
Transport* startPlayerUdp(char* endpoint);
// With IOS's answer when the network did not start: all a player can tell us from a console.
static const char* networkNotice() {
    static char text[]="Check Wii internet (error -00000). Retrying.";
    const int e=networkError();
    if(!e) return "Check Wii internet. Retrying in 30 seconds.";
    char* p=text+26;
    unsigned n=e<0?-e:e;
    *p++=e<0?'-':'+';
    for(unsigned i=5;i--;n/=10) p[i]=char('0'+n%10);
    return text;
}
void playerTick(unsigned ms) {
    if(Online::inScene("muMenuMain")) startNetwork();        // signed in or not: the sign-in box needs it too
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
    // Signed in on the game's own screen (chat_ui.cpp): goes on as if the profile had been there from the start.
    if(!player.uid && menu.signedOut && chat::signinTake(profile)) {
        chat::signinSaved(saveProfile());
        stopUdp();                            // the log's thread (startOfflineLog): the socket needs its place
        menu.signedOut=false;
        menu.loginNotice=nullptr;
        liveAuth=0;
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
        menu.loginNotice=networkNotice();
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
