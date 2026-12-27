// The plugin's side of chat: loads its block (PPOnlineChat) and lends it the HUD's text writer.
#ifdef WII_PLAYER
#include "wii/chat_api.h"
#include "wii/block.h"
#include "wii/rooms_api.h"
#include "online.h"
#include <OS/OSError.h>
namespace MatchHud { unsigned char* chatBegin(); float chatAspect(); void chatFlat(); void chatQuad(float,float,float,float,unsigned long); }
namespace wii { namespace chat {
const Api* api;
unsigned loadError;
namespace {
block::Code loaded;
const Host host={Api::Version,MatchHud::chatBegin,MatchHud::chatAspect,MatchHud::chatFlat,MatchHud::chatQuad,Online::inScene};
}
bool load() {
    static unsigned tries;
    if(api || tries==3) return api!=nullptr;  // each try reads the card
    if(!Online::inScene("muMenuMain") && !Online::inScene("scSelctCharacter")) return false;
    ++tries;
    block::File file;
    block::open(file);
    static const block::Home homes[]={block::SoundHeap};
    if(block::load(loaded,file,block::Chat,homes,sizeof homes/sizeof *homes,Api::Extra,&host)) api=(const Api*)loaded.api;
    block::close(file);
    loadError=loaded.error;
#ifdef WII_LOCAL
    OSReport("[Block] chat: error %d, %d bytes at %08x, %d left\n",loadError,loaded.bytes,loaded.base,block::freeIn(block::SoundHeap.heap));
#endif
#ifdef WII_CHAT_DEMO
    OSReport("[Block] chat: error %d, %d bytes at %08x\n",loadError,loaded.bytes,loaded.base);
#endif
    return api!=nullptr;
}
bool start(const char* uid,const char* secret) { if(!load()) return false; api->start(uid,secret); return true; }
bool signin() { if(!load() || !roomsCode::api) return false; api->signin(roomsCode::api->link); return true; }
} }
#endif
