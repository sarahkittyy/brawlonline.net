// Offline host bridge. Keep guest memory off disk. The Python caller
// compares the entire rewind against its independent initial capture.
#include "wii/word_undo.h"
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
    if(argc!=3) return 1;
    unsigned bytes=std::strtoul(argv[1],nullptr,10);
    unsigned depth=std::strtoul(argv[2],nullptr,10);
    if(!bytes || bytes%64 || bytes>0x1400000 || !depth || depth>7) return 2;
    unsigned words=bytes/4;
    std::vector<unsigned> mirror(words),live(words),pool(1024*1024);
    wii::WordUndo undo{};
    if(std::fread(mirror.data(),4,words,stdin)!=words ||
       !undo.init(mirror.data(),words,pool.data(),pool.size())) return 3;
    unsigned blocks=0,unique=0;
    std::vector<unsigned char> seen(bytes/64);
    for(unsigned i=0;i<depth;++i) {
        if(std::fread(live.data(),4,words,stdin)!=words ||
           !undo.begin(i)) return 4;
        // An after-the-fact lower bound, never used to pick pages for replay.
        for(unsigned j=0;j<words;++j) {
            if(live[j]!=mirror[j] && !seen[j/16]) {
                ++unique;
                seen[j/16]=1;
            }
        }
        if(!undo.scan(live.data(),words) ||
           !undo.finish() || live!=mirror) return 4;
        blocks+=undo.frames[i].blocks;
    }
    unsigned bytesUsed=undo.used*4;
    if(std::getchar()!=EOF || !undo.restore(0) || undo.used) return 5;
    std::printf("%u %u %u\n",bytesUsed,blocks,unique);
    return std::fwrite(mirror.data(),4,words,stdout)==words ? 0 : 6;
}
