// Project+'s loader starts Brawl with a request to IOS still out: "tell me when a USB device comes or goes"
// (/dev/usb/ven). IOS answers it whenever that happens, in a match too, and says where the request is: in memory that
// is the game's by now. Brawl's IPC handler took it for one of its own and jumped to the callback in it, an address in
// the loader, so unplugging a USB Ethernet adapter stopped the console.
//
// The app keeps the loader from asking (start.h, leaveUsbDevices), but not when anything is on USB: there the loader
// needs it. So the handler here takes only what Brawl asked. Any other answer is acknowledged, as IOS needs before its
// next one, and left alone.
#ifdef WII_PLAYER
#include <OS/OSError.h>
#include <sy_core.h>
#include "wii/game_log.h"
extern "C" {
// Whether `request` is one of Brawl's: allocated in its IPC library's heap. The loader's was at the same place of the
// same memory (0x935e0ee0, the heap from 0x935e0000), so being inside is not enough: it must not be in a free block.
// Interrupts are off, and the library changes the heap only with them off.
__attribute__((used)) bool boAskedByBrawl(unsigned request) {
    struct Heap { unsigned start,unused,size,free; };          // iosCreateHeap's table (0x80213468)
    struct Block { unsigned mark,size,before,next; };          // in front of a block's bytes
    const int number=*(const int*)(0x805a4420-0x5754);
    if(number>=0 && number<8) {
        const Heap& heap=((const Heap*)0x804f65e0)[number];
        if(request-heap.start<heap.size) {
            bool free=false;
            for(unsigned at=heap.free;at && !free;at=((const Block*)at)->next)
                free=request-at<sizeof(Block)+((const Block*)at)->size;
            if(!free) return true;
        }
    }
    static unsigned count;
    if(count++<4) {
        OSReport("[BO-Wii] answer to a request of another program at %08x left alone\n",request);
        wii::gamelog::note("answer to another program's request",&request,1);
    }
    volatile unsigned* const control=(volatile unsigned*)0xCD000004;
    *control=(*control&0x30)|8;                                // as the handler does last: IOS may send the next answer
    return false;
}
}
namespace wii {
namespace {
// In IpcReplyHandler (0x80211b24), after its acknowledgement: r31 = the request. Volatile registers are free here, and
// the handler has its own frame.
__attribute__((naked)) void answer() {
    asm volatile(
        "mr 3,31\n\tbl boAskedByBrawl\n\t"
        "lis 12,0x8021\n\t"
        "cmpwi 3,0\n\tbeq 1f\n\t"
        "mr 3,31\n\t"                                          // the replaced instruction
        "ori 12,12,0x1b80\n\tmtctr 12\n\tbctr\n"
        "1:\n\t"
        "ori 12,12,0x1d5c\n\tmtctr 12\n\tbctr\n\t");           // the handler's end
}
}
void installIpcGuard(CoreApi* api) {
    if(*(volatile unsigned*)0x80211b7c==0x7fe3fb78 && *(volatile unsigned*)0x80211d20==0x806da8ac)
        api->sySimpleHook(0x80211b7c,reinterpret_cast<void*>(answer));
    else OSReport("[BO-Wii] IPC handler mismatch\n");
}
}
#endif
