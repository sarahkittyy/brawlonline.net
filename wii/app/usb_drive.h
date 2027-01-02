#pragma once
#include <ogc/usb.h>
#include <sys/iosupport.h>
#include "usb_format.h"
// The USB drive, looked for again until it is there. IOS answers with its list of USB devices a moment after it is
// asked, and libogc takes the list as it is right then, so the one look at the app's start can come too early; a hard
// disk can also take seconds to spin up. The app then went on without the drive until it was opened again (bug #1269).
namespace usbdrive {
enum State { Absent, Mounted, Foreign, Waiting };
static State state=Absent;
static usbformat::Kind kind=usbformat::Unreadable;
static unsigned tries=0,left=0,seen=0;
static u64 last=0;
static constexpr u8 MassStorage=8;      // USB's class number
static bool mounted() { return FindDevice("usb:")>=0; }
// The devices IOS lists that can be a drive, as one number; 0: none. Costs no USB traffic. ASIX makes the LAN adapters
// a Wii takes, and opening one that is in use could cost the connection.
static unsigned listed() {
    usb_device_entry list[16]={};
    u8 n=0;
    if(USB_GetDeviceList(list,16,MassStorage,&n)<0) return 0;
    unsigned sum=0;
    for(unsigned i=0;i<n && i<16;++i) if(list[i].vid && list[i].vid!=0x0b95)
        sum=sum*31+((unsigned(list[i].vid)<<16|list[i].pid)^unsigned(list[i].device_id))+1;
    return sum;
}
static bool sector(unsigned at,unsigned char* to) { return __io_usbstorage.readSectors(at,1,to); }
static void look() {
    ++tries;
    // libogc keeps a drive that was unplugged as its own until it is let go.
    __io_usbstorage.shutdown();
    if(fatMountSimple("usb",&__io_usbstorage)) { state=Mounted; return; }
    state=Waiting;
    if(!__io_usbstorage.isInserted()) return;
    alignas(32) static unsigned char buffer[4096];
    if(__io_usbstorage_sector_size>sizeof buffer) return;
    kind=usbformat::look(sector,buffer);
    // FAT that did not mount, or no answer: it may be waking up still.
    if(kind!=usbformat::Fat && kind!=usbformat::Unreadable) state=Foreign;
}
static constexpr unsigned Looks=5;
static void again() { --left; last=gettime(); look(); }
// Before the drives are read: a look now, if there is anything to look at.
static void check() {
    if(mounted()) { state=Mounted; return; }
    const unsigned now=listed();
    if(now!=seen) { seen=now; left=Looks; }
    if(!now) state=Absent;
    else if(left && ticks_to_millisecs(gettime()-last)>=1000) again();
}
// For the home screen, each frame: true when what is known of the drive changed. Each new set of devices gets five
// looks, two seconds apart; a drive of another format only one.
static bool changed() {
    if(state==Mounted || ticks_to_millisecs(gettime()-last)<2000) return false;
    last=gettime();
    const State before=state;
    const unsigned now=listed();
    if(now!=seen) { seen=now; left=Looks; if(now) state=Waiting; }
    else if(state==Foreign || (now && !left)) return false;
    if(!now) state=Absent;
    else again();
    return state!=before || (state==Waiting && !left);
}
// What to say where the drive's Brawl is wanted. Null: the drive is there.
static const char* issue() {
    return state==Mounted?nullptr:state==Foreign?usbformat::issue(kind):
        state==Absent?"No USB drive found. Plug it in or try the other port.":
        left?"Waiting for the USB drive...":usbformat::issue(usbformat::Unreadable);
}
// For a problem report.
static void about(char* out,unsigned size) {
    const char* const states[]={"none","mounted","other format","no answer"};
    unsigned n=snprintf(out,size,"%s, format %d, %u looks, sector %lu, devices",states[state],int(kind),tries,
        (unsigned long)__io_usbstorage_sector_size);
    usb_device_entry list[16]={};
    u8 count=0;
    if(USB_GetDeviceList(list,16,MassStorage,&count)<0) count=0;
    for(unsigned i=0;i<count && i<16 && n+40<size;++i) n+=snprintf(out+n,size-n," %04x:%04x (%08lx %08lx)",list[i].vid,list[i].pid,
        (unsigned long)list[i].device_id,(unsigned long)list[i].token);
}
}
