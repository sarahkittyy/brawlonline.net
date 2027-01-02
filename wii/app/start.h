#pragma once
// Start Brawl Online: run Project+'s own loader.dol directly, with the arguments the
// Project+ launcher (Brawl Mod Loader) gives it on Play, so no second launcher or menu runs:
//   argv[0]   <device>:/apps/project+/boot.dol   (the launcher's own path; loader.dol sits beside it)
//   game      RSBE01 (or the region of the GCT) to boot from USB, or -sdmode=1 for the disc
//   codes     -codespath=<the codespath argument from apps/project+/meta.xml>
// then the Homebrew Channel app booter, after an IOS reload (the launcher's order, see BootHomebrew).
#include <initializer_list>
#include <ogc/machine/processor.h>
#include <sdcard/wiisd_io.h>
#include "app_booter.h"
#include "usb_handoff.h"
#include "ios_access.h"
#ifndef NO_HANDOFF_TEST
#define NO_HANDOFF_TEST 0
#endif
extern "C" void __exception_closeall(void) __attribute__((weak));
namespace start {
struct Plan {
    const char *issue="Not checked";
    bool imageSD=false;
    char gct[160]={},pac[160]={};
    char argv0[48]={},game[16]={},codes[128]={},loader[48]={},where[24]={};
};
static Plan plan;
// Project+'s loader says nothing when it gives up: the screen stays black. After a start that the game never came out of,
// the next one has it write down what it does (report.h, which sends it).
static bool log=false;
static constexpr const char *loaderLog="sd:/debug.txt";   // its own name for it
static constexpr const char *played="play.txt";           // in the app's folder: the last Play, until the next start
static bool traceUsb(const Plan& p) {
#if defined(USB_TRACE_LAB)
    return !p.imageSD && !strcmp(p.game,"RSBE01") && !strcmp(p.codes,"-codespath=usb:/Project+");
#else
    (void)p;
    return false;
#endif
}
// Only for the pinned USB DOL. Its logger otherwise opens sd:/debug.txt.
// Equal-length strings keep the data section and all references intact.
static bool routeUsbLog(unsigned char *dol,size_t length) {
    constexpr unsigned offset=0x1fbd70;
    static const char from[]="sd:/debug.txt",to[]="usb1:/A38.log";
    static_assert(sizeof from==sizeof to,"log path size");
    if(length<offset+sizeof from || memcmp(dol+offset,from,sizeof from)) return false;
    memcpy(dol+offset,to,sizeof to);
    return true;
}
// Project+'s loader opens /dev/usb/hid as its USB library starts, never uses it, and with a disc leaves it open, with
// a request out, when it starts Brawl. IOS then refuses the game's own (a Wii U's GameCube adapter, wii/gcadapter.cpp),
// and an answer to the old request would go to memory that is the game's by now. A name IOS does not have: the
// library goes on without it, as on an IOS that has none. USB drives are on /dev/usb/ven and /dev/usb2.
static bool leaveControllers(unsigned char *dol,size_t length) {
    constexpr unsigned offset=0x80d12180u-0x80cc4100u+0x1c4200u;
    static const char name[]="/dev/usb/hid";
    if(length<offset+sizeof name || memcmp(dol+offset,name,sizeof name)) return false;
    dol[offset+sizeof name-2]='-';
    return true;
}
// The same for every other USB device (/dev/usb/ven): the loader asks IOS to tell it when one comes or goes, and leaves
// that request out too. Unplugging a USB Ethernet adapter in the game answered it: IOS wrote its list into the game's
// memory, and Brawl's IPC handler jumped to whatever the request's callback had become. A start with nothing on USB
// needs no USB devices, so there the loader doesn't ask. A start from USB does: wii/ipc_guard.cpp in the game covers it.
static bool needsUsb(const Plan& p) {
    return strncasecmp(p.codes,"-codespath=sd:",14) || (!p.imageSD && strcmp(p.game,"-sdmode=1"));
}
static bool leaveUsbDevices(unsigned char *dol,size_t length) {
    constexpr unsigned offset=0x80c87d04u-0x80b00000u+0x100u;
    static const unsigned char ask[]={0x38,0x80,0x00,0x01,0x4b,0xff,0x97,0x9d},nop[]={0x60,0x00,0x00,0x00};
    if(length<offset+4 || memcmp(dol+offset-4,ask,sizeof ask)) return false;   // li r4,1; bl IOS_IoctlAsync
    memcpy(dol+offset,nop,sizeof nop);
    return true;
}
static bool reloadOk(int before,int result,int after) {
    return before>0 && before<=255 && result>=0 && after==before;
}
// Use the existing SD launcher's order. Disc launches have no title ID.
static const char* argument(const Plan& p,unsigned n) {
    if(!n) return p.argv0;
    if(p.imageSD) return n==1?p.codes:n==2?"-sdmode=1":n==3?p.game:n==4 && log?"-debug=1":nullptr;
    if(n==1) return p.game;
    if(n==2) return p.codes;
    if(!traceUsb(p)) return n==3 && log?"-debug=1":nullptr;
    // Ask the downstream loader to switch before the first mount.
    return n==3?"-bootios=249":n==4?"-debug=1":nullptr;
}
// Seimy's integrated USB-only loader (loader_usb.dol from usb-only/scripts/patch_loader.py).
static const Byte usbLoaderSha[]={0x3f,0x14,0xeb,0x50,0x7e,0x0b,0x23,0x65,0x47,0xa4,0xd2,0x61,0xce,0x63,0x3c,0x7d,
    0x61,0xac,0x35,0x8b,0xec,0x48,0x6c,0x5b,0x4c,0x20,0x3d,0x37,0x16,0xfa,0x3c,0xc4};
// The app makes that loader itself (usb_only.h), unless there is Project+ on an SD card too or the SD card was picked.
static constexpr const char *noUsbSetup="Project+ on USB is not set up. See Options > Sources.";
// A card with this app alone: without Project+, or with it in a folder of its own ("Project+ Wii SD").
static constexpr const char *noPack="Copy apps and Project+ to the SD card.";
static constexpr const char *noBrawl="Put in your Brawl disc or USB drive.";
// Picked in Sources, and its Brawl has parts missing (main.cpp says so when there is none at all).
static constexpr const char *badSd="Brawl on the SD card is incomplete. Copy it again.";
static constexpr const char *badUsb="Brawl on the USB drive is incomplete. Copy it again.";
// This app mounts the physical SD as "sd:" (or "card:" when USB holds the app), and the
// physical USB as "usb:" (or "sd:" on a USB-only setup).
static const char *mountFor(bool usb,bool usbAsSd,bool cardMoved) {
    if(usb) return usbAsSd?"sd":"usb";
    if(usbAsSd) return cardMoved?"card":nullptr;
    return "sd";
}
static bool isDir(const char *path) {
    struct stat st;
    return stat(path,&st)==0 && S_ISDIR(st.st_mode);
}
static bool isFile(const char *path) {
    struct stat st;
    return stat(path,&st)==0 && S_ISREG(st.st_mode) && st.st_size>256;
}
// Probe the selected volume before IOS changes. A directory entry alone does
// not guarantee readable data. This is not an integrity or post-reload check.
static bool readablePlayFile(const char *path) {
    FILE *f=fopen(path,"rb");
    if(!f) return false;
    bool ok=fgetc(f)!=EOF && !ferror(f);
    fclose(f);
    return ok;
}
static const char *readIssue(const char *loader,const char *gct,const char *pac) {
    if(!readablePlayFile(loader)) return "Cannot read Project+ loader.dol.";
    if(!readablePlayFile(gct)) return "Cannot read the Project+ GCT.";
    if(!readablePlayFile(pac)) return "Cannot read Project+ common2.pac.";
    return nullptr;
}
// The codespath argument as HBC would pass it from meta.xml, or the stock default.
static void codesPath(const char *mount,bool usb,char *out,size_t n) {
    snprintf(out,n,"%s:/Project+",usb?"usb":"sd");
    char path[64];
    snprintf(path,sizeof path,"%s:/apps/project+/meta.xml",mount);
    static char xml[4097];
    FILE *f=fopen(path,"rb");
    if(!f) return;
    size_t len=fread(xml,1,sizeof xml-1,f);
    fclose(f);
    xml[len]=0;
    for(char *p=xml;(p=strstr(p,"<arg>"));) {
        p+=5;
        char *end=strstr(p,"</arg>");
        if(!end) return;
        if(*p=='-') ++p;
        if(!strncasecmp(p,"codespath=",10) && end-p-10>0 && size_t(end-p-10)<n) {
            memcpy(out,p+10,end-p-10);
            out[end-p-10]=0;
            size_t l=strlen(out);
            if(l>1 && out[l-1]=='/') out[l-1]=0;
            return;
        }
        p=end;
    }
}
// Where this app can read a codespath ("sd:/Project+", "usb:/project+", "usb1:/...").
static bool localCodes(const char *codes,bool usbAsSd,bool cardMoved,char *out,size_t n) {
    const char *colon=strchr(codes,':');
    if(!colon) return false;
    bool usb=!strncasecmp(codes,"usb",3);
    if(!usb && strncasecmp(codes,"sd",2)) return false;
    const char *mount=mountFor(usb,usbAsSd,cardMoved);
    if(!mount) return false;
    snprintf(out,n,"%s:%s",mount,colon+1);
    return true;
}
enum Method { Auto, Usb, Disc, SdImage };
// AHBPROT (0x0D800064 through the uncached mapping) reads all ones when Homebrew Channel gave
// this app hardware access (<ahb_access/> in meta.xml). Project+'s loader.dol needs that access.
#ifdef START_HOST_TEST
static unsigned ahbValue() { return START_HOST_TEST; }   // host tests: no Wii registers
#else
static unsigned ahbValue() { return *(volatile unsigned*)0xCD800064; }
#endif
static bool ahbOpen() { return ahbValue()==0xFFFFFFFFu; }
// Auto tries the other drive only as a complete replacement. If both fail,
// show the fault on the app drive and keep its paths for repair and retry.
template<class Check>
static const char* selectPack(bool& usb,bool fallback,Check check) {
    const char* first=check(usb);
    if(!first || !fallback) return first;
    const Plan primary=plan;
    if(!check(!usb)) {
        usb=!usb;
        return nullptr;
    }
    plan=primary;
    return first;
}
// imageOk: a verified US image on the selected device. disc: a disc is inserted.
static void resolve(bool usbAsSd,bool cardMoved,bool imageOk,bool disc,Method method,int packUsb=-1) {
    plan=Plan{};
    const char *failedRead=nullptr;
    // A USB selection must never silently become a disc launch.
    const bool fromImage=method==SdImage || method==Usb || (method==Auto && imageOk);
    // Keep the candidate checks first so missing files remain visible.
    // Prefer the integrated loader on the active volume. Preserve legacy SD meta.xml order.
    const bool integratedUsb=usbAsSd && isFile("sd:/apps/brawl-wii-check/loader.dol");
    const bool localUsb=usbAsSd && isFile("sd:/apps/project+/boot.dol") &&
                        isFile("sd:/apps/project+/loader.dol");
    for(int pass=0;pass<2;++pass) {
        bool usb=(integratedUsb || localUsb) ? pass==0 : pass==1;
        if(packUsb>=0 && int(usb)!=packUsb) continue;
        const char *mount=mountFor(usb,usbAsSd,cardMoved);
        if(!mount) continue;
        // One app: Project+'s loader.dol inside this app's folder (no Project+ launcher
        // installed), else the one next to an existing Project+ launcher.
        char loader[48],app[24]="brawl-wii-check";
        snprintf(loader,sizeof loader,"%s:/apps/%s/loader.dol",mount,app);
        bool own=isFile(loader);
        if(!own) {
            snprintf(app,sizeof app,"project+");
            snprintf(loader,sizeof loader,"%s:/apps/%s/loader.dol",mount,app);
            if(!isFile(loader)) continue;
        }
        if(usb && !own && usbAsSd && !same(loader,usbLoaderSha)) {
            plan.issue=usbonly::issue?usbonly::issue:noUsbSetup;
            return;
        }
        char codes[112],local[128],gct[160];
        if(own || packUsb>=0) snprintf(codes,sizeof codes,"%s:/Project+",usb?"usb":"sd");
        else {
            codesPath(mount,usb,codes,sizeof codes);
            if(usb && usbAsSd && !strncasecmp(codes,"sd:/",4))
                snprintf(codes,sizeof codes,"usb:/Project+");
        }
        if(!localCodes(codes,usbAsSd,cardMoved,local,sizeof local)) {
            if(!plan.loader[0]) plan.issue="No SD card. Put Project+ on the SD card.";
            continue;
        }
        const char *region="RSBE01";
        if(!fromImage) for(const char *id:{"RSBP01","RSBJ01","RSBK01"}) {
            snprintf(gct,sizeof gct,"%s/%s.gct",local,id);
            if(isFile(gct)) {region=id;break;}
        }
        snprintf(gct,sizeof gct,"%s/%s.gct",local,region);
        // Project+ reads its own common2.pac first. When it cannot (Project+ on another drive,
        // a missing pf folder), Brawl falls back to the disc's copy, Syringe never loads and the
        // game stops at SRR0 800264ec DAR 20 (seen on two Wiis, reproduced in Dolphin).
        char pac[160];
        snprintf(pac,sizeof pac,"%s/pf/system/common2.pac",local);
        if(!isFile(gct) || !isFile(pac)) {
            if(!plan.loader[0]) plan.issue=!isFile(gct)?"Project+ RSBE01.GCT missing on that drive.":
                "Project+ pf/system/common2.pac missing.";
            continue;
        }
        if(const char *issue=readIssue(loader,gct,pac)) {
            if(!failedRead) failedRead=issue;
            continue;
        }
        snprintf(plan.gct,sizeof plan.gct,"%s",gct);
        snprintf(plan.pac,sizeof plan.pac,"%s",pac);
        snprintf(plan.loader,sizeof plan.loader,"%s",loader);
        snprintf(plan.argv0,sizeof plan.argv0,"%s:/apps/%s/boot.dol",usb?"usb":"sd",app);
        snprintf(plan.codes,sizeof plan.codes,"-codespath=%s",codes);
        snprintf(plan.where,sizeof plan.where,"%s",usb?"Project+ on USB":"Project+ on SD");
        plan.imageSD=method==SdImage;
        if(plan.imageSD && !imageOk) {plan.issue=badSd;return;}
        if(method==Usb && !imageOk) {plan.issue=badUsb;return;}
        if(!fromImage && !disc) {
            plan.issue=method==Disc?"Disc selected. Insert the Brawl disc.":noBrawl;
            return;
        }
        snprintf(plan.game,sizeof plan.game,"%s",fromImage?region:"-sdmode=1");
        plan.issue=nullptr;
        // The first launch after v27 installs <ahb_access/>: Homebrew Channel read the old
        // meta.xml, so the loader would boot Brawl without USB access (disc error screen).
        if(!ahbOpen()) plan.issue="Exit and open Brawl Online for Wii again once, then press Start.";
        return;
    }
    if(failedRead) {plan.issue=failedRead;return;}
    if(packUsb>=0) {
        if(!strcmp(plan.issue,"Not checked")) plan.issue=packUsb?"USB Project+ loader.dol missing":noPack;
        return;
    }
    if(!plan.loader[0] && !strcmp(plan.issue,"Not checked")) plan.issue="Project+ loader.dol not found on SD or USB";
    // The usual cause of that crash: Project+ copied to the USB drive while the stock loader
    // (codespath sd:/project+) reads the SD card.
    const char *usbMount=mountFor(true,usbAsSd,cardMoved);
    const char *sdMount=mountFor(false,usbAsSd,cardMoved);
    char here[64];
    snprintf(here,sizeof here,"%s:/Project+/pf/system/common2.pac",usbMount);
    if(!usbAsSd && plan.issue && isFile(here)) {
        snprintf(here,sizeof here,"%s:/Project+/pf/system/common2.pac",sdMount?sdMount:"none");
        if(!sdMount || !isFile(here)) plan.issue="Project+ is on USB. Copy the Project+ folder to the SD card on a PC.";
    }
}
#ifndef START_HOST_TEST
#include "online_codes.h"
#endif
// Libogc's __argv layout (gctypes/ogc/system.h): magic, commandLine, length, argc, argv, endARGV.
// boot(): run Project+'s loader.dol for Start. boot(self): restart this app's own boot.dol after
// a self-update, so the player never has to exit and reopen it; `ask`: for what (channel.h).
static void boot(const char *self=nullptr,const char *ask=nullptr) {
    // Media can change while Start is on screen. Fail before touching IOS.
    if(!self && plan.issue) return;
    if(!self) plan.issue=readIssue(plan.loader,plan.gct,plan.pac);
    if(!self && plan.issue) return;
#ifndef START_HOST_TEST
    if(!self && !onlineCodes(plan)) {
        if(!plan.issue) plan.issue="Check Project+ gc.txt and space for Online codes.";
        return;
    }
#endif
    static u8 *const execute=(u8*)0x92000000,*const booter=(u8*)0x93000000,*const args=(u8*)0x93200000;
    // Hash before the load: reading the file again afterwards goes through libfat buffers in MEM2
    // and could overwrite the copy at 0x92000000.
    const char *path=self?self:plan.loader;
    const bool trace=!self && traceUsb(plan);
    struct stat there;
    if(usbAsSd || trace || !stat(loaderLog,&there)) log=false;   // a debug.txt of somebody else's stays as it is
    const int entryIOS=IOS_GetVersion();
    auto mark=[&](const char *label) {
        if(!trace) return;
        ui::draw(label);
        usleep(650000);
    };
    if(trace) {
        if(entryIOS<1 || entryIOS>255) {plan.issue="Invalid entry IOS. Reopen via Homebrew.";return;}
        mark("01   Checking USB loader");
    }
    const bool usbLoader=!self && !NO_HANDOFF_TEST && matches(path,usbLoaderSha);
    if(trace && !usbLoader) {plan.issue="USB loader verification failed.";return;}
    if(trace) {
        if(FILE *log=fopen("start-test.txt","a")) {
            fprintf(log,"v38 stage 02 entryIOS=%d ahb=%08x bootios=249 log=A38.log loader verified, reading DOL next\n",entryIOS,ahbValue());
            fclose(log);
        }
        mark("02   Reading USB loader");
    }
    FILE *f=fopen(path,"rb");
    if(!f) return;
    fseek(f,0,SEEK_END);
    long size=ftell(f);
    fseek(f,0,SEEK_SET);
    if(size<=256 || size>0x1000000 || fread(execute,1,size,f)!=size_t(size)) {fclose(f);return;}
    fclose(f);
    // v30: the USB-only loader (Seimy's integrated loader_usb.dol) handed the game a stale or -1
    // USB fd on real Wiis (Brawl from USB WBFS, crash 800264EC DAR 20). Replace its fd hand-off
    // with usb-only/handoff/handoff.c: keep a fd only if it answers UMS_GET_CAPACITY.
    if(usbLoader) {
        const unsigned data0=0x80CC4100u-0x1C4200u,code=0x80CF9D2Cu,call=0x80CF97DCu,store=0x80CF9C9Cu;
        u32 *callWord=(u32*)(execute+(call-data0));
        if(size_t(size)>=code-data0+sizeof usbHandoff && *callWord==(0x48000001u|((store-call)&0x03FFFFFCu))) {
            memcpy(execute+(code-data0),usbHandoff,sizeof usbHandoff);
            *callWord=0x48000001u|((code+usbHandoffEntry-call)&0x03FFFFFCu);
        } else {
            plan.issue="USB handoff mismatch. Check loader.dol.";
            return;
        }
    }
    if(trace && !routeUsbLog(execute,size_t(size))) {
        plan.issue="Unexpected USB debug path. Start stopped.";
        return;
    }
    if(!self) leaveControllers(execute,size_t(size));   // (another loader: no adapter in the game, nothing else)
    if(!self && !needsUsb(plan)) leaveUsbDevices(execute,size_t(size));
    DCFlushRange(execute,size);
    struct __argv *a=(struct __argv*)args;
    memset(a,0,sizeof *a);
    char *cmd=(char*)args+sizeof *a;
    int length=0,argc=0;
    for(unsigned arg=0;arg<5;arg++) {
        const char *s=argument(plan,arg);
        if(self) s=!argc?(usbAsSd?"usb:/apps/brawl-wii-check/boot.dol":self):argc==1?ask:nullptr;
        if(!s) break;
        size_t n=strlen(s);
        memcpy(cmd+length,s,n+1);
        length+=n+1;
        ++argc;
    }
    cmd[length++]=0;
    a->argvMagic=ARGV_MAGIC;
    a->commandLine=cmd;
    a->length=length;
    a->argc=argc;
    DCFlushRange(args,sizeof *a+length);
    memcpy(booter,appBooter,sizeof appBooter);
    DCFlushRange(booter,sizeof appBooter);
    ICInvalidateRange(booter,sizeof appBooter);
#ifndef START_HOST_TEST
    if(!self) if(FILE *note=fopen(played,"w")) {
        fprintf(note,"%d",log?1:0);
        for(unsigned i=1;i<5;i++) if(const char *s=argument(plan,i)) fprintf(note," %s",s);
        fclose(note);
    }
#endif
    mark("03   Loader ready / closing network");
#ifndef START_HOST_TEST
    updates::cancel();
    if(online::end())
#endif
    net_deinit();
    mark("04   Releasing SD and USB");
    chdir("/");
    fatUnmount("usb:");
    fatUnmount("sd:");
    fatUnmount("card:");
    __io_wiisd.shutdown();
    __io_usbstorage.shutdown();
    mark("05   Closing controllers");
#ifndef START_HOST_TEST
    bo_gca_stop();
#endif
    WPAD_Flush(0);
    WPAD_Disconnect(0);
    WPAD_Shutdown();
    char status[96];
    if(trace) {
        snprintf(status,sizeof status,"06   Reloading IOS %d",entryIOS);
        mark(status);
    } else {
        VIDEO_SetBlack(true);
        VIDEO_Flush();
        VIDEO_WaitVSync();
    }
    // libogc's USB storage keeps IOS handles that its shutdown does not close; without the
    // reload loader.dol cannot mount the drive (the launcher's comment on libogc issue #109).
#ifndef START_HOST_TEST
    if(self) iosKeepAccess();   // after a self-update the new program can use USB at once
#endif
    const int result=IOS_ReloadIOS(trace?entryIOS:IOS_GetVersion());
    if(trace) {
        const int after=IOS_GetVersion();
        const bool ok=reloadOk(entryIOS,result,after);
        snprintf(status,sizeof status,"07   IOS %d -> %d   rc %d   AHB %s",entryIOS,after,result,ahbOpen()?"open":"closed");
        mark(status);
        if(!ok) {
            // FAT and input are already closed. Do not return to the interactive menu.
            usleep(5000000);
            SYS_ResetSystem(SYS_RETURNTOMENU,0,0);
            for(;;) {}
        }
        mark("08   Project+ / request IOS 249");
    }
    SYS_ResetSystem(SYS_SHUTDOWN,0,0);
    u32 level;
    _CPU_ISR_Disable(level);
    if(__exception_closeall) __exception_closeall();
    ((void(*)())booter)();
    _CPU_ISR_Restore(level);
}
}
