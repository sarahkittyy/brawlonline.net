/* Build from PPOnline with g++ -std=c++17 -DWII_STAGING -Iinclude
   -ffunction-sections -fdata-sections -Wl,--gc-sections tests/lobby_fragments.cpp
   source/wii/udp.cpp. No socket or service is used. */
#include <cassert>
#include <initializer_list>
#include <cstdio>
#include <cstring>
#include "../source/wii/lobby.cpp"

static bool rawReady;
char* wii::roomScratch(unsigned bytes) {
    static char arena[32768];
    return rawReady && bytes<=sizeof arena ? arena : nullptr;
}

int main() {
    using namespace wii;
    static Transport transport{};
    room.net=&transport;
    transport.set(Playing);
    assert(!announce(room) && !transport.tx.front());
    rawReady=true;
    assert(o.bind());
    unsigned cases=0;
    for(unsigned stride:{541u,1193u}) {
        for(unsigned size=1201;size<Out::capacity;size+=37) {
            o.n=size;
            o.data[0]='C';
            for(unsigned j=1;j<size;j++) o.data[j]=char((j+size)%251);
            room.pendingStride=stride;
            room.pendingPiece=0;
            room.parts.mask=0;
            const unsigned id=++room.sequence;
            unsigned sent=0,assembled=0;
            bool done=false;
            for(unsigned tick=0;tick<64 && (!done || transport.tx.front());tick++) {
                if(!done) done=announce(room);
                assert(room.sequence==id);
                // A second send before any capacity is available must make no progress.
                if(!done) {
                    unsigned pos=room.pendingPiece;
                    assert(!announce(room) && room.pendingPiece==pos && room.sequence==id);
                }
                if(Packet* slot=transport.tx.front()) {
                    assert(slot->bytes[0]=='F' && slot->bytes[5]==sent++);
                    assembled=room.parts.add(slot->bytes,slot->size);
                    transport.tx.pop();
                }
            }
            assert(done && !room.pendingStride && !room.pendingPiece);
            assert(assembled==size-1 && !memcmp(room.parts.text,o.data+1,assembled));
            ++cases;
        }
    }
    assert(cases>800);
    printf("%u packet sizes passed\n",cases);
}
