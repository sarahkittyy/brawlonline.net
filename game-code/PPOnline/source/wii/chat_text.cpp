#include "wii/chat_text.h"
namespace wii { namespace chattext {
namespace {
struct Range { unsigned first,last; };
const Range Removed[]={{0x00ad,0x00ad},{0x034f,0x034f},{0x061c,0x061c},{0x115f,0x1160},{0x17b4,0x17b5},{0x180b,0x180f},{0x200b,0x200f},
    {0x2028,0x202e},{0x2060,0x206f},{0x3164,0x3164},{0xfe00,0xfe0f},{0xfeff,0xfeff},{0xffa0,0xffa0},{0xfff0,0xfffb},{0xe000,0xf8ff},
    {0xfdd0,0xfdef},{0x1d173,0x1d17a},{0xe0000,0xe0fff},{0xf0000,0x10ffff}};
const Range Space[]={{0x20,0x20},{0xa0,0xa0},{0x1680,0x1680},{0x2000,0x200a},{0x202f,0x202f},{0x205f,0x205f},{0x3000,0x3000}};
const Range Combining[]={{0x0300,0x036f},{0x0483,0x0489},{0x0591,0x05bd},{0x0610,0x061a},{0x064b,0x065f},{0x0e31,0x0e3a},{0x0e47,0x0e4e},
    {0x1ab0,0x1aff},{0x1dc0,0x1dff},{0x20d0,0x20ff},{0x302a,0x302f},{0x3099,0x309a},{0xfe20,0xfe2f}};
template<unsigned N> bool in(const Range (&r)[N],unsigned cp) {
    for(unsigned i=0;i<N;++i) if(cp>=r[i].first && cp<=r[i].last) return true;
    return false;
}
bool removed(unsigned cp) { return cp<0x20 || (cp>=0x7f && cp<=0x9f) || (cp&0xfffe)==0xfffe || in(Removed,cp); }
bool tail(char c) { return (c&0xc0)==0x80; }
}
bool decode(const char* s,unsigned n,unsigned& pos,unsigned& cp) {
    if(pos>=n) return false;
    const unsigned c=(unsigned char)s[pos];
    if(c<0x80) { cp=c; ++pos; return true; }
    const unsigned more=(c&0xe0)==0xc0 ? 1 : (c&0xf0)==0xe0 ? 2 : (c&0xf8)==0xf0 ? 3 : 0;
    if(!more || n-pos<=more) return false;
    unsigned v=c&(0x3f>>more);
    for(unsigned i=1;i<=more;++i) {
        if(!tail(s[pos+i])) return false;
        v=v<<6|(s[pos+i]&0x3f);
    }
    if(v<(more==1?0x80u:more==2?0x800u:0x10000u) || v>0x10ffff || (v>=0xd800 && v<0xe000)) return false;
    cp=v; pos+=more+1;
    return true;
}
unsigned clean(char* out,unsigned cap,const char* s,unsigned n,unsigned points,unsigned bytes) {
    if(!cap) return 0;
    if(bytes>cap-1) bytes=cap-1;
    unsigned used=0,count=0,run=0,pos=0;
    bool space=false,full=false;
    out[0]=0;
    while(pos<n) {
        const unsigned from=pos; unsigned cp;
        if(!decode(s,n,pos,cp)) { out[0]=0; return 0; }               // the whole message
        if(full || removed(cp)) continue;
        if(in(Space,cp)) { space=used!=0; run=0; continue; }
        if(!in(Combining,cp)) run=0;
        else if(run>=2) continue;
        else ++run;
        const unsigned gap=space,size=pos-from;
        if(count+gap+1>points || used+gap+size>bytes) { full=true; continue; }
        if(space) { out[used++]=' '; ++count; space=false; }
        for(unsigned i=from;i<pos;++i) out[used++]=s[i];
        ++count;
    }
    out[used]=0;
    return used;
}
unsigned truncate(const char* s,unsigned n,unsigned points,unsigned bytes) {
    unsigned end=0;
    for(unsigned count=0;end<n && count<points;++count) {
        unsigned next=end+1;
        while(next<n && tail(s[next])) ++next;
        if(next>bytes) break;
        end=next;
    }
    return end;
}
unsigned points(const char* s,unsigned n) { unsigned c=0; for(unsigned i=0;i<n;++i) c+=!tail(s[i]); return c; }
unsigned wordRubout(const char* s,unsigned n,unsigned cursor) {
    unsigned i=cursor<n?cursor:n;
    while(i>0 && i<n && tail(s[i])) --i;
    auto before=[&](unsigned e)->unsigned {
        return e>=1 && s[e-1]==' ' ? 1 : e>=3 && s[e-3]=='\xe3' && s[e-2]=='\x80' && s[e-1]=='\x80' ? 3 : 0;
    };
    while(const unsigned k=before(i)) i-=k;
    while(i>0 && !before(i)) { --i; while(i>0 && tail(s[i])) --i; }
    return i;
}
} }
