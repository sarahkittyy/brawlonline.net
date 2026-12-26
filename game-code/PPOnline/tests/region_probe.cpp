// Host-side byte oracle. All snapshots are transient and stdin only.
#include "wii/word_undo.h"
#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <vector>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif
int main(int argc,char** argv) {
#ifdef _WIN32
    _setmode(_fileno(stdin),_O_BINARY);
#endif
    assert(argc==3);
    unsigned bytes=std::strtoul(argv[1],nullptr,10);
    unsigned count=std::strtoul(argv[2],nullptr,10);
    assert(bytes && bytes<=0x6000000 && bytes%64==0 && count>=7 && count<=512);
    const unsigned n=bytes/4;
    using Buffer=std::vector<unsigned>;
    Buffer previous[8],mirror(n),pool(4*1024*1024);
    wii::WordUndo undo{};
    assert(undo.init(mirror.data(),n,pool.data(),pool.size()));
    for(unsigned i=0;i<=count;++i) {
        auto& current=previous[i%8];
        current.resize(n);
        assert(std::fread(current.data(),4,n,stdin)==n);
        if(!i) { mirror=current; continue; }
        assert(undo.begin(i-1));
        assert(undo.scan(current.data(),n));
        assert(undo.finish() && current==mirror);
        auto f=undo.frames[(i-1)%7];
        std::printf("%u %u %u\n",f.blocks,f.count*4,undo.used*4);
    }
    for(unsigned back=1;back<=7;++back) {
        assert(undo.restore(count-back));
        assert(mirror==previous[(count-back)%8]);
    }
    assert(!undo.used);
    return 0;
}
