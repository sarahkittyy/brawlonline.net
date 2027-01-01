#pragma once
// tools/wii/ui_art.py: the logo (96x96 RGBA), then the letters 32-126 at 15 px and at 21 px, then the bug icon.
asm(".pushsection .rodata\n.balign 32\nboUi:\n.incbin \"../art/ui.bin\"\n.popsection");
extern "C" const unsigned char boUi[];
#include "navigation.h"
namespace ui {
static unsigned int* target;
static int stride,height;
// Four 64-step ramps keep the indexed frame at 300 KiB. Each ramp blends a
// surface color toward white: brawlonline.net's near-black, and its green (Mint)
// for what is selected. signin.h's QR code needs Paper dark and Paper+63 white.
enum Surface { Paper=0, Page=64, Panel=128, Mint=192 };
static unsigned char gray[480][640];
struct Yuv { unsigned char y,u,v; };
static Yuv color(int r,int g,int b) {
    return {static_cast<unsigned char>(16+((66*r+129*g+25*b+128)>>8)),
            static_cast<unsigned char>(128+((-38*r-74*g+112*b+128)>>8)),
            static_cast<unsigned char>(128+((112*r-94*g-18*b+128)>>8))};
}
static Yuv palette[61][256];
// The connection badge's own light: amber while connecting, red offline. Online it is Mint, as it is.
static Yuv lamp[2][64];
static int badgeState=online::Connecting;
enum : int { BadgeX=440, BadgeY=20, BadgeW=160, BadgeH=32 };
static void initPalette() {
    static bool ready=false;
    if(ready) return;
    for(int band=0;band<=60;++band) {
        // Only the page changes from top to bottom: a button is the same color anywhere.
        const int bases[][3]={{6,6,8},{12+band/12,12+band/7,16+band/12},{37,38,46},{27,122,42}};
        const int edge[]={150,232,128};   // Mint+24, the light green of outlines
        for(int i=0;i<256;++i) {
            int rgb[3];
            for(int c=0;c<3;++c) {
                const int start=bases[i/64][c],step=i%64;
                if(i<Mint) rgb[c]=start+(250-start)*step/63;
                else if(step<24) rgb[c]=start+(edge[c]-start)*step/24;
                else rgb[c]=edge[c]+(250-edge[c])*(step-24)/39;
            }
            palette[band][i]=color(rgb[0],rgb[1],rgb[2]);
        }
    }
    const int lights[2][2][3]={{{120,78,10},{255,190,70}},{{130,24,28},{255,96,92}}};
    for(int s=0;s<2;++s) for(int i=0;i<64;++i) {
        int rgb[3];
        for(int c=0;c<3;++c) {
            const int from=lights[s][0][c],to=lights[s][1][c];
            rgb[c]=i<24?from+(to-from)*i/24:to+(250-to)*(i-24)/39;
        }
        lamp[s][i]=color(rgb[0],rgb[1],rgb[2]);
    }
    ready=true;
}
static Yuv sample(int x,int y) {
    const int shade=gray[y][x];
    if(shade>=Mint && badgeState!=online::Online && x>=BadgeX && x<BadgeX+BadgeW && y>=BadgeY && y<BadgeY+BadgeH)
        return lamp[badgeState==online::Offline][shade-Mint];
    Yuv pixel=palette[y>=420?60:y/7][shade];
    if(x>=40 && x<88 && y>=28 && y<76) {
        const auto* p=boUi+((y-28)*192+(x-40)*2)*4;
        auto logo=color(p[0],p[1],p[2]);
        pixel.y+=(int(logo.y)-pixel.y)*p[3]/255;
        pixel.u+=(int(logo.u)-pixel.u)*p[3]/255;
        pixel.v+=(int(logo.v)-pixel.v)*p[3]/255;
    }
    return pixel;
}
static char sources[96],pc[100],game[100],startInfo[100];
static bool restart=false,refresh=false,usbAutoMiss=false;
static bool verified=false,homebrewWarning=false;
static bool lessLag=true,saveReplays=true,showPing=true,details=false,allowDetails=false;
static const char *boot="Launcher / loader";
static const char *sdInfo="",*usbInfo="",*loader="",*autoInfo="";
static Navigation nav;
static bool choosing=false;
static int sourceRow=0;
static const char *imageChoice="Auto",*packChoice="Auto";
static int percent=-1;
static const char* download=nullptr;
static bool installing=false;
static unsigned receivedBytes,totalBytes;
static char report[96],linked[72];
static const char* savedMethod="Load Method: Unknown";
static const char* guardHint=nullptr;
static const char *controls=nullptr,*context=nullptr,*waiting=nullptr;
static void (*pageFn)()=nullptr;
static unsigned char custom[190][751];
static bool themed=false;
static const unsigned char* font(char c,bool big) {
    int i=c-32+(big?95:0);
    return themed?custom[i]:boUi+96*96*4+i*751;
}
static void box(int x,int y,int w,int h,int color) {
    for(int j=y;j<y+h && j<480;j++) memset(gray[j]+x,color,w);
}
static int widthOf(const char* text,bool big) {
    int width=0;
    for(;*text;++text) if(*text>=32 && *text<=126) width+=font(*text,big)[0];
    return width;
}
static void line(int x,int y,const char* s,int fg=233,bool big=false,int right=615) {
    // Keep all actions inside the safe area, including wide custom fonts.
    if(big && widthOf(s,true)>right-x) big=false;
    int width=widthOf(s,big);
    if(width<=0 || x>=right) return;
    int fit=width>right-x?right-x:width;
    int start=x,advance=0;
    for(;*s && x<right;s++) {
        if(*s<32 || *s>126) continue;
        const auto* g=font(*s,big);
        int columns=fit==width?25:(25*fit+width-1)/width;
        for(int j=0;j<30 && y+j<480;j++) for(int i=0;i<columns && x+i<right;i++) {
            int src=fit==width?i:i*width/fit;
            int alpha=g[1+j*25+src];
            if(!alpha) continue;
            auto& p=gray[y+j][x+i];
            int ink=(p&192)+fg/4;
            p=p+(ink-p)*alpha/255;
        }
        advance+=g[0];
        x=start+(advance*fit)/width;
    }
}
static void rounded(int x,int y,int w,int h,int color) {
    const int corner[]={7,5,3,2,2,1,1,0};
    for(int j=0;j<h;j++) {
        int d=j<h-1-j?j:h-1-j;
        int pad=d<8?corner[d]:0;
        if(w>pad*2) box(x+pad,y+j,w-2*pad,1,color);
    }
}
// The launcher's bug icon, 24x24.
static void bugIcon(int x,int y,int fg) {
    const unsigned char* alpha=boUi+96*96*4+190*751;
    for(int j=0;j<24;++j) for(int i=0;i<24;++i,++alpha) {
        auto& p=gray[y+j][x+i];
        p=p+((p&192)+fg/4-p)**alpha/255;
    }
}
static void centre(int y,const char *s,int fg=240,bool big=false) {
    if(big && widthOf(s,true)>550) big=false;
    int x=(640-widthOf(s,big))/2;
    line(x<45?45:x,y,s,fg,big,595);
}
static void row(int y,const char *title,const char *hint,bool focus,bool compact=false) {
    int h=compact?40:50;
    rounded(40,y,560,h,focus?Mint+25:Panel+1);
    if(focus) rounded(42,y+2,556,h-4,Mint);
    if(compact) {
        line(58,y+9,title,250,false,250);
        line(257,y+9,hint,focus?242:190,false,576);
    } else {
        line(58,y+1,title,252,true,570);
        line(58,y+26,hint,focus?236:185,false,576);
    }
    if(focus) line(578,y+(h-21)/2,">",252,false,596);
}
// YUYV 4:2:2 shares U and V across two adjacent pixels. Use both
// colors for the pair so high-contrast glyphs do not get colored edges.
static void present(int top=0,int bottom=480) {
    if(!target || stride<=0 || height<=0 || (stride&1)) return;
    const int first=top*height/480,last=(bottom*height+479)/480;
    for(int y=first;y<last;y++) {
        int sy=y*480/height;
        for(int x=0;x<stride;x+=2) {
            auto a=sample(x*640/stride,sy),b=sample((x+1)*640/stride,sy);
            unsigned u=(a.u+b.u+1)/2,v=(a.v+b.v+1)/2;
            target[(y*stride+x)/2]=(unsigned(a.y)<<24)|(u<<16)|(unsigned(b.y)<<8)|v;
        }
    }
    DCFlushRange(target+first*stride/2,(last-first)*stride*2);
}
// Top right on every screen: whether this Wii is connected, as connection.h last found it.
static void badge() {
    badgeState=online::state;
    const char* text=badgeState==online::Online?"Online":badgeState==online::Offline?"Offline":"Connecting";
    box(BadgeX,BadgeY,BadgeW,BadgeH,Page);
    const int w=widthOf(text,false)+48,x=BadgeX+BadgeW-w;
    rounded(x,BadgeY,w,BadgeH,Mint+20);
    rounded(x+2,BadgeY+2,w-4,BadgeH-4,Mint);
    const int dot[]={4,2,1,1,0,0,0,0,1,1,2,4};
    for(int j=0;j<12;++j) box(x+14+dot[j],BadgeY+10+j,12-2*dot[j],1,Mint+24);
    line(x+34,BadgeY+3,text,252,false,BadgeX+BadgeW);
}
// For the loops that wait for a button: the badge alone, when the connection came or went.
static void refreshBadge() {
    if(badgeState==online::state) return;
    badge();
    present(BadgeY,BadgeY+BadgeH);
}
// Started from Homebrew Channel, which leaves a way back to itself; libogc takes the Wii Menu without it.
static bool homebrewChannel() { const volatile u32 *at=(volatile u32*)0x80001804; return at[0]==0x53545542 && at[1]==0x48415858; }
static void show(const char* action,bool done=false) {
    initPalette();
    memset(gray,Page,sizeof gray);
    char version[40];
#if defined(BO_PREVIEW)
    snprintf(version,sizeof version,"Wii Preview 2");
#elif defined(START_TEST)
    snprintf(version,sizeof version,"v%u LAB",Build);
#else
    snprintf(version,sizeof version,"v%u",Build);
#endif
    line(102,20,"Brawl Online",252,true,425);
    line(103,52,"Project+   /   Wii",197,false,410);
    int vx=600-widthOf(version,false);
    line(vx<428?428:vx,54,version,197,false,600);
    badge();
    box(40,88,560,2,Mint+16);
    const char *footer=waiting?waiting:"Please wait. Keep storage connected.";
    if(percent>=0) {
        bool complete=percent==100;
        centre(113,download?download:"Menu files",245,true);
        char pct[12],size[64];
        snprintf(pct,sizeof pct,"%d%%",percent);
        if(download) snprintf(size,sizeof size,"%u / %u KiB",
            receivedBytes==totalBytes?(totalBytes+1023)/1024:receivedBytes/1024,(totalBytes+1023)/1024);
        int width=widthOf(pct,true);
        int left=320-width;
        line(left,157,pct,252,true,580);
        for(int j=29;j>=0;j--) {
            unsigned char tmp[130];
            int n=width+20;
            memcpy(tmp,gray[157+j]+left,n);
            for(int i=0;i<n;i++) {
                int x=left+i*2,y=157+j*2;
                gray[y][x]=gray[y][x+1]=gray[y+1][x]=gray[y+1][x+1]=tmp[i];
            }
        }
        rounded(84,229,472,20,Panel+6);
        int fill=472*percent/100;
        if(fill) rounded(84,229,fill,20,Mint+14);
        centre(262,download?size:game);
        centre(315,installing?"Installing verified Brawl Online for Wii...":complete?"Verifying download...":"Downloading...",244,true);
        if(!installing) centre(357,"Files are checked before installation.",192);
    } else if(pageFn) {
        pageFn();   // a page of its own (signin.h): its footer in `controls`
        if(controls) footer=controls;
    } else if(!done) {
        centre(207,action,250,true);
    } else if(choosing) {
        centre(111,"Sources",250,true);
        auto choice=[](int y,const char *label,const char *value,bool focus) {
            rounded(56,y,528,58,focus?Mint:Panel);
            line(78,y+14,label,250,true,337);
            line(358,y+14,"<",focus?250:170,true);
            line(396,y+14,value,250,true,522);
            line(540,y+14,">",focus?250:170,true);
        };
        choice(162,"Brawl image",imageChoice,sourceRow==0);
        choice(232,"Project+ files",packChoice,sourceRow==1);
        centre(316,action,240);
        centre(363,sources,196);
        footer="Up/Down  Row    Left/Right  Change    A Save    B Back";
    } else if(nav.visible && !nav.advanced) {
        const bool ready=nav.enabled[Play];
        const bool focus=nav.focus==Play && ready;
        rounded(52,119,536,98,focus?Mint+26:Panel+8);
        rounded(54,121,532,94,focus?Mint:Panel);
        centre(134,ready && !linked[0]?"Play offline":"Play",ready?252:156,true);
        centre(175,ready?(linked[0]?linked:nav.enabled[SignIn]?"Sign in to play online":"Multiplayer needs a linked PC account"):action,236);
        // Not signed in: Sign in first (signin.h), above Options.
        const bool signRow=nav.enabled[SignIn];
        const int step=signRow?44:48;
        int y=signRow?223:229;
        if(signRow) { row(y,"Sign in","On this Wii, a phone or a PC",nav.focus==SignIn,true); y+=step; }
        row(y,"Options","Game info, updates and more",nav.focus==More,true); y+=step;
        if(nav.enabled[Bug]) {
            row(y,"Report a problem","Tell us about a bug",nav.focus==Bug,true);
            bugIcon(201,y+8,nav.focus==Bug?252:214);
        }
        const int note=signRow?400:382;
        if(ready && !linked[0] && !report[0] && signRow) {
            centre(note,"Use this Wii, your phone or a PC.",228);
        } else if(ready && !linked[0] && !report[0]) {
            centre(371,"Sign in to Brawl Online on PC first.",248);
            centre(398,"In the launcher: Wii, then Make SD card.",228);
        } else if(report[0]) centre(note,report,240);
        else if(homebrewWarning) centre(note,"Check free space for the Homebrew label.",232);
        else if(!ready && game[0]) centre(note,game,205);
        else if(ready && startInfo[0]) centre(note,startInfo,205);
        else if(pc[0]) centre(note,pc,205);
        footer="Up / Down   Move       A   Select       HOME / START   Exit";
    } else if(nav.visible) {
        const char *const titles[]={"Game info","Updates","SD test","USB Play","Sources",lessLag?"Less input lag: On":"Less input lag: Off",saveReplays?"Save replays: On":"Save replays: Off",
            showPing?"Show ping: On":"Show ping: Off","Add to Wii Menu","Report a problem","Account","Exit"};
        static_assert(sizeof titles/sizeof *titles==PageCount-Summary,"one title per option");
        int shownRows=0;
        for(int i=Summary;i<PageCount;++i) shownRows+=nav.enabled[i];
        centre(shownRows>9?92:98,"Options",248,true);
        int y=shownRows>9?126:134;
        const int step=shownRows>9?27:shownRows>7?29:shownRows>6?32:shownRows>5?36:39;   // ten leave room for the hint
        for(int i=Summary;i<PageCount;++i) if(nav.enabled[i]) {
            bool focus=nav.focus==i;
            rounded(58,y,524,step-4,focus?Mint:Panel);
            line(80,y+(step-34)/2+3,titles[i-Summary],focus?252:214,false,530);
            if(focus) line(544,y+(step-34)/2+3,">",252);
            y+=step;
        }
        const char *hint=nav.focus==Summary?"View drives and launcher details":
            nav.focus==Retry?"Check for updates":
            nav.focus==Sources?savedMethod:
            nav.focus==LessLag?"Project+ on SD only. Turn it off if the picture misbehaves.":
            nav.focus==SaveReplays?"Online games go to Brawl Online Replays on the SD card":
            nav.focus==ShowPing?"At the top left during an online match":
            nav.focus==Channel?"Start Brawl Online without opening Homebrew Channel":
            nav.focus==Report?"Tell us about a bug. Your logs are sent with it.":
            nav.focus==Account?(linked[0]?"Sign out of Brawl Online on this Wii":"Sign in to Brawl Online on this Wii"):
            nav.focus==Exit?(homebrewChannel()?"Return to Homebrew Channel":"Return to the Wii Menu"):"Review test setup";
        if(y<=396) centre(y<=366?375:y<=395?402:405,report[0]?report:hint,222);
        footer="Up / Down   Move       A   Select       B   Back";
    } else if(details) {
        centre(101,savedMethod,242,true);
        row(138,"SD",sdInfo,false);
        row(194,"USB",usbInfo,false);
        row(250,boot,loader,false);
        centre(318,action,250);
        centre(350,guardHint?guardHint:"Local files only. Game launch untested.",202);
        centre(377,sources,196);
        centre(405,"Brawl Online by sarahkittyy    /    Wii port by Hero88go and Seimy",188);
        footer="Up/Down USB apps     B Back";
    } else {
        centre(111,restart?"Update installed":context?context:"Brawl Online for Wii",245,true);
        row(162,"Updates",pc[0]?pc:"Not checked",false);
        row(218,"Game files",game[0]?game:"Not checked",false);
        rounded(40,294,560,52,Mint);
        centre(309,action,252);
        centre(362,report[0]?report:guardHint?guardHint:"",212);
        footer=controls?controls:"HOME / START   Exit";
    }
    box(0,434,640,46,Paper);
    box(0,434,640,1,Mint+5);
    centre(441,footer,227);
    present();
}
static volatile bool muted=false;                // the opening has the screen (main.cpp)
static void draw(const char* action,bool done=false) {
    if(!muted) show(action,done);
}
// Limit redraws on slower consoles. Count bytes received, including the envelope.
static void progress(unsigned received,unsigned total,unsigned &last,const char *item="Brawl Online for Wii") {
    if(!total || received>total) return;
    unsigned value=unsigned(100ull*received/total);
    if(received && value<100 && value<last+5) return;
    last=value;
    percent=int(value);
    download=item;
    receivedBytes=received;
    totalBytes=total;
    draw("Downloading...");
    download=nullptr;
    percent=-1;
}
static inline void installScreen() {
    installing=true;
    percent=100;
    download="Brawl Online for Wii";
    draw("Installing...");
    download=nullptr;
    percent=-1;
    installing=false;
}
static void note(bool isGame,const char* text) {
    snprintf(isGame?game:pc,100,"%s",text);
}
}
