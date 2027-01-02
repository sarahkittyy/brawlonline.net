#pragma once
// Options > Add to Wii Menu: a Brawl Online channel in the Wii's own memory, which starts this app from the SD card or the
// USB drive as Homebrew Channel does. This program carries it (wii/channel). Nothing in it changes with our releases.
// From seiiimy/brawl-online-wii (console/channel_install.h), by Seimy; theirs adds it by itself on the first start.
//
// Adding it is the first thing of a start of its own: the app restarts with `Ask`, and neither the network nor the Wii
// Remote is up until it is done. Seimy's Wii stopped twice in the Wii Remote's code right after it was added.
#include <ogc/es.h>
#include <malloc.h>
#include "ios_access.h"
asm(".pushsection .rodata\n.balign 64\nboChannel:\n.incbin \"../channel/channel.wad\"\nboChannelEnd:\n.popsection");
extern "C" const Byte boChannel[],boChannelEnd[];
namespace wiichannel {
static constexpr u64 Title=0x00010001424F5749ULL;   // 00010001-BOWI
static constexpr const char *Ask="-add-channel";    // argv[1] of that start
// The restart should keep the hardware access that Homebrew Channel gave the app. When it did not, this file has the
// next start from Homebrew Channel add the channel.
static constexpr const char *later="channel.add";
static char said[80];                               // for the home screen after that start
static bool offered=false;                          // the Wii has no channel, or one before ours
struct Layout { const Byte *cert,*ticket,*title,*data; unsigned certSize,ticketSize,titleSize; };
static unsigned align64(unsigned n) { return (n+63)&~63u; }
static unsigned half(const Byte *p) { return p[0]<<8|p[1]; }
static Layout layout() {                            // its sizes: tools/wii/test_channel.py
    const Byte *w=boChannel;
    Layout l{};
    l.certSize=wire::load(w+8); l.ticketSize=wire::load(w+16); l.titleSize=wire::load(w+20);
    l.cert=w+64;
    l.ticket=l.cert+align64(l.certSize);
    l.title=l.ticket+align64(l.ticketSize);
    l.data=l.title+align64(l.titleSize);
    return l;
}
// A title's version on the Wii, or -1.
static int installed(u64 id=Title) {
    u32 size=0;
    if(ES_GetStoredTMDSize(id,&size)<0 || size<0x1e4 || size>0x4000) return -1;
    Byte *title=(Byte*)memalign(32,align64(size));
    if(!title) return -1;
    const int version=ES_GetStoredTMD(id,(signed_blob*)title,size)>=0?int(half(title+0x1dc)):-1;
    free(title);
    return version;
}
static void look() { offered=installed()<int(half(layout().title+0x1dc)); }
static Byte *copy(const Byte *from,unsigned size) {
    Byte *to=(Byte*)memalign(32,align64(size));
    if(to) memcpy(to,from,size);
    return to;
}
static const char *step="";
static int contents(const Layout& l,Byte *chunk) {
    const Byte *at=l.data;
    for(unsigned i=0;i<half(l.title+0x1de);++i) {
        const Byte *record=l.title+0x1e4+36*i;
        const unsigned size=(wire::load(record+12)+15)&~15u;
        step="content";
        const int fd=ES_AddContentStart(Title,wire::load(record));
        if(fd<0) return fd;
        for(unsigned done=0;done<size;done+=0x8000) {
            const unsigned n=size-done<0x8000?size-done:0x8000;
            memcpy(chunk,at+done,n);
            const int rc=ES_AddContentData(fd,chunk,n);
            if(rc<0) return rc;
        }
        step="content check";
        const int rc=ES_AddContentFinish(fd);
        if(rc<0) return rc;
        at+=align64(size);
    }
    return 0;
}
static int add(const Layout& l) {
    Byte *cert=copy(l.cert,l.certSize),*ticket=copy(l.ticket,l.ticketSize),*title=copy(l.title,l.titleSize);
    Byte *chunk=(Byte*)memalign(32,0x8000);
    int rc=-1;
    step="memory";
    if(cert && ticket && title && chunk) {
        step="ticket";
        rc=ES_AddTicket((signed_blob*)ticket,l.ticketSize,(signed_blob*)cert,l.certSize,nullptr,0);
        if(rc>=0) {
            step="title";
            rc=ES_AddTitleStart((signed_blob*)title,l.titleSize,(signed_blob*)cert,l.certSize,nullptr,0);
            if(rc>=0) {
                rc=contents(l,chunk);
                if(rc>=0) { step="finish"; rc=ES_AddTitleFinish(); }
                if(rc<0) ES_AddTitleCancel();       // the Wii keeps what it had
            }
        }
    }
    free(cert); free(ticket); free(title); free(chunk);
    return rc;
}
// Options > Add to Wii Menu. True: yes.
static bool confirm() {
    ui::pageFn=[]() {
        ui::centre(120,"Add to Wii Menu",250,true);
        ui::centre(200,"Adds a Brawl Online channel to the Wii Menu.",240);
        ui::centre(232,"It is saved in the Wii's own memory and starts this app.",210);
        ui::centre(264,"Keep the SD card or USB drive in. The app restarts.",210);
    };
    ui::controls="A   Add       B   Cancel";
    ui::draw("",true);
    bool yes=false;
    for(;;) {
        ui::refreshBadge();
        VIDEO_WaitVSync();
        WPAD_ScanPads(); PAD_ScanPads();
        const unsigned w=WPAD_ButtonsDown(0),p=PAD_ButtonsDown(0);
        if((w&(WPAD_BUTTON_B|WPAD_BUTTON_HOME)) || (p&(PAD_BUTTON_B|PAD_BUTTON_START))) break;
        if((w&WPAD_BUTTON_A) || (p&PAD_BUTTON_A)) { yes=true; break; }
    }
    ui::pageFn=nullptr;
    ui::controls=nullptr;
    return yes;
}
// In the app's folder, before the network and the Wii Remote. `asked`: this start is for it.
static void run(bool asked) {
    const bool waiting=!access(later,F_OK);
    if(!asked && !waiting) return;
    if(!iosAccess()) {
        const bool kept=waiting || writeExact(later,(const Byte*)"ADD1",4);
        snprintf(said,sizeof said,"%s",kept?"Exit and open Brawl Online again to add it to the Wii Menu.":"Could not save. Check the SD card.");
        return;
    }
    // Gone first: a start that stops in the middle is not tried again by itself.
    if(waiting && remove(later)) return;
    const Layout l=layout();
    // The Wii Menu returns to itself instead of starting a channel whose IOS (58, from 4.3 on) the Wii doesn't have.
    u32 views=0;
    if(ES_GetNumTicketViews(0x0000000100000000ULL|wire::load(l.title+0x188),&views)<0 || !views) {
        snprintf(said,sizeof said,"The Wii Menu needs to be version 4.3 for the channel.");
        return;
    }
    ui::draw("Adding Brawl Online to the Wii Menu...");
    const int before=installed(),patched=iosAllowHomebrewTitles(),rc=add(l),now=installed();
    const bool ok=rc>=0 && now==int(half(l.title+0x1dc));
    if(ok) snprintf(said,sizeof said,"Brawl Online is on the Wii Menu.");
    else snprintf(said,sizeof said,"Could not add it to the Wii Menu (%s %d).",step,rc);
    // For a problem report.
    if(FILE *f=fopen("channel.txt","w")) {
        fprintf(f,"app %u, channel %d -> %d, %s %d, IOS %d, patched %d\n",Build,before,now,ok?"done":step,rc,int(IOS_GetVersion()),patched);
        fclose(f);
    }
}
}
