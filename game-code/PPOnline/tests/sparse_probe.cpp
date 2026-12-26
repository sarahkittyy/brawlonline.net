// The single image models the game's current RAM. All retained rollback
// data must fit inside the bounded arena, including the object itself.
#include "wii/sparse_undo.h"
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
    _setmode(_fileno(stdout),_O_BINARY);
#endif
    bool pending=argc==5;
    if(argc!=4 && !pending) return 1;
    unsigned bytes=std::strtoul(argv[1],nullptr,10);
    unsigned depth=std::strtoul(argv[2],nullptr,10);
    unsigned limit=std::strtoul(argv[3],nullptr,10);
    wii::SparseUndo u{};
    if(!bytes || bytes%1024 || bytes>0x1400000 || !depth || depth>7 ||
       limit<=sizeof(u) || limit>0x400000) return 2;
    unsigned n=bytes/4;
    std::vector<unsigned> live(n),arena((limit-sizeof(u))/4);
    // Use guest word order so the host and PPC encode identical deltas.
    auto convert=[&](){
#if __BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__
        for(auto& x:live) x=__builtin_bswap32(x);
#endif
    };
    auto read=[&](){
        if(std::fread(live.data(),4,n,stdin)!=n) return false;
        convert();
        return true;
    };
    if(!read() || !u.warm(live.data(),n,arena.data(),arena.size()) ||
       !read() || !u.start(live.data())) return 3;
    for(unsigned i=0;i<depth;++i) {
        if(!read() || (!(pending && i+1==depth) && !u.capture(live.data()))) {
            std::fprintf(stderr,"capture %u used %u capacity %u unexpected %u\n",
                         i,u.used,u.capacity,u.unexpected);
            return 4;
        }
    }
    if(std::getchar()!=EOF || !(pending?u.restorePending(live.data(),0):u.restore(live.data(),0)) || u.used) return 5;
    std::printf("%u %u %u %u\n",u.hot,u.unexpected,u.peak,limit-u.capacity+u.peak);
    convert();
    return std::fwrite(live.data(),4,n,stdout)==n ? 0 : 6;
}
