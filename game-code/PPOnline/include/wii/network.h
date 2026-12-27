#pragma once
// The console's own network (source/wii/network.cpp). The app closes it and reloads IOS before the game, and Brawl
// starts it only in its Wi-Fi login (0x8014b364), which the online pages skip. So the plugin starts it.
#include <revolution/types.h>
#include <IPC/ipcclt.h>
#include <OS/OSThread.h>
namespace wii {
// Once, at the main menu: a thread starts the network and tries again until this Wii has an address.
void startNetwork();
// Why there is none yet: 0 nothing went wrong so far, else IOS's answer (or 1: the router gave no address).
int networkError();
// This Wii's address on `device` (/dev/net/ip/top), 0 while there is none.
inline unsigned addressOf(int device) {
    const unsigned ip=(unsigned)IOS_Ioctl(device,16,nullptr,0,nullptr,0);    // SOGetHostID
    return ip<0xe0000000u?ip:0;
}
// For the threads that connect: up to 10 seconds for an address. `quit` ends it.
template<class Quit> bool waitForAddress(int device,Quit quit) {
    for(unsigned t=0;!addressOf(device);++t) {
        if(t==100 || quit()) return false;
        OSSleepTicks(6075000);                                                // 100 ms
    }
    return true;
}
}
