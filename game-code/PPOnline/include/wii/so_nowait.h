#pragma once
// A socket that never waits, as Brawl makes its own (0x8035cd08): once with SOFcntl, not with a flag on every packet.
// IOS 36 v1042, which Brawl was made for and an old console still has, refuses a send with that flag (-63).
#include <revolution/types.h>
#include <IPC/ipcclt.h>
namespace wii {
enum : unsigned { SendArguments=40 };          // SOSendTo's: socket, flags, "with an address", 28 bytes of address
// `arg`: 12 bytes for IOS, 32-byte aligned. What to pass as the flags of a receive: 0, or the flag where IOS would not
// have it (waiting would hang the thread).
inline unsigned neverWait(int device,int fd,unsigned* arg) {
    arg[0]=fd; arg[1]=3; arg[2]=0;               // F_GETFL
    const int now=IOS_Ioctl(device,5,arg,12,nullptr,0);
    arg[0]=fd; arg[1]=4; arg[2]=(now<0?0:now)|4; // F_SETFL, O_NONBLOCK
    return IOS_Ioctl(device,5,arg,12,nullptr,0)<0?4:0;
}
}
