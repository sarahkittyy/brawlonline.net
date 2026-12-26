#include "wii/chat_quick.h"
namespace wii { namespace quick {
namespace {
const char* const Default[Messages]={"ggs","brb","good luck","one more",   // up: up, right, down, left
    "sorry","lol","nerf jigglypuff","my b",                                // right
    "gotta go","let's play again later","bad connection","one sec",        // down
    "well played","thanks","too good","that was fun"};                     // left
enum : unsigned { Pad=PadLeft|PadRight|PadDown|PadUp,Cancel=4,MaxPresses=8 };
char pool[Pool];                              // the player's own messages, one after the other
const char* own[Messages];
bool custom,css,visible;
unsigned shownAt,previous[4],pressN;
bool holdB[4];
unsigned char presses[MaxPresses];
View view;
chat::Sent (*sender)(const char*,unsigned);
bool groupHasAny(unsigned g) { for(unsigned d=0;d<4;++d) if(*message(4*g+d)) return true; return false; }
void press(unsigned p) { if(pressN<MaxPresses) presses[pressN++]=(unsigned char)p; }
}
const char* message(unsigned slot) { return slot>=Messages ? "" : custom ? own[slot] : Default[slot]; }
void defaults() { custom=false; }
bool setMessages(const char* json,unsigned n) {
    static char raw[4*chattext::MaxBytes],clean[chattext::MaxBytes+1];
    Json root; long long version;
    if(!parseJson(json,n,root) || !root.object() || !root.at("version").number(1,1,version)) return false;
    const Json list=root.at("messages");
    if(!list.array() || list.size()!=Messages) return false;
    for(Json e=list.first();e;e=list.next(e)) if(!e.string()) return false;
    unsigned used=1,i=0;
    pool[0]=0;
    for(Json e=list.first();e;e=list.next(e),++i) {
        e.text(raw,sizeof raw);
        const unsigned k=chattext::clean(clean,sizeof clean,raw,length(raw));
        if(!k || used+k+1>Pool) { own[i]=pool; continue; }            // empty, or no room left for it
        own[i]=pool+used;
        for(unsigned c=0;c<=k;++c) pool[used++]=clean[c];
    }
    custom=true;
    return true;
}
void onCss(bool on) { css=on; }
void shown(bool on,unsigned ms) { visible=on; shownAt=ms; }
bool usable(unsigned ms) {
    if(!css || !visible || ms-shownAt>StaleMs) return false;
    for(unsigned g=0;g<4;++g) if(groupHasAny(g)) return true;
    return false;
}
void filterPad(int port,unsigned short* buttons,unsigned ms) {
    if(port<0 || port>=4 || !buttons) return;
    const unsigned now=*buttons&(Pad|PadB),pressed=now&~previous[port];
    previous[port]=now;
    const bool open=view.open;
    if(!(now&PadB)) holdB[port]=false;
    else if(open) holdB[port]=true;           // the B that closes a group is not the game's, until it is let go
    if(holdB[port]) *buttons&=(unsigned short)~PadB;
    if(!usable(ms)) return;
    *buttons&=(unsigned short)~Pad;
    if(pressed&PadUp) press(Up);
    if(pressed&PadRight) press(Right);
    if(pressed&PadDown) press(Down);
    if(pressed&PadLeft) press(Left);
    if(open && (pressed&PadB)) press(Cancel);
}
const View& tick(unsigned ms,chat::Sent* result) {
    if(view.open && ms-view.lastPress>=OpenMs) view.open=false;
    if(!usable(ms)) { pressN=0; view.open=false; }
    for(unsigned i=0;i<pressN;++i) {
        const unsigned p=presses[i];
        if(p==Cancel) view.open=false;
        else if(!view.open) {
            if(!groupHasAny(p)) continue;
            view.open=true; view.group=p; view.since=view.lastPress=ms;
        } else {
            view.lastPress=ms;
            const char* text=message(4*view.group+p);
            if(!*text) { view.open=false; continue; }
            const chat::Sent r=sender?sender(text,ms):chat::send(text,ms);
            if(result) *result=r;
            if(r==chat::Sent::Sent) view.open=false;   // a refused line keeps it open, with why under it
        }
    }
    pressN=0;
    return view;
}
void sendWith(chat::Sent (*send)(const char*,unsigned)) { sender=send; }
} }
