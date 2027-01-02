#pragma once
#include <stdint.h>
#include <stdio.h>
// What is in each USB port, for a problem report, by the console's own numbers, which are the loader's (USBPort in Project+'s
// loader.cfg). Read from the two USB controllers themselves: IOS's list of devices doesn't say the port. "fast" is a USB 2
// device, as a drive or a LAN adapter; "slow" one of USB 1, as a GameCube adapter or a keyboard. `raw`: the register at an
// offset from 0x0d040000; its bytes can be in either order as seen from here, which each controller's first register tells.
// Test: tools/wii/test_usb_ports.py. Dolphin has neither controller.
namespace usbports {
template<class Raw> static void say(Raw raw,char* out,unsigned size) {
    enum : uint32_t { Fast=0, Slow=0x10000 };
    auto turned=[](uint32_t v) { return __builtin_bswap32(v); };
    auto ehci=[](uint32_t v) { return v>>16==0x0100 && (v&255)>=12 && (v&255)<=64; };   // version 1.00, length
    auto ohci=[](uint32_t v) { return (v&255)==0x10 && !(v>>16); };                     // version 1.0
    const uint32_t a=raw(Fast),b=raw(Slow);
    const bool two=ehci(a) || ehci(turned(a)),one=ohci(b) || ohci(turned(b));
    auto fast=[&](uint32_t at) { const uint32_t v=raw(Fast+at); return ehci(a)?v:turned(v); };
    auto slow=[&](uint32_t at) { const uint32_t v=raw(Slow+at); return ohci(b)?v:turned(v); };
    out[0]=0;
    if(!two && !one) { snprintf(out,size,"can't be read (%08lx %08lx)",(unsigned long)a,(unsigned long)b); return; }
    const unsigned slows=one?slow(0x48)&15:0;
    unsigned count=two?fast(4)&15:slows,n=0;
    if(count>4) count=4;
    for(unsigned i=0;i<count && n<size;++i) {
        const uint32_t f=two?fast((fast(0)&255)+0x44+4*i):0,s=i<slows?slow(0x54+4*i):0;
        n+=snprintf(out+n,size-n,"%sport %u %s (%lx %lx)",i?", ":"",i,f&1?"fast":s&1?"slow":"empty",(unsigned long)f,(unsigned long)s);
    }
}
}
