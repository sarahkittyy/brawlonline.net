// Test builds only (WII_CHAT_DEMO=1): a room of this player and a made-up "Bob" inside the console, with no network.
// Bob's side runs the real cryptography, so a line on the screen has been signed, sealed, sent, opened and checked.
#if defined(WII_PLAYER) && defined(WII_CHAT_DEMO)
#include "wii/chat_ui.h"
#include "wii/chat_store.h"
#include "online.h"
#include <OS/OSError.h>
namespace wii { namespace chat {
extern unsigned drawTicks;
using namespace chatcrypto;
namespace {
const char Me[]="11111111-1111-4111-8111-111111111111",Bob[]="22222222-2222-4222-8222-222222222222",Group[]="room-KFQB-12";
byte seed[32],pub[32],secret[32],kx[32],kxSig[64],myKx[32],pair[32];
char myKxHex[65],mySigHex[129],json[2400];
unsigned step,at,heard,slowest;
unsigned long long seq;
bool paired;
unsigned ticks() { unsigned t; asm volatile("mftb %0":"=r"(t)); return t; }
void feed(JsonOut& o,unsigned ms) { Json r; if(o.ok() && parseJson(o.out,o.n,r)) receive(r,ms); else OSReport("[Chat-Demo] bad json\n"); }
void group(unsigned ms) {
    char key[65],x[65],s[129];
    toHex(key,pub,32); toHex(x,kx,32); toHex(s,kxSig,64);
    JsonOut o(json,sizeof json);
    o.open('{').key("type").text("chat-group").key("group").text(Group).key("kind").text("room").key("you").text(Me).key("members").open('[');
    o.open('{').key("uid").text(Me).key("displayName").text("alice").key("connectCode").text("ALIC#4").key("idKey").text(chatKey());
    if(myKxHex[0]) o.key("kx").text(myKxHex).key("kxSig").text(mySigHex); else o.key("kx").null().key("kxSig").null();
    o.close('}').open('{').key("uid").text(Bob).key("displayName").text("bob \xe3\x81\xad\xe3\x81\x93").key("connectCode").text("BO#77").key("idKey").text(key)
        .key("kx").text(x).key("kxSig").text(s).close('}').close(']').close('}');
    feed(o,ms);
}
void bobSays(const char* text,unsigned ms) {
    static byte box[MaxBox],sig[64],nonce[24];
    static char hex[2*MaxBox+1];
    const unsigned n=length(text),t=ticks();
    for(unsigned i=0;i<24;++i) nonce[i]=byte(t>>(i&15));
    signMessage(sig,seed,pub,Group,Bob,++seq,text,n);
    toHex(hex,box,seal(box,pair,nonce,Group,Bob,Me,seq,sig,text,n));
    JsonOut o(json,sizeof json);
    o.open('{').key("type").text("chat-msg").key("group").text(Group).key("from").text(Bob).key("box").text(hex).close('}');
    feed(o,ms);
}
}
void demo(unsigned ms) {
    if(step==0) {
        if(!Online::inScene("scSelctCharacter")) return;
        for(unsigned i=0;i<32;++i) { seed[i]=byte(0x20+i); secret[i]=byte(0x60+i); }
        identityPublic(pub,seed); groupPublic(kx,secret); signGroupKey(kxSig,seed,pub,Group,kx);
        start(Me,"a play key for the demo");
        step=1; at=ms;
        OSReport("[Chat-Demo] start, key from file %d\n",kept());
    }
    where(Online::inScene("scSelctCharacter"),Online::inScene("scMelee"));
    if(step==1 && chatKey()) { OSReport("[Chat-Demo] identity %s after %u ms\n",chatKey(),ms-at); group(ms); step=2; at=ms; }
    const unsigned t=ticks();
    tick(ms,true);
    const unsigned spent=ticks()-t;
    if(spent>slowest) { slowest=spent; OSReport("[Chat-Demo] slowest tick %u us\n",spent*1000/60750); }
    unsigned n;
    while(const char* out=next(n)) {          // mm and Bob
        Json o;
        if(parseJson(out,n,o)) {
            if(o.at("type").is("chat-key")) {
                o.at("kx").text(myKxHex,sizeof myKxHex); o.at("sig").text(mySigHex,sizeof mySigHex);
                fromHex(myKx,myKxHex,64);
                paired=pairKey(pair,secret,kx,myKx,Group);
                OSReport("[Chat-Demo] group key after %u ms\n",ms-at);
                group(ms);
                if(step==2) { step=3; at=ms; }
            } else if(o.at("type").is("chat-send")) {
                static Opened p; static byte box[MaxBox];
                const Json b=o.at("boxes").at(Bob);
                const unsigned digits=b.string()?unsigned(b.end-b.p)-2:0;
                const bool ok=digits && digits<=2*MaxBox && fromHex(box,b.p+1,digits) && open(p,pair,Group,Me,Bob,box,digits/2)==Open::Ok &&
                    verifyMessage(member(0).idKey,p.sig,Group,Me,p.seq,p.text,p.n);
                OSReport("[Chat-Demo] bob reads %d: %s\n",ok,ok?p.text:"");
            } else if(o.at("type").is("chat-report")) {
                OSReport("[Chat-Demo] report of %d with %u messages, reason empty %d\n",o.at("from").is(Bob),o.at("messages").size(),o.at("reason").is(""));
                JsonOut r(json,sizeof json);
                r.open('{').key("type").text("chat-reported").key("group").text(Group).key("from").text(Bob).close('}');
                feed(r,ms);
            } else OSReport("[Chat-Demo] other message\n");
        }
        sent();
    }
    static const char* const lines[]={"hello from bob","ggs, that was a very long set and I think we should play one more","\xe3\x81\xad\xe3\x81\x93 \xc3\xa9\xc3\xb1 \xf0\x9f\x98\x80 [ok]"};
    if(step>=3 && step<6 && usable() && ms-at>700) { bobSays(lines[step-3],ms); ++step; at=ms; }
    else if(step==6 && ms-at>700) { OSReport("[Chat-Demo] my line: %d\n",int(send("sent from the Wii",ms))); step=7; at=ms; }
    static unsigned drawn[2],frames[2],worst[2],said;
    const unsigned m=Online::inScene("scMelee");
    if(drawTicks) { drawn[m]+=drawTicks; if(drawTicks>worst[m]) worst[m]=drawTicks; drawTicks=0;
        if(++frames[m]==240) { OSReport("[Chat-Demo] drawing %s: %u us a frame, at most %u\n",m?"match":"css",drawn[m]/240*1000/60750,worst[m]*1000/60750); drawn[m]=frames[m]=worst[m]=0; } }
    if(m && said<3 && usable() && ms-at>3000) { bobSays("said during the match",ms); ++said; at=ms; }
    if(counts().accepted!=heard) { heard=counts().accepted; OSReport("[Chat-Demo] %u lines read, %u ms after the last\n",heard,ms-at); }
}
} }
#endif
