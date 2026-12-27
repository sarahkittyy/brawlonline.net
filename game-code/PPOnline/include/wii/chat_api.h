#pragma once
#include "wii/chat_ui.h"
#include "wii/chat_store.h"
#include "wii/mmlink.h"
#include "wii/player.h"
// The border between the plugin and its chat block (PPOnlineChat, loaded by wii/block.h). The plugin includes
// this file and calls chat by the same names as before, in namespace wii::chat and wii::quick: each call goes to
// the block, or does nothing and answers "no chat" while the block is not there.
namespace wii { namespace chat {
struct Host {                                 // what the block uses of the plugin
    unsigned version;
    unsigned char* (*begin)(); float (*aspect)(); void (*flat)(); void (*quad)(float,float,float,float,unsigned long);
    bool (*inScene)(const char*);
};
struct Api {
    enum : unsigned { Version=4,Extra=38912 };   // Extra: chat's buffers and its worker's stack (chat_thread.cpp)
    unsigned version;
    void (*start)(const char*,const char*); bool (*kept)();
    const char* (*chatKey)(); bool (*receive)(const Json&,unsigned); const char* (*next)(unsigned&); void (*sent)(); void (*lost)();
    void (*leaveMatch)(); void (*matchUp)(bool); void (*tick)(unsigned,bool);
    Sent (*send)(const char*,unsigned); void (*notice)(const char*,unsigned); void (*setIgnored)(unsigned,bool);
    bool (*report)(unsigned,const char*,unsigned);
    bool (*active)(); bool (*usable)(); unsigned (*members)(); const Member& (*member)(unsigned); bool (*isMe)(unsigned); bool (*isIgnored)(unsigned);
    unsigned (*ignoredCount)(); const byte (*(*ignoredList)())[16]; void (*setIgnoredList)(const byte (*)[16],unsigned); bool (*takeIgnoredChanged)();
    void (*where)(bool,bool); void (*pads)(unsigned,bool); void (*draw)(); void (*disable)(bool); void (*fold)(bool); bool (*typing)();
    bool (*setMessages)(const char*,unsigned);
    void (*demo)(unsigned);                   // null but in test builds
    // The sign-in screen for a Wii with no account (signin in chat_ui.cpp), opened from the ONLINE page (netmenu.cpp).
    // signinTake: once, when somebody signed in; the plugin keeps the profile and says whether the card has it now.
    void (*signin)(const mmlink::Calls*); bool (*signinOpen)(); bool (*signinTake)(PlayerProfile&); void (*signinSaved)(bool);
};
#ifndef WII_CHAT_MODULE
extern const Api* api;                        // null: no chat
// Reads the card for a moment, so best on the main menu. Does nothing anywhere but there and on the character select.
// False: not loaded; chat stays off and the game goes on. Safe to call again: it gives up after three reads.
bool load();
extern unsigned loadError;                    // block.h Error
bool start(const char* uid,const char* secret);   // load(), then the block's start (chat_store.h). Until it is true, then once per account
bool signin();                                // load(), then the sign-in screen. False: no block (the caller buzzes as before)
inline bool signinTake(PlayerProfile& p) { return api && api->signinTake(p); }
inline void signinSaved(bool onCard) { if(api) api->signinSaved(onCard); }
inline bool kept() { return api && api->kept(); }
inline const char* chatKey() { return api?api->chatKey():nullptr; }
inline bool receive(const Json& root,unsigned ms) { return api && api->receive(root,ms); }
inline const char* next(unsigned& n) { return api?api->next(n):nullptr; }
inline void sent() { if(api) api->sent(); }
inline void lost() { if(api) api->lost(); }
inline void leaveMatch() { if(api) api->leaveMatch(); }
inline void matchUp(bool connected) { if(api) api->matchUp(connected); }
inline void tick(unsigned ms,bool online) { if(api) api->tick(ms,online); }
inline Sent send(const char* text,unsigned ms) { return api?api->send(text,ms):Sent::NoGroup; }
inline void notice(const char* text,unsigned ms) { if(api) api->notice(text,ms); }
inline void setIgnored(unsigned member,bool on) { if(api) api->setIgnored(member,on); }
inline bool report(unsigned member,const char* reason,unsigned ms) { return api && api->report(member,reason,ms); }
inline bool active() { return api && api->active(); }
inline bool usable() { return api && api->usable(); }
inline unsigned members() { return api?api->members():0; }
inline const Member& member(unsigned i) { return api->member(i); }   // only for i < members()
inline bool isMe(unsigned i) { return api && api->isMe(i); }
inline bool isIgnored(unsigned i) { return api && api->isIgnored(i); }
inline unsigned ignoredCount() { return api?api->ignoredCount():0; }
inline const byte (*ignoredList())[16] { return api?api->ignoredList():nullptr; }
inline void setIgnoredList(const byte (*list)[16],unsigned n) { if(api) api->setIgnoredList(list,n); }
inline bool takeIgnoredChanged() { return api && api->takeIgnoredChanged(); }
inline void where(bool css,bool match) { if(api) api->where(css,match); }
inline void pads(unsigned ms,bool busy) { if(api) api->pads(ms,busy); }   // busy: the D-pad belongs to a menu or another screen
inline void draw() { if(api) api->draw(); }
inline void disable(bool off) { if(api) api->disable(off); }
inline void fold(bool on) { if(api) api->fold(on); }
inline bool typing() { return api && api->typing(); }
inline void demo(unsigned ms) { if(api && api->demo) api->demo(ms); }
#endif
} }
#ifndef WII_CHAT_MODULE
namespace wii { namespace quick { inline bool setMessages(const char* json,unsigned n) { return chat::api && chat::api->setMessages(json,n); } } }
#endif
