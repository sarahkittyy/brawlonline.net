#pragma once
// P+ Code Menu key, following Sarahkittyy's CodeMenuValueLines and
// AppendCodeMenuValues. The 64 KiB guest range is read only.
namespace wii {
struct MenuKey {
    using Byte=unsigned char;
    // Mirror PeerData::DamageGaugeSetupKey for a singles setup. Never
    // mutate the live mode or rules. Teams use a different key layout.
    static void normalizeSingles(Byte (&key)[133]) {
        key[3]|=0x02;
        key[112]=0;
    }
    static unsigned word(const Byte* b) {
        return unsigned(b[0])<<24 | unsigned(b[1])<<16 | unsigned(b[2])<<8 | b[3];
    }
    static bool starts(const Byte* p,unsigned n,const char* s) {
        for(unsigned i=0;s[i];++i) if(i>=n || p[i]!=s[i]) return false;
        return true;
    }
    static int read(const Byte* m,Byte* out,unsigned cap) {
        const unsigned base=0x804e0000,end=65536-32;
        unsigned at=word(m+4)-base,n=0;
        if(at<64 || at>=end || at%4 || m[at] || m[at+1]) return 0;
        while(at<end) {
            if(!m[at] && !m[at+1]) at+=20;
            if(at>=end) break;
            const Byte* p=m+at;
            unsigned size=p[0]*256+p[1], type=p[2], text=p[5]*256+p[6];
            if(size<8 || size%4 || type>8 || at+size>65536) break;
            at+=size;
            if(type>2 || size<32 || size>4096 || text<28 || text>=size) continue;
            if(type==0 ? word(p+24)-base>=65536 : text!=32) continue;
            unsigned first=p[text]|32;
            if(first<'a' || first>'z') continue;
            unsigned i=text;
            while(i<size && p[i]>=32 && p[i]<127 && p[i]!='%' &&
                  !starts(p+i,size-i,"Character Select")) ++i;
            if(i==size || p[i]!='%') continue;
            if(cap-n<4) return -1;
            const Byte volume[4]={0x42,0x48,0,0};
            const Byte* v=starts(p+text,i-text,"Volume Ratio:") ? volume :
                p+(starts(p+text,i-text,"Autoskip Results Screen:") ? 16 : 8);
            for(unsigned j=0;j<4;++j) out[n++]=v[j];
        }
        return int(n);
    }
};
}
