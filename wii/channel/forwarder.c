/* The Brawl Online channel on the Wii Menu: starts apps/brawl-wii-check/boot.dol from the SD card, else the USB drive.
 * Same order as the launcher's own start (wii/app/start.h): program at 0x92000000, the Homebrew Channel's app booter at
 * 0x93000000, its arguments at 0x93200000. Nothing found: back to the Wii Menu. */
#include <gccore.h>
#include <fat.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <ogc/machine/processor.h>
#include <ogc/usb.h>
#include <ogc/usbstorage.h>
#include <sdcard/wiisd_io.h>
#include "../app/app_booter.h"
#include "../app/ios_access.h"

#define PROGRAM ((u8*)0x92000000)
#define BOOTER  ((u8*)0x93000000)
#define ARGS    ((u8*)0x93200000)
#define APP     "/apps/brawl-wii-check/boot.dol"
#define LIMIT   (8u<<20)
extern void __exception_closeall(void) __attribute__((weak));

/* A whole DOL whose sections stay inside MEM1, or in MEM2 below the program buffer. */
static int valid(const u32 *h,u32 length) {
    int entry=0,i;
    for(i=0;i<18;i++) {
        u32 at=h[i],to=h[18+i],size=h[36+i];
        if(!size) continue;
        if(at<256 || at>length || size>length-at) return 0;
        if(!((to>=0x80003400 && to<0x81800000 && size<=0x81800000-to) ||
             (to>=0x90000000 && to<0x92000000 && size<=0x92000000-to))) return 0;
        if(i<7 && h[56]>=to && h[56]-to<size && !(h[56]&3)) entry=1;
    }
    return entry;
}
static u32 load(const char *path) {
    FILE *f=fopen(path,"rb");
    u32 n=0;
    if(!f) return 0;
    if(!fseek(f,0,SEEK_END)) {
        long size=ftell(f);
        if(size>=256 && size<=(long)LIMIT && !fseek(f,0,SEEK_SET) &&
           fread(PROGRAM,1,size,f)==(size_t)size && valid((const u32*)PROGRAM,size)) n=size;
    }
    fclose(f);
    return n;
}
#ifdef TRACE
#define trace(...) SYS_Report(__VA_ARGS__)
#else
#define trace(...) ((void)0)
#endif
static u32 find(const char *name,const DISC_INTERFACE *disk,const char *path,int tries) {
    while(tries--) {
        if(fatMountSimple(name,disk)) {
            char volume[8];
            u32 n=load(path);
            snprintf(volume,sizeof volume,"%s:",name);
            fatUnmount(volume);
            trace("channel: %s mounted, program %u bytes\n",volume,(unsigned)n);
            return n;
        }
        if(tries) usleep(250000);   /* a USB drive can still be spinning up */
    }
    return 0;
}
int main(void) {
    const char *path="sd:" APP;
    int usb=0;
    u32 level,n;
    VIDEO_Init();
    VIDEO_SetBlack(TRUE);
    VIDEO_Flush();
    VIDEO_WaitVSync();
    n=find("sd",&__io_wiisd,path,1);
    if(!n) {
        usb=1;
        path="usb:" APP;
        n=find("usb",&__io_usbstorage,path,20);
    }
    trace("channel: %u bytes from %s, hardware access %d\n",(unsigned)n,path,iosAccess());
    if(!n) {
        SYS_ResetSystem(SYS_RETURNTOMENU,0,0);
        return 1;
    }
    DCFlushRange(PROGRAM,n);
    struct __argv *a=(struct __argv*)ARGS;
    memset(a,0,sizeof *a);
    a->argvMagic=ARGV_MAGIC;
    a->commandLine=(char*)(a+1);
    strcpy(a->commandLine,path);
    a->length=strlen(path)+2;
    a->commandLine[a->length-1]=0;
    a->argc=1;
    DCFlushRange(ARGS,sizeof *a+a->length);
    memcpy(BOOTER,appBooter,sizeof appBooter);
    DCFlushRange(BOOTER,sizeof appBooter);
    ICInvalidateRange(BOOTER,sizeof appBooter);
    __io_wiisd.shutdown();
    if(usb) {
        /* libogc keeps USB handles open after the drive is closed, and the launcher cannot mount it then. An IOS
         * reload frees them but also takes hardware access away, which Project+'s loader needs. Keep the access. */
        __io_usbstorage.shutdown();
        USBStorage_Deinitialize();
        USB_Deinitialize();
        if(iosKeepAccess()>0) IOS_ReloadIOS(IOS_GetVersion());
    }
    trace("channel: starting, hardware access %d\n",iosAccess());
    SYS_ResetSystem(SYS_SHUTDOWN,0,0);
    _CPU_ISR_Disable(level);
    if(__exception_closeall) __exception_closeall();
    ((void(*)(void))BOOTER)();
    _CPU_ISR_Restore(level);
    return 0;
}
