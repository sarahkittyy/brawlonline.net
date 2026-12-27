#pragma once
// The console's own network (source/wii/network.cpp). The app closes it and reloads IOS before the game, and Brawl
// starts it only in its Wi-Fi login (0x8014b364), which the online pages skip. So the plugin starts it.
#include <revolution/types.h>
#include <IPC/ipcclt.h>
#include <OS/OSThread.h>
namespace wii {
// Once, at the main menu: a thread starts the network and tries again until this Wii has an address.
void startNetwork();
// The start is over and this Wii has an address.
bool networkUp();
// Why there is none yet: 0 nothing went wrong so far, else IOS's answer (or 1: the router gave no address). A first -33
// (IOS stopped waiting for the Wi-Fi) is not told: the next start gets there.
int networkError();
// What each step of the connection answered, for the card (player.cpp, bo-net.txt): nobody can look into a console. `what`
// is a literal; the same answer again is not kept. From any thread.
void netNote(const char* what,int value);
int netNoted(const char* what,int none);              // the last one
unsigned netNotes(char* out,unsigned room);           // all as text, 0 when nothing is new. The game's thread
// A match's figures (rb_match.inc, logMatch), in the same file: the last two matches, a line each.
// What the match's own packets cost (dwc_udp.cpp), from its start.
struct NetCost { unsigned sends,ticks,most,bytes,got,gotTicks,passes,behind,pass; };   // behind: passes with more to take than they take
extern NetCost netCost;
enum { MatchFigures=16,SpeedFigures=6 };               // rb.h, Speed; null: a match without the module
void matchNote(const unsigned (&figures)[MatchFigures],const unsigned* speed);
// This Wii's address on `device` (/dev/net/ip/top), 0 while there is none.
inline unsigned addressOf(int device) {
    const unsigned ip=(unsigned)IOS_Ioctl(device,16,nullptr,0,nullptr,0);    // SOGetHostID
    return ip<0xe0000000u?ip:0;
}
// For the threads that connect, before they open anything: as long as the start takes, on Wi-Fi a minute at times. A
// thread that gives up before that only comes back later than the network. `quit` ends it.
template<class Quit> bool waitForNetwork(Quit quit) {
    while(!networkUp()) {
        if(quit()) return false;
        OSSleepTicks(6075000);                                                // 100 ms
    }
    return true;
}
// For the start itself: up to 10 seconds for an address. `quit` ends it.
template<class Quit> bool waitForAddress(int device,Quit quit) {
    for(unsigned t=0;!addressOf(device);++t) {
        if(t==100 || quit()) return false;
        OSSleepTicks(6075000);                                                // 100 ms
    }
    return true;
}
}
