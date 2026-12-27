// Drawn as match_hud.cpp draws: the game's text renderer (ms::CharWriter) and its resident system font, flat quads,
// the 640x480 space, after the frame. Sizes and colours are the PC client's (OnlineChatUI.cpp, QuickChatUI.cpp) for
// a picture 480 lines high. Nothing here is part of the game's state.
#ifdef WII_PLAYER
#include "wii/chat_ui.h"
#include "wii/chat_api.h"
#include "wii/chat_jobs.h"
#define WII_QR_VERSIONS 3                     // 29 x 29: the sign-in link
#include "wii/qr.h"
#include <memory.h>
// match_hud.cpp: the text writer, the 640x480 space and flat quads.
namespace MatchHud { unsigned char* chatBegin(); float chatAspect(); void chatFlat(); void chatQuad(float,float,float,float,unsigned long); }
namespace Online { bool inScene(const char* name); }   // chat_module.cpp: the host's
namespace wii { namespace chat {
namespace {
typedef unsigned short u16_;
// --- the game's functions, as match_hud.cpp names them
#define DOL(ret,args,at) ((ret(*)args)(at))
unsigned char* cw;                            // match_hud.cpp's writer
void setF(unsigned o,float v) { *(float*)(cw+o)=v; }
float getF(unsigned o) { return *(float*)(cw+o); }
void setU(unsigned o,unsigned v) { *(unsigned*)(cw+o)=v; }
bool ptr(unsigned p) { return (p>=0x80000000 && p<0x81800000) || (p>=0x90000000 && p<0x93400000); }
// PC: 13 px * (height / 720)^0.3, at least 12.
constexpr float Text=12,Row=14,Pad=4,X0=12,Y0=12,W=205,H=144,Glyph=24;   // Glyph: the font's line at scale 1
constexpr unsigned FadeAfter=8000,NoticeMs=3000;
const unsigned NameColor[4]={0xff6e6eff,0x6ea0ffff,0xf5d75aff,0x6ed778ff};
enum : unsigned { White=0xffffffff,Grey=0xaaaab4ff,Dim=0x808080ff,Spoiler=0x3a3c44ff };
float ax,ox,alpha;                            // x is squeezed by `ax` around `ox` on a 16:9 picture
bool onCss_,inMatch_,off,folded;
unsigned noticeUntil,readUpTo,lastSeen,lastAt;
const char* noticeText;
// the keyboard
bool keys_,upper;
int keyPort,keyX,keyY;
unsigned inputN;
char input[chattext::MaxBytes+1];
const char* const Keys[2][4]={{"1234567890","qwertyuiop","asdfghjkl'","zxcvbnm,.?"},{"!@#$%&*()/","QWERTYUIOP","ASDFGHJKL\"","ZXCVBNM-:;"}};
// the player menu (R on the keyboard): the PC's DrawMemberMenu, same words. By uid, for players come and go.
bool menu_,question; unsigned item;
char menuUid[37];
const char* quickNotice;
unsigned clock_;
#ifdef WII_CHAT_DEMO
}
unsigned drawTicks;
namespace {
#endif

unsigned fade(unsigned rgba,float a) { return (rgba&~255u)|unsigned(float(rgba&255)*a+0.5f); }
void flat() { MatchHud::chatFlat(); }
void quad(float x0,float y0,float x1,float y1,unsigned rgba) {
    MatchHud::chatQuad(ox+(x0-ox)*ax,y0,ox+(x1-ox)*ax,y1,fade(rgba,alpha));
}
void triangle(const float (&p)[3][2],unsigned rgba) {
    volatile float* f=(volatile float*)0xcc008000; volatile unsigned* u=(volatile unsigned*)0xcc008000;
    DOL(void,(int,int,unsigned short),0x801f1088)(0x90,0,3);
    for(unsigned i=0;i<3;++i) { *f=ox+(p[i][0]-ox)*ax; *f=p[i][1]; *f=0; *u=fade(rgba,alpha); }
}
// A character the font can draw: itself, else what the game's own fallback finds (Text::fallbackChar, in the hooked
// lookup), else '?'. Past the BMP there is nothing to ask for.
u16_ drawable(unsigned cp) {
    if(cp<0x20) return ' ';
    if(cp>0xffff) return '?';
    void* font=*(void**)(cw+0x48);
    if(!ptr(unsigned(font))) return u16_(cp);
    const unsigned info=*(unsigned*)((char*)font+0x14);
    if(!ptr(info)) return u16_(cp);
    unsigned m=*(unsigned*)(info+0x10);
    for(int guard=0;ptr(m) && guard<64;++guard,m=*(unsigned*)(m+8))
        if(cp>=*(u16_*)m && cp<=*(u16_*)(m+2)) return DOL(u16_,(void*,const void*,u16_),0x8015e410)(font,(void*)m,u16_(cp))==0xffff ? u16_('?') : u16_(cp);
    return '?';
}
float widthOf(u16_ c,float size) {
    static signed char ascii[0x60];           // the font's advances, asked once
    static bool have[0x60];
    void* font=*(void**)(cw+0x48);
    if(!ptr(unsigned(font))) return size*0.5f;
    const bool common=c>=0x20 && c<0x80;
    int adv;
    if(common && have[c-0x20]) adv=ascii[c-0x20];
    else {
        unsigned char g[0x40];
        memset(g,0,sizeof g);
        ((void(*)(void*,void*,u16_))*(unsigned*)(*(unsigned*)font+0x50))(font,g,c);
        adv=(signed char)g[6];
        if(common) { ascii[c-0x20]=(signed char)adv; have[c-0x20]=true; }
    }
    return float(adv)*size/Glyph*getF(0x58)*getF(0x68);   // as ms::CharWriter::Print advances
}
// Prints n bytes of UTF-8 from x, its line's top at y; returns where it ended. No edge: the window is behind it.
float print(const char* s,unsigned n,float x,float y,float size,unsigned rgba) {
    for(unsigned o=0x08;o<=0x18;o+=4) setU(o,fade(rgba,alpha));   // the writer's own alpha (+0x42) does nothing here
    cw[0x42]=0xff; cw[0x43]=0;
    const float k=size/Glyph;
    setF(0x24,k*ax); setF(0x28,k); setF(0x50,1); setF(0x5c,0); setU(0x60,0);
    setF(0x2c,ox+(x-ox)*ax); setF(0x30,y); setF(0x34,0);
    DOL(void,(void*),0x8006eeec)(cw);
    DOL(void,(int,int,int),0x801f4774)(0,7,0);
    DOL(void,(int),0x801f136c)(0);
    for(unsigned i=0,cp;i<n && chattext::decode(s,n,i,cp);) {
        const u16_ c=drawable(cp);
        DOL(void,(void*,u16_),0x8006fe50)(cw,c);
        x+=widthOf(c,size);
    }
    return x;
}
float width(const char* s,unsigned n,float size) {
    float w=0;
    for(unsigned i=0,cp;i<n && chattext::decode(s,n,i,cp);) w+=widthOf(drawable(cp),size);
    return w;
}
// The bytes of the next row of at most `max`: broken at a space, a word longer than a row wherever it ends.
unsigned rowOf(const char* s,unsigned n,float max,float size) {
    float w=0; unsigned i=0,space=0,cp;
    while(i<n) {
        unsigned next=i;
        if(!chattext::decode(s,n,next,cp)) return n;
        w+=widthOf(drawable(cp),size);
        if(w>max && i) return space?space:i;
        i=next;
        if(cp==' ') space=i;
    }
    return n;
}
struct Shown { const Line64* line; unsigned short from,n; };
constexpr unsigned MaxRows=8;
Shown rows[MaxRows]; unsigned rowN,rowsSerial=~0u;
// The newest rows that fit, oldest first. Worked out again only when something was said.
void layout(unsigned fit) {
    if(rowsSerial==serial()) return;
    rowsSerial=serial(); rowN=0;
    for(Line64* l=firstLine();l;l=nextLine(l)) {
        const char* s=l->text(); unsigned at=0;
        const float head=l->kind==LineKind::System?0:width(l->name(),l->nameN,Text)+width(": ",2,Text);
        while(at<l->textN) {
            const unsigned k=rowOf(s+at,l->textN-at,W-2*Pad-(at?0:head),Text);
            if(rowN==fit) { for(unsigned i=1;i<fit;++i) rows[i-1]=rows[i]; --rowN; }
            rows[rowN++]={l,(unsigned short)at,(unsigned short)k};
            at+=k;
        }
    }
}
unsigned unread() {
    unsigned n=0;
    for(Line64* l=firstLine();l;l=nextLine(l)) n+=l->kind==LineKind::Message && l->id>readUpTo && !ignored(l->uid);
    return n;
}
void dpadIcon(float x,float y,float s,unsigned rgba) { quad(x+s/3,y,x+2*s/3,y+s,rgba); quad(x,y+s/3,x+s,y+2*s/3,rgba); }
void window(unsigned ms) {
    unsigned newest=0;
    for(Line64* l=firstLine();l;l=nextLine(l)) if(l->kind!=LineKind::System) { newest=l->id; lastAt=l->at; }
    if(newest!=lastSeen) lastSeen=newest;
    const bool shut=folded || allIgnored();
    char title[40];
    Line t(title,sizeof title);
    t.add("Chat");
    if(shut) { const unsigned n=unread(); if(n) t.add(" - ").num(n).add(" unread"); }
    else readUpTo=newest;
    // PC: faded to 35% in a match, 8 s after the last line.
    alpha=inMatch_ && !keys_ && !shut && ms-lastAt>FadeAfter ? 0.35f : 1;
    ox=X0;
    const float bar=Row+2,w=shut?width(title,t.n,Text)+2*Pad+(quick::usable(ms)?Text+Pad:0):W,back=inMatch_?0.55f:0.85f;
    flat();
    if(shut) { quad(X0,Y0-4,X0+w,Y0-4+bar,0x294a7aff); }
    else {
        quad(X0,Y0,X0+W,Y0+H,0x0f0f0f00|unsigned(back*255));
        quad(X0,Y0,X0+W,Y0+bar,keys_?0x294a7aff:0x0a0a0aff);
        quad(X0,Y0+bar,X0+W,Y0+2*bar,0x242424ff);
        quad(X0+Pad,Y0+H-bar-Pad,X0+W-Pad,Y0+H-Pad,0x1d2f498a);
    }
    if(quick::usable(ms)) dpadIcon(shut?X0+w-Text-Pad+2:X0+W-Text-Pad,shut?Y0-2:Y0+bar+2,Text-2,0xbec1ccff);
    print(title,t.n,X0+Pad,shut?Y0-3:Y0+1,Text,White);
    if(shut) return;
    float x=X0+Pad;
    for(unsigned i=0;i<members() && x<X0+W-3*Text;++i) {
        const Member& m=member(i);
        const unsigned n=length(m.name);
        const float room=X0+W-2*Text-x;
        print(m.name,width(m.name,n,Text)>room?rowOf(m.name,n,room,Text):n,x,Y0+bar+1,Text,NameColor[i&3]);
        x+=width(m.name,n,Text)+Text;
    }
    const float top=Y0+2*bar+3;
    unsigned fit=unsigned((H-3*bar-Pad-5)/Row);
    if(fit>MaxRows) fit=MaxRows;
    layout(fit);
    for(unsigned i=0;i<rowN;++i) {
        const Line64& l=*rows[i].line;
        const float y=top+float(i)*Row;
        x=X0+Pad;
        if(l.kind!=LineKind::System && !rows[i].from) { x=print(l.name(),l.nameN,x,y,Text,NameColor[l.color&3]); x=print(": ",2,x,y,Text,White); }
        const char* s=l.text()+rows[i].from;
        if(l.kind==LineKind::Message && !l.revealed && ignored(l.uid)) { const float e=x+width(s,rows[i].n,Text); flat(); quad(x,y,e,y+Text,Spoiler); }
        else print(s,rows[i].n,x,y,Text,l.kind==LineKind::System?Grey:White);
    }
    const float y=Y0+H-bar-Pad+1;
    if(noticeText && int(noticeUntil-ms)>0) print(noticeText,length(noticeText),X0+2*Pad,y,Text,0xffb080ff);
    else if(!inputN && !keys_) print("Message",7,X0+2*Pad,y,Text,Dim);
    else {                                    // the end of what is typed, and the caret
        unsigned from=0;
        while(width(input+from,inputN-from,Text)>W-5*Pad) { ++from; while((input[from]&0xc0)==0x80) ++from; }
        x=print(input+from,inputN-from,X0+2*Pad,y,Text,White);
        if(keys_ && (ms/500&1)) { flat(); quad(x+1,y,x+2,y+Text,White); }
    }
}
const char* why(Sent r) {
    return r==Sent::NoGroup?"Not in a room or match.":r==Sent::NoReaders?"Nobody can read chat yet.":r==Sent::TooFast?"You're sending messages too fast.":nullptr;
}
struct Wrapped { unsigned short from[8],n[8]; unsigned count; float w; };
void wrap(Wrapped& o,const char* s,float max,float size) {
    o.count=0; o.w=0;
    for(unsigned at=0,n=length(s);at<n && o.count<8;++o.count) {
        unsigned k=rowOf(s+at,n-at,max,size),shown=k;
        while(shown && s[at+shown-1]==' ') --shown;
        o.from[o.count]=(unsigned short)at; o.n[o.count]=(unsigned short)shown;
        const float w=width(s+at,shown,size);
        if(w>o.w) o.w=w;
        at+=k;
    }
}
float most(float a,float b) { return a>b?a:b; }
void menu(const quick::View& v,unsigned ms) { // QuickChatUI.cpp's Draw, measure for measure, with square corners
    const float T=Text*1.35f,L=T*Row/Text,arm=1.05f*T,dpad=3*arm,pad=T,gap=0.8f*T,dash=1.2f*T,maxW=most(0,640*0.78f);
    ox=320; alpha=ms-v.since<120?float(ms-v.since)/120:1;
    Wrapped w[4];
    const char* text[4];
    for(unsigned d=0;d<4;++d) text[d]=quick::message(4*v.group+d);
    float side=(maxW-2*pad-dpad-2*gap)*0.5f;
    if(side>10.5f*T) side=10.5f*T;
    wrap(w[quick::Left],text[quick::Left],side,T); wrap(w[quick::Right],text[quick::Right],side,T);
    const float sideW=most(most(w[quick::Left].w,w[quick::Right].w),dash),middleW=2*sideW+2*gap+dpad;
    const float tall=most(middleW,20*T<maxW-2*pad?20*T:maxW-2*pad);
    wrap(w[quick::Up],text[quick::Up],tall,T); wrap(w[quick::Down],text[quick::Down],tall,T);
    const float small=T*0.85f,inner=most(middleW,most(w[quick::Up].w,w[quick::Down].w));
    auto height=[&](unsigned d) { return most(float(w[d].count),1)*L; };
    const float up=height(quick::Up),down=height(quick::Down),middle=most(dpad,most(height(quick::Left),height(quick::Right)));
    const float panelW=inner+2*pad,panelH=up+down+middle+2*gap+2*pad+(quickNotice?gap*0.8f+small*Row/Text:0);
    const float x0=320-panelW*0.5f,y0=240-panelH*0.5f,x1=x0+panelW,y1=y0+panelH,gx=320,gy=y0+pad+up+gap+middle*0.5f,h=arm*0.5f,big=arm*1.5f;
    unsigned accent=NameColor[0];
    for(unsigned i=0;i<members();++i) if(isMe(i)) accent=NameColor[i&3];
    flat();
    for(int i=3;i>=1;--i) quad(x0-2*i,y0-2*i+2,x1+2*i,y1+2*i+2,0x00000028);
    quad(x0-1,y0-1,x1+1,y1+1,0xffffff1a);
    quad(x0,y0,x1,y1,0x111217ee);
    quad(gx-h,gy-big,gx+h,gy+big,0x404450ff); quad(gx-big,gy-h,gx+big,gy+h,0x404450ff);
    const float dir[4][2]={{0,-1},{1,0},{0,1},{-1,0}};
    for(unsigned d=0;d<4;++d) {
        const float dx=dir[d][0],dy=dir[d][1],cx=gx+dx*arm,cy=gy+dy*arm;
        const bool lit=d==v.group;
        if(lit) quad(cx-h,cy-h,cx+h,cy+h,accent);
        const float n=0.3f*arm,mx=cx+dx*0.08f*arm,my=cy+dy*0.08f*arm,bx=mx-dx*n*0.4f,by=my-dy*n*0.4f,sx=-dy*n*0.7f,sy=dx*n*0.7f;
        const float tri[3][2]={{mx+dx*n*0.6f,my+dy*n*0.6f},{bx+sx,by+sy},{bx-sx,by-sy}};
        triangle(tri,lit?0x111217dcu:0x969bacffu);
    }
    quad(gx-0.18f*arm,gy-0.18f*arm,gx+0.18f*arm,gy+0.18f*arm,0x2c2f38ff);
    const float timer=most(2,0.12f*T),ty=y1-pad*0.42f,half=(x1-x0-1.1f*T)*0.5f,left=float(quick::OpenMs-(ms-v.lastPress))/quick::OpenMs;
    quad(320-half,ty-timer*0.5f,320+half,ty+timer*0.5f,0xffffff12);
    if(left>0) quad(320-half*left,ty-timer*0.5f,320+half*left,ty+timer*0.5f,(accent&~255u)|217);
    for(unsigned d=0;d<4;++d) {
        const float top=d==quick::Up?y0+pad:d==quick::Down?y0+pad+up+gap+middle+gap:gy-height(d)*0.5f;
        const float at=d==quick::Left?gx-big-gap:d==quick::Right?gx+big+gap:gx;
        if(!w[d].count) {
            const float x=d==quick::Left?at-dash:d==quick::Right?at:at-dash*0.5f,y=top+L*0.5f;
            flat(); quad(x,y-1,x+dash,y+1,0x565a68ff);
            continue;
        }
        for(unsigned i=0;i<w[d].count;++i) {
            const char* s=text[d]+w[d].from[i];
            const float k=width(s,w[d].n[i],T);
            print(s,w[d].n[i],d==quick::Left?at-k:d==quick::Right?at:at-k*0.5f,top+float(i)*L,T,0xeceef4ff);
        }
    }
    if(quickNotice) { const unsigned n=length(quickNotice); print(quickNotice,n,320-width(quickNotice,n,small)*0.5f,y0+pad+up+middle+down+2*gap+gap*0.8f,small,0xffb080ff); }
}
unsigned menuMember() {                       // members(): gone
    unsigned i=0;
    while(i<members() && !same(member(i).uid,menuUid)) ++i;
    return i;
}
void menuNext(int step) {                     // the next player who is not this one; none: no menu
    const unsigned n=members();
    unsigned i=menu_?menuMember():step>0?n-1:0;
    menu_=false;
    for(unsigned k=0;k<n && !menu_;++k) {
        i=(i+n+step)%n;
        if(!isMe(i)) { copyText(menuUid,sizeof menuUid,member(i).uid); menu_=true; }
    }
    question=false; item=0;
}
void memberMenu() {
    const unsigned i=menuMember();
    if(i>=members()) return;
    const Member& m=member(i);
    const char* line[3]={question?"Send their recent messages to the moderators?":nullptr,question?"Report":isIgnored(i)?"Unignore user":"Ignore user",question?"Cancel":"Report..."};
    char who[104];
    Line w(who,sizeof who);
    w.add(m.name);
    if(m.code[0]) w.add(" (").add(m.code).add(")");
    float wide=width(who,w.n,Text);
    for(const char* s:line) if(s) wide=most(wide,width(s,length(s),Text));
    const float x=320-wide*0.5f,y0=328-Pad-(question?4:3)*Row-3*Pad;
    ox=320; alpha=1;
    flat();
    quad(x-2*Pad,y0,x+wide+2*Pad,330-Pad,0x111217ee);
    quad(x-Pad,y0+Pad+Row,x+wide+Pad,y0+Pad+Row+1,0xffffff30);
    float y=y0+2*Pad+Row;
    quad(x-Pad,y+(float(item)+(question?1:0))*Row+2,x+wide+Pad,y+(float(item)+(question?2:1))*Row+2,0x294a7aff);
    print(who,w.n,x,y0+Pad,Text,NameColor[i&3]);
    for(const char* s:line) if(s) { print(s,length(s),x,y,Text,White); y+=Row; }
}
void memberPad(unsigned pressed,unsigned ms) {
    const unsigned i=menuMember();
    if(i>=members() || (pressed&0x200)) { menu_=false; return; }
    if(pressed&12) item^=1;
    if(!question && (pressed&3)) menuNext(pressed&1?-1:1);
    else if(pressed&0x100) {
        if(question) {
            menu_=false;
            if(!item && !report(i,"",ms)) { noticeText="Nothing to report."; noticeUntil=ms+NoticeMs; }
        } else if(item) { question=true; item=0; }
        else { setIgnored(i,!isIgnored(i)); menu_=false; }
    }
}
void keyboard() {                             // ours: the PC has a keyboard
    const float cell=22,kw=10*cell,x0=320-kw*0.5f-6,y0=330,x1=320+kw*0.5f+6,y1=y0+4*cell+32;
    ox=320; alpha=1;
    flat();
    quad(x0,y0,x1,y1,0x111217ee);
    quad(320-kw*0.5f+float(keyX)*cell+1,y0+4+float(keyY)*cell+1,320-kw*0.5f+float(keyX+1)*cell-1,y0+4+float(keyY+1)*cell-1,0x294a7aff);
    for(int r=0;r<4;++r) for(int i=0;i<10;++i) {
        const char* c=&Keys[upper][r][i];
        print(c,1,320-kw*0.5f+(float(i)+0.5f)*cell-width(c,1,15)*0.5f,y0+6+float(r)*cell,15,White);
    }
    static const char* const hint[2][2]={{"A type  B delete  X space  Y shift","START send  R player  Z close"},{"A choose  B back","Left/Right player"}};
    for(int r=0;r<2;++r) {
        const char* s=hint[menu_][r];
        print(s,length(s),320-width(s,length(s),9)*0.5f,y0+4*cell+7+float(r)*11,9,Grey);
    }
    if(menu_) memberMenu();
}
void type(char c) {
    if(inputN+1>chattext::MaxBytes || chattext::points(input,inputN)>=chattext::MaxPoints) return;
    input[inputN++]=c; input[inputN]=0;
}
void submit(unsigned ms) {
    const Sent r=send(input,ms);
    if(r==Sent::Empty) keys_=false;           // PC: Enter on an empty box leaves it
    else if(r!=Sent::Sent) { noticeText=why(r); noticeUntil=ms+NoticeMs; return; }
    inputN=0; input[0]=0;
}
}
// ---- The sign-in screen: a Wii with no account pressed A on an online mode (netmenu.cpp lockedOnlineButtons). It shows a
// QR code and 6 digits for brawlonline.net/wii/signin; once somebody logs in there, mm sends the account, sealed to a key
// made here (server: mm::wii_signin). The game has no HTTPS, so this is the connection it plays with, before any hello.
// Up only on the main menu.
namespace {
enum SignStep : unsigned char { SignClosed,SignConnecting,SignKeying,SignWaiting,SignCode,SignOpening,SignTaken,SignDone,SignFailed };
SignStep signStep;
const mmlink::Calls* signLink;
unsigned signSince,signHeld[4];
bool signAsked,signReady,signKept,signRetried,signLetGo;   // signAsked: this connection was asked for; signReady: a profile for signinTake;
                                              // signLetGo: closed, and the button that did it is still held
char signDigits[7],signError[96];
byte signSecret[32],signOwn[32];
PlayerProfile signProfile;
Qr signQr;
void signGo(SignStep s) { signStep=s; signSince=clock_; }
void signFail(const char* why) { copyText(signError,sizeof signError,why); signLink->close(); signGo(SignFailed); }
void signConnect() { signAsked=false; if(wake()) signGo(SignConnecting); else signFail("Low memory. Restart your Wii."); }
void signClose() { signLink->close(); chatcrypto::wipe(signSecret,sizeof signSecret); signStep=SignClosed; signLetGo=true; }
// The account's four lines as the app would have saved them. The game key only has to name Project+ (server games.rs): the
// app's, over the card's files, is not to be had here.
bool signRead(chatcrypto::Opened& o) {
    signProfile.clear();
    char* const field[]={signProfile.uid,signProfile.key,signProfile.code,signProfile.name};
    const unsigned cap[]={sizeof signProfile.uid,sizeof signProfile.key,sizeof signProfile.code,sizeof signProfile.name};
    unsigned at=0,k=0;
    for(unsigned i=0;i<o.n;++i) {
        if(o.text[i]=='\n') { if(++at==4) return false; k=0; }
        else { if(k+1>=cap[at]) return false; field[at][k++]=o.text[i]; }
    }
    if(at!=3) return false;
    for(unsigned i=0;i<4;++i) signProfile.magic[i]="BWA1"[i];
    for(unsigned i=0;i<41;++i) signProfile.game[i]=i<9?"Project+:"[i]:'0';
    signProfile.sign();
    return signProfile.valid();
}
void signAnswer(const char* text,unsigned n) {
    Json o;
    if(!parseJson(text,n,o) || !o.object()) return;
    if(o.at("type").is("wii-signin-code")) {
        char why[96];
        o.at("error").text(why,sizeof why);
        if(why[0]) { signFail(why); return; }
        char link[]="https://brawlonline.net/wii/signin/#000000";
        bool digits=o.at("code").text(signDigits,sizeof signDigits)==6;
        for(unsigned i=0;i<6;++i) { digits=digits && signDigits[i]>='0' && signDigits[i]<='9'; link[sizeof link-7+i]=signDigits[i]; }
        if(!digits || !qrEncode(link,signQr)) { signFail("Brawl Online did not return a code."); return; }
        signGo(SignCode);
    } else if(o.at("type").is("wii-signin-account") && signStep==SignCode) {
        Job* j=idleJob();
        static char hex[2*chatcrypto::MaxBox+1];
        char kx[65];
        const unsigned h=o.at("box").text(hex,sizeof hex);
        if(!j || o.at("kx").text(kx,sizeof kx)!=64 || !chatcrypto::fromHex(j->kx,kx,64) || !h || (h&1) || !chatcrypto::fromHex(j->box[0],hex,h)) {
            signFail("Brawl Online did not return a profile."); return;
        }
        j->kind=Kind::SignOpen; j->boxN[0]=h/2;
        for(unsigned i=0;i<32;++i) { j->secret[i]=signSecret[i]; j->own[i]=signOwn[i]; }
        chatcrypto::wipe(signSecret,sizeof signSecret);
        submitJob();
        signGo(SignOpening);
    }
}
// Every frame while it is up: the connection and the worker's answers.
void signTick(unsigned ms) {
    const Link64 link=signLink->state();
    if(signStep==SignKeying || signStep==SignOpening) {
        if(!jobDone()) return;
        Job& j=*idleJob();
        if(signStep==SignKeying) {
            for(unsigned i=0;i<32;++i) { signSecret[i]=j.secret[i]; signOwn[i]=j.own[i]; }
            chatcrypto::wipe(j.secret,32);
            char kx[65],text[128];
            chatcrypto::toHex(kx,signOwn,32);
            JsonOut o(text,sizeof text);
            o.open('{').key("type").text("wii-signin").key("kx").text(kx).close('}');
            if(!o.ok() || !signLink->send(text,o.n)) signFail("Can't reach the server.");
            else signGo(SignWaiting);
        } else {
            const bool ok=j.ok && signRead(j.plain);
            chatcrypto::wipe(&j.plain,sizeof j.plain);
            if(!ok) { signProfile.clear(); signFail("Brawl Online did not return a profile."); }
            else { signLink->close(); signReady=true; signGo(SignTaken); }
        }
        return;
    }
    if(signStep==SignConnecting) {
        // The last connection may still be closing: open() says no until it has.
        // The time counts from here: the block may have been loaded for this very press, with no clock yet.
        if(!signAsked) { signAsked=signLink->open(); signSince=ms; }
        else if(link==Link64::Up) {
            if(Job* j=idleJob()) { j->kind=Kind::SignKey; submitJob(); signGo(SignKeying); }
        } else if(link!=Link64::Opening || ms-signSince>12000) signFail("Can't reach the server.");
        return;
    }
    if(signStep!=SignWaiting && signStep!=SignCode) return;
    unsigned n;
    if(const char* m=signLink->receive(n)) { signAnswer(m,n); signLink->release(); return; }
    if(link==Link64::Lost || link==Link64::Closed) {
        // The server started again under a shown code: the next one by itself, once.
        if(signStep==SignCode && !signRetried) { signRetried=true; signConnect(); }
        else signFail("Lost the connection to the server.");
    } else if(signStep==SignWaiting && ms-signSince>10000) signFail("Can't reach the server.");
}
// The panel, wide enough for its longest line; a longer one is drawn smaller, never over the edge.
constexpr float SignX0=84,SignX1=556,SignY0=104,SignY1=376,SignPad=16;
float fitted(const char* s,unsigned n,float size,float room) { const float w=width(s,n,size); return w>room?size*room/w:size; }
void centred(const char* s,float y,float size,unsigned rgba,float x0=SignX0+SignPad,float x1=SignX1-SignPad) {
    const unsigned n=length(s);
    size=fitted(s,n,size,x1-x0);
    print(s,n,(x0+x1-width(s,n,size))*0.5f,y,size,rgba);
}
}
void signin(const mmlink::Calls* link) {
    if(signStep!=SignClosed || signReady) return;
    signLink=link; signRetried=false;
    for(unsigned& h:signHeld) h=~0u;          // the A that opened it
    signConnect();
}
bool signinOpen() { return signStep!=SignClosed; }
bool signinTake(PlayerProfile& p) {
    if(!signReady) return false;
    p=signProfile; signReady=false;
    return true;
}
void signinSaved(bool onCard) { signKept=onCard; if(signStep==SignTaken) signGo(SignDone); }
// While it is up, no button or stick of any controller reaches the game (as online_menu.cpp freezePads).
bool signinPads(unsigned ms) {
    if(signStep==SignClosed && !signLetGo) return false;
    if(!Online::inScene("muMenuMain")) { if(signStep!=SignClosed) signClose(); return signLetGo=false; }
    const unsigned system=*(unsigned*)0x805a0040;
    if(!ptr(system)) return true;
    unsigned pressed=0;
    for(int port=0;port<4;++port) {
        const unsigned* f=(const unsigned*)(system+0x244+0x40*port);
        pressed|=f[0]&~signHeld[port];
        signHeld[port]=f[0];
        stir(f[0]^f[1]<<3,*(const unsigned*)(system+0x244+0x40*port+0x30));
    }
    for(unsigned at=0x244;at<0x944;at+=0x40) { unsigned* g=(unsigned*)(system+at); for(int i=0;i<6;++i) g[i]=0; g[12]=0; }
    enum : unsigned { A=0x100,B=0x200,Start=0x1000 };
    // Closed: the game would take the button for a new press, and B would leave the ONLINE page as well.
    if(signStep==SignClosed) {
        signLetGo=(signHeld[0]|signHeld[1]|signHeld[2]|signHeld[3])&(A|B|Start);
        return true;
    }
    // Not while the worker has a job: its answer would be taken for the next one's.
    const bool busy=signStep==SignKeying || signStep==SignOpening || signStep==SignTaken;
    if(!busy && (pressed&B)) { signClose(); return true; }
    if(pressed&(A|Start)) {
        if(signStep==SignDone) { signClose(); return true; }
        if(signStep==SignFailed) { signRetried=false; signConnect(); return true; }
    }
    signTick(ms);
    return true;
}
bool signinDraw() {
    if(signStep==SignClosed) return false;
    cw=MatchHud::chatBegin(); ax=MatchHud::chatAspect(); ox=320; alpha=1;
    flat();
    MatchHud::chatQuad(-8,-8,648,488,0x000000a0);
    const float x0=SignX0,x1=SignX1,y0=SignY0,y1=SignY1;
    quad(x0-3,y0-3,x1+3,y1+3,0xe6e6e6ff);
    quad(x0,y0,x1,y1,0x1a1d22f8);
    quad(x0,y0,x1,y0+40,0x16584eff);          // the launcher's colour
    const char* keys="B  Back";
    if(signStep==SignCode) {
        // On white with the 4 blank modules around it that a phone needs.
        constexpr float each=5;
        const float side=each*float(signQr.size+8),qx=x0+SignPad,qy=y0+52;
        quad(qx,qy,qx+side,qy+side,0xffffffff);
        for(int y=0;y<signQr.size;++y) for(int x=0;x<signQr.size;) {
            int to=x;
            while(to<signQr.size && signQr.dark[y][to]) ++to;
            if(to>x) quad(qx+each*float(x+4),qy+each*float(y+4),qx+each*float(to+4),qy+each*float(y+5),0x000000ff);
            x=to+1;
        }
        const float tx=qx+side+SignPad,tx1=x1-SignPad;
        char shown[8];
        for(unsigned i=0;i<7;++i) shown[i]=i==3?' ':signDigits[i>3?i-1:i];
        shown[7]=0;
        centred("Scan this with your phone, or open",qy+8,13,Grey,tx,tx1);
        centred("brawlonline.net/wii/signin",qy+32,16,White,tx,tx1);
        centred("and enter:",qy+58,13,Grey,tx,tx1);
        centred(shown,qy+82,46,White,tx,tx1);
        centred("This Wii then signs in by itself.",qy+150,12,Grey,tx,tx1);
    } else if(signStep==SignDone) {
        centred("Signed in",y0+80,24,White);
        char who[80];
        Line(who,sizeof who).add(signProfile.name).add("   ").add(signProfile.code);
        centred(who,y0+116,15,White);
        centred(signKept?"This Wii now plays online with your account.":"Not saved on the card: sign in again after a restart.",y0+150,13,Grey);
        keys="A  Continue";
    } else if(signStep==SignFailed) {
        centred(signError,y0+108,15,White);
        keys="A  Try again        B  Back";
    } else {
        const bool in=signStep==SignOpening || signStep==SignTaken;
        centred(in?"Signing in...":"Getting a code...",y0+108,15,White);
        if(in) keys="";
    }
    centred("Sign in to Brawl Online",y0+3,19,White);
    centred(keys,y1-26,12,Grey);
    return true;
}
bool typing() { return keys_; }
void where(bool css,bool match) { onCss_=css; inMatch_=match; }
void disable(bool o) { off=o; if(o) keys_=false; }
void fold(bool on) { folded=on; }
void pads(unsigned ms,bool busy) {
    clock_=ms;
    if(signinPads(ms)) return;
    const bool shownNow=!off && active();
    quick::onCss(onCss_ && !keys_ && !busy);
    quick::shown(shownNow,ms);
    if(keys_ && (!shownNow || !onCss_)) keys_=false;
    if(!keys_) menu_=false;
    const unsigned system=*(unsigned*)0x805a0040;
    if(!ptr(system)) return;
    enum : unsigned { A=0x100,B=0x200,X=0x400,Y=0x800,Z=0x10,R=0x20,Start=0x1000,Dpad=15 };
    const bool wasOpen=quick::tick(ms,nullptr).open;   // times out what was open before this frame's presses
    unsigned any=0;
    for(int port=0;port<4;++port) {
        unsigned* f=(unsigned*)(system+0x244+0x40*port);
        unsigned short b=(unsigned short)f[0];
        static unsigned held[4];              // the game's own "pressed" can last over two reads
        const unsigned pressed=f[0]&~held[port];
        held[port]=f[0];
        unsigned take=0;
        stir(f[0]^f[1]<<3,*(unsigned*)(system+0x244+0x40*port+0x30));
        if(keys_ && port==keyPort) {
            take=A|B|X|Y|Z|R|Start|Dpad;
            if(menu_) memberPad(pressed,ms);
            else {
            if(pressed&R) menuNext(1);
            if(pressed&8) keyY=(keyY+3)&3;
            if(pressed&4) keyY=(keyY+1)&3;
            if(pressed&1) keyX=(keyX+9)%10;
            if(pressed&2) keyX=(keyX+1)%10;
            if(pressed&A) { type(Keys[upper][keyY][keyX]); upper=false; }
            if(pressed&X) type(' ');
            if(pressed&Y) upper=!upper;
            if(pressed&B) { if(inputN) { do --inputN; while(inputN && (input[inputN]&0xc0)==0x80); input[inputN]=0; } else keys_=false; }
            if(pressed&Start) submit(ms);
            if(pressed&Z) keys_=false;
            }
        } else {
            quick::filterPad(port,&b,ms);
            take=f[0]&~b&0xffff;
            if(wasOpen && (pressed&X)) { keys_=true; keyPort=port; keyX=keyY=0; upper=false; take|=X; quick::onCss(false); }
        }
        if(!onCss_) take=0;                   // never a byte of the game's pads once the match is being made or runs: it would be a desync
        any|=take;
        for(unsigned s=0x244;take && s<0x844;s+=0x200) { unsigned* g=(unsigned*)(system+s+0x40*port); for(int i=0;i<6;++i) g[i]&=~take; }
    }
    for(unsigned s=0x844;any && s<0x944;s+=0x40) { unsigned* g=(unsigned*)(system+s); for(int i=0;i<6;++i) g[i]&=~any; }
    Sent result=Sent::Empty;
    quick::tick(ms,&result);
    if(const char* text=why(result)) { quickNotice=text; noticeText=text; noticeUntil=ms+NoticeMs; }
    else if(!quick::tick(ms,nullptr).open) quickNotice=nullptr;
}
void draw() {
    const unsigned ms=clock_;
#ifdef WII_CHAT_DEMO
    struct Cost { unsigned from; Cost() { asm volatile("mftb %0":"=r"(from)); } ~Cost() { unsigned t; asm volatile("mftb %0":"=r"(t)); drawTicks=t-from; } } cost;
#endif
    if(signinDraw()) return;
    if(off || !active() || !(onCss_ || inMatch_)) return;
    cw=MatchHud::chatBegin();
    ax=MatchHud::chatAspect();
    window(ms);
    const quick::View& v=quick::tick(ms,nullptr);
    if(v.open) menu(v,ms);
    if(keys_) keyboard();
}
} }
#endif
