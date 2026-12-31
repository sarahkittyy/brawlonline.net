#pragma once
#include "wii/mm.h"
namespace wii {
struct PlayerProfile {
    char magic[4],uid[64],key[256],code[9],name[61],game[42];
    unsigned char checksum[4];
    void clear() {
        auto p=(volatile unsigned char*)this;
        for(unsigned i=0;i<sizeof(*this);++i) p[i]=0;
    }
    static bool field(const char* s,unsigned size,bool ascii=true) {
        if(!*s) return false;
        unsigned i=0;
        for(;i<size && s[i];++i) {
            unsigned char c=s[i];
            if(c<32 || c==127 || (ascii && c>126)) return false;
        }
        if(i==size) return false;
        for(;i<size;++i) if(s[i]) return false;
        return true;
    }
    unsigned crc32() const {
        const auto* bytes=(const unsigned char*)this;
        unsigned crc=~0u;
        for(unsigned i=0;i<sizeof(*this)-4;++i) {
            crc^=bytes[i];
            for(unsigned j=0;j<8;++j) crc=(crc>>1)^((crc&1)?0xedb88320u:0);
        }
        return ~crc;
    }
    void sign() { const unsigned crc=crc32(); for(unsigned i=0;i<4;++i) checksum[i]=(unsigned char)(crc>>(24-8*i)); }
    bool valid() const {
        if(magic[0]!='B'||magic[1]!='W'||magic[2]!='A'||magic[3]!='1') return false;
        const unsigned crc=crc32();
        for(unsigned i=0;i<4;++i) if(checksum[i]!=((crc>>(24-8*i))&255)) return false;
        if(!field(uid,sizeof uid)||!field(key,sizeof key)||!field(code,sizeof code)||
           !field(name,sizeof name,false)||!field(game,sizeof game)) return false;
        for(unsigned i=0;i<9;++i) if(game[i]!="Project+:"[i]) return false;
        for(unsigned i=9;i<41;++i)
            if(!(game[i]>='0' && game[i]<='9') && !(game[i]>='a' && game[i]<='f')) return false;
        unsigned n=0;
        while(code[n]>='A' && code[n]<='Z') ++n;
        if(n<2 || n>4 || code[n++]!='#' || code[n]<'1' || code[n]>'9') return false;
        unsigned first=n;
        while(code[n]>='0' && code[n]<='9') ++n;
        return !code[n] && n-first<=4;
    }
};
static_assert(sizeof(PlayerProfile)==440,"companion profile size");
void playerTick(unsigned ms);
}
