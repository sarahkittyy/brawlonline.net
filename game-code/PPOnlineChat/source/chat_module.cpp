// Chat as a block of its own, packed inside PPOnline.rel and loaded by PPOnline/source/wii/chat_load.cpp. Its
// sources are PPOnline's (part_*.cpp includes them); this file is its border: wii/chat_api.h.
#include "wii/chat_api.h"
#include "online.h"
namespace wii { namespace chat {
void workspace(byte* buffers);                // chat_thread.cpp
void signin(const mmlink::Calls*); bool signinOpen(); bool signinTake(PlayerProfile&); void signinSaved(bool);   // chat_ui.cpp
#ifdef WII_CHAT_DEMO
void demo(unsigned ms);
#endif
namespace {
const Host* host;
const Api table={Api::Version,start,kept,chatKey,receive,next,sent,lost,leaveMatch,matchUp,tick,send,notice,setIgnored,report,
    active,usable,members,member,isMe,isIgnored,ignoredCount,ignoredList,setIgnoredList,takeIgnoredChanged,
    where,pads,draw,disable,fold,typing,quick::setMessages,
#ifdef WII_CHAT_DEMO
    demo,
#else
    nullptr,
#endif
    signin,signinOpen,signinTake,signinSaved
};
}
} }
// The names chat's sources use of the plugin.
namespace MatchHud {
unsigned char* chatBegin() { return wii::chat::host->begin(); }
float chatAspect() { return wii::chat::host->aspect(); }
void chatFlat() { wii::chat::host->flat(); }
void chatQuad(float x0,float y0,float x1,float y1,unsigned long rgba) { wii::chat::host->quad(x0,y0,x1,y1,rgba); }
}
namespace Online { bool inScene(const char* name) { return wii::chat::host->inScene(name); } }
extern "C" {
typedef void (*Ctor)();
extern const Ctor _ctors[];
const void* _prolog(const wii::chat::Host* host,unsigned char* extra) {
    if(host->version!=wii::chat::Api::Version || !extra) return nullptr;
    wii::chat::host=host;
    for(const Ctor* c=_ctors;*c;++c) (*c)();
    wii::chat::workspace(extra);
    return &wii::chat::table;
}
void _epilog() {}
void _unresolved() {}
}
