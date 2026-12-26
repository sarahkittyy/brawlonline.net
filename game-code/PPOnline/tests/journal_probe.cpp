// Host-only. Test the Wii undo buffer against two live offline fighter heaps.
// Accept eight consecutive snapshots through a pipe. Never save game memory.
#include "wii/journal.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

using Buffer=std::vector<unsigned char>;
using Undo=wii::Journal<64>;
int main(int argc,char** argv) {
#ifdef _WIN32
    _setmode(_fileno(stdin),_O_BINARY);
#endif
    if(argc!=2) return 1;
    unsigned n=std::strtoul(argv[1],nullptr,10);
    if(!n || n%64 || n>16*1024*1024) return 2;
    Buffer snapshots[8];
    for(auto& bytes:snapshots) {
        bytes.resize(n);
        if(fread(bytes.data(),1,n,stdin)!=n) return 3;
    }
    if(getchar()!=EOF) return 4;
    Undo journal{};
    Buffer arena=snapshots[0], bitmap((n/64+7)/8);
    std::vector<Undo::Entry> slots(7*4096);
    if(!journal.init(arena.data(),n,slots.data(),slots.size(),bitmap.data(),bitmap.size())) return 5;
    unsigned total=0;
    for(int f=0;f<7;++f) {
        if(!journal.begin(f,f)) return 6;
        unsigned changed=0;
        for(unsigned off=0;off<n;off+=64) {
            auto next=snapshots[f+1].data()+off;
            if(!memcmp(arena.data()+off,next,64)) continue;
            if(!journal.before(off,64)) return 7;
            memcpy(arena.data()+off,next,64);
            ++changed;
        }
        if(!changed || arena!=snapshots[f+1]) return 8;
        total+=changed;
    }
    for(int f=6;f>=0;--f)
        if(!journal.restore(f,f) || arena!=snapshots[f]) return 9;
    printf("%u\n",total);
}
