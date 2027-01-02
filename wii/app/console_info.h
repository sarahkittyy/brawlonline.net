#pragma once
#include <ogc/si.h>
#include "usb_ports.h"
// What a problem report says of the console itself (card.txt): its system, its IOSes, its USB ports, its controllers.
// Everything here is read, nothing is changed, and nothing says whose Wii it is (no serial number, name or address).
namespace consoleinfo {
static void ports(char* out,unsigned size) {
    if(start::ahbValue()!=~0u) snprintf(out,size,"no hardware access");
    else usbports::say([](u32 at) { return *(volatile u32*)(0xCD040000+at); },out,size);
}
static u8* titleOf(u64 id,u32& size) {
    size=0;
    if(ES_GetStoredTMDSize(id,&size)<0 || size<0x1e4 || size>0x4000) return nullptr;
    u8* const t=(u8*)memalign(32,(size+63)&~63u);
    if(t && ES_GetStoredTMD(id,(signed_blob*)t,size)>=0) return t;
    free(t);
    return nullptr;
}
// How many files two titles have in common, by their hashes.
static unsigned shared(const u8* a,u32 as,const u8* b,u32 bs) {
    unsigned n=0;
    for(u32 i=0x1e4;i+36<=as;i+=36) for(u32 j=0x1e4;j+36<=bs;j+=36) if(!memcmp(a+i+16,b+j+16,20)) { ++n; break; }
    return n;
}
// Every IOS. A cIOS (slots 200 to 255) is an IOS of Nintendo's with some files changed or added: "249 v21010, 24 files, 19
// of them IOS 56's" tells its base, which the loader wants to know and a version doesn't tell. `say`: one line of the report.
template<class Say> static void ioses(Say say) {
    static u8* title[256]; static u32 size[256];
    char line[280];
    unsigned n=0;
    line[0]=0;
    for(unsigned i=3;i<256;++i) {
        title[i]=titleOf(0x0000000100000000ULL|i,size[i]);
        if(!title[i] || i>=200) continue;
        n+=snprintf(line+n,sizeof line-n,"%s%u v%u",n?", ":"",i,title[i][0x1dc]<<8|title[i][0x1dd]);
        if(n>sizeof line-20) { say("IOS",line); n=0; line[0]=0; }
    }
    if(n) say("IOS",line);
    bool any=false;
    for(unsigned i=200;i<256;++i) if(title[i]) {
        unsigned base=0,most=0;
        for(unsigned k=3;k<200;++k) if(title[k]) {
            const unsigned m=shared(title[i],size[i],title[k],size[k]);
            if(m>most || (m && m==most && k>=56 && k<=58)) { most=m; base=k; }
        }
        const u8* const t=title[i];
        const unsigned version=t[0x1dc]<<8|t[0x1dd],files=(size[i]-0x1e4)/36;
        int k=snprintf(line,sizeof line,"%u v%u%s, %u files",i,version,version==unsigned(usbios::Empty)?" (empty)":"",files);
        if(most) k+=snprintf(line+k,sizeof line-k,", %u of them IOS %u's",most,base);
        // Its first file says what made it: the start of that file's hash tells d2x's builds apart.
        if(files) snprintf(line+k,sizeof line-k,", first %02x%02x%02x%02x",t[0x1f4],t[0x1f5],t[0x1f6],t[0x1f7]);
        say("cIOS",line);
        any=true;
    }
    if(!any) say("cIOS","none");
    for(auto& t:title) { free(t); t=nullptr; }
}
static void system(char* out,unsigned size) {
    const char* const regions[]={"Japan","US","Europe","?","Korea","China"};
    const int region=CONF_GetRegion();
    u32 boot2=0;
    if(ES_GetBoot2Version(&boot2)<0) boot2=0;
    snprintf(out,size,"Wii Menu v%d, region %s, boot2 v%lu, Hollywood %lx, hardware access %s",wiichannel::installed(0x0000000100000002ULL),
        region>=0 && region<=5?regions[region]:"?",(unsigned long)boot2,(unsigned long)SYS_GetHollywoodRevision(),
        start::ahbValue()==~0u?"yes":"no");
    // The Homebrew Channel's names over the years, and ours.
    const struct { u64 id; const char* name; } channels[]={{0x000100014C554C5AULL,"Homebrew Channel"},{0x000100014F484243ULL,"Open Homebrew Channel"},
        {0x00010001AF1BF516ULL,"Homebrew Channel (1.0.7)"},{wiichannel::Title,"Brawl Online channel"}};
    for(const auto& c:channels) {
        const int v=wiichannel::installed(c.id);
        const unsigned n=strlen(out);
        if(v>=0 && n<size) snprintf(out+n,size-n,", %s v%d",c.name,v);
    }
}
static void picture(char* out,unsigned size) {
    const int video=CONF_GetVideo();
    snprintf(out,size,"%s, %s cable, 480p %s, 60 Hz on PAL %s, %s, language %d",video==CONF_VIDEO_PAL?"PAL":video==CONF_VIDEO_MPAL?"MPAL":"NTSC",
        VIDEO_HaveComponentCable()?"component":"composite",CONF_GetProgressiveScan()>0?"on":"off",CONF_GetEuRGB60()>0?"on":"off",
        CONF_GetAspectRatio()==CONF_ASPECT_16_9?"16:9":"4:3",int(CONF_GetLanguage()));
}
// "GameCube 09000000 - - -" (what each port answers), the Wii Remotes that are on with what is plugged into them, the adapter.
static void controllers(char* out,unsigned size) {
    unsigned n=snprintf(out,size,"GameCube ports");
    for(int i=0;i<4 && n<size;++i) {
        const u32 type=SI_GetType(i);
        n+=type&0xff?snprintf(out+n,size-n," -"):snprintf(out+n,size-n," %08lx",(unsigned long)type);
    }
    const char* const extra[]={"alone","Nunchuk","Classic","Guitar","Balance Board","MotionPlus"};
    for(int i=0;i<4 && n<size;++i) {
        u32 type=0;
        if(WPAD_Probe(i,&type)==WPAD_ERR_NONE) n+=snprintf(out+n,size-n,", Wii Remote %d %s",i+1,type<6?extra[type]:"other");
    }
    if(n<size) snprintf(out+n,size-n,", USB adapter %s",bo_gca_open()?"yes":"no");
}
}
