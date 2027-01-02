#ifndef WII_STAGING
#include "wii/build_info.h"
#include "wii/player.h"
#include "wii/network.h"
#include "wii/menu.h"
#include "wii/rooms_api.h"
#include "wii/chat_api.h"
#include "wii/replay.h"
#include "wii/prefs.h"
#include "wii/game_log.h"
#include "online.h"
#include "skins.h"
#include <gf/gf_file_io_handle.h>
#include <gf/gf_heap_manager.h>
#include <gf/gf_memory_pool.h>
#include <memory.h>
#include <string.h>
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
// The profile as the app writes it (wii/app/signin.h save), with the game's own file functions, so that the next start is
// signed in too. False: nothing was kept, and this sign-in lasts until the game closes. A game on USB is never
// written: its driver (usb_gct.h) reports writes as done and drops them, so only the SD driver's own table will do.
bool writeCard(const char* name,const void* data,unsigned size) {
    const unsigned* driver=(const unsigned*)0x8041f3b8;
    if(driver[5]!=0x803ee5d8 || driver[6]!=0x803ee610) return false;
    const char* const parts[2]={(const char*)0x80406920,name};   // the file patch codes' folder: "/Project+/"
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
        ok=((unsigned(*)(const void*,unsigned,unsigned,void*))0x803ebf98)(data,1,size,f)==size;
        ok=!((int(*)(void*))0x803ebe8c)(f) && ok;
    }
    ((Mutex)0x801dec90)(files);
    return ok;
}
namespace {
alignas(32) unsigned char cardData[1120];
bool saveProfile() {
    memcpy(cardData,&profile,sizeof profile);
    const bool ok=writeCard("pf/plugins/bo-player.bin",cardData,sizeof profile);
    ((PlayerProfile*)cardData)->clear();
    localLog("profile %s\n",ok?"saved":"not saved");
    return ok;
}
// What the network's steps answered, for whoever helps a player whose game doesn't reach the server. Only from the
// menu, when there is something new, and not for ever.
void saveNetNotes(unsigned ms) {
    static unsigned last,writes;
    if(writes>=24 || ms-last<4000) return;
    last=ms;
    const unsigned n=netNotes((char*)cardData,sizeof cardData);
    if(n) { ++writes; writeCard("pf/plugins/bo-net.txt",cardData,n); }
}
}
Transport* startPlayerUdp(char* endpoint);
static char* put(char* to,const char* c) { while(*c) *to++=*c++; *to=0; return to; }
static char* decimal(char* to,int v) {
    unsigned u=v<0?-v:v,k=0;
    if(v<0) *to++='-';
    char digits[10];
    do digits[k++]=char('0'+u%10); while(u/=10);
    while(k) *to++=digits[--k];
    return to;
}
// With IOS's answer when the network did not start: all a player can tell us from a console.
static const char* networkNotice() {
    static char text[64];
    const int e=networkError();
    if(!e) return "Check Wii internet. Retrying.";
    // A USB LAN adapter is there (link 3) and IOS refuses to start on it: two players had that in one port, not in the other.
    if(e==-33 && netNoted("link",0)==3) {
        static char port[64];                 // its own: the page prints a line again only when it is another one
        put(decimal(put(port,"Try the LAN adapter in the other USB port (error "),e),").");
        return port;
    }
    put(decimal(put(text,"Check Wii internet (error "),e),"). Retrying.");
    return text;
}
// "Can't reach the server." with how far it got: link/start/name, the same numbers as in bo-net.txt.
static const char* unreachedNotice() {
    static char text[80];
    char* p=put(text,"Can't reach the server. (");
    const int v[]={netNoted("link",0),networkError(),netNoted("mm name",99)};
    for(unsigned i=0;i<3;++i) {
        if(i) *p++='/';
        p=decimal(p,v[i]);
    }
    put(p,")");
    return text;
}
void playerTick(unsigned ms) {
    if(Online::inScene("muMenuMain")) { startNetwork(); saveNetNotes(ms); }   // signed in or not: the sign-in box needs it too
    if(!tried && Online::inScene("muMenuMain")) {
        tried=true;
#ifdef WII_ROLLBACK
        rb::readSwitch();
#endif
        suggest::readSwitch();
        Skins::readCard();
        prefs::read();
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
    if(!player.uid) {
        // Offline matches are kept without an account too.
        if(menu.signedOut && roomsCode::api) { player.version=WII_VERSION; replays.begin(player); }
        return;
    }
    // The block signs in: at once when it is there, never when it is refused.
    static bool begun,chatting;
    static unsigned since;
    if(!since && roomsCode::api) since=ms?ms:1;   // from here on, not from boot: the menu is later than 2 s and the key was never waited for
    // Disable Chat: its block is not even loaded, but for the sign-in screen, which is in it.
    const bool noChat=prefs::on.noChat;
    if(noChat) chat::disable(true);
    else if(!chatting && Online::inScene("muMenuMain")) chatting=chat::start(player.uid,player.playKey);
    if(!begun) chat::tick(ms,false);          // the key is made in here; from the sign-in on the room block does it (net_game.cpp chatTick)
    player.chatKey=chat::chatKey();
    player.blind=prefs::on.blind;
    // hello carries the chat key, made about 140 ms after the start. Without one nobody waits longer than 2 s: no chat then, the rest plays.
    if(roomsCode::api && !begun && (player.chatKey || noChat || ms-since>2000)) { begun=true; roomsCode::api->begin(player); replays.begin(player); }
    if(socket && socket->state()==Failed && !menu.inRoom) {
        menu.detach();
        if(!stopUdp()) return;
        socket=nullptr;
        retryAt=ms+5000;
        menu.loginNotice=networkNotice();
    }
    if(!socket) {
        if(retryAt && int(ms-retryAt)<0) return;
        menu.loginNotice="Connecting to Brawl Online...";
        socket=startPlayerUdp(lan);
        retryAt=socket ? 0 : ms+30000;
    }
    // It waits for the network by itself (waitForNetwork) and goes on the moment that is there.
    if(socket && socket->state()==Opening && !menu.inRoom)
        menu.loginNotice=networkUp() || !networkError()?"Connecting to Brawl Online...":networkNotice();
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
    else if(*why) menu.loginNotice=!strncmp(why,"Can't reach",11)?unreachedNotice():why;
    else if(!roomsCode::refused) return;
    if(menu.connect(*socket,player,lan,ms)) {
        if(roomsCode::online() || roomsCode::refused) { menu.loginNotice=nullptr; localLog("accepted\n"); }
    }
}
}
#endif
