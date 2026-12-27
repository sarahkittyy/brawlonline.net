#pragma once
// QR codes for the TV: byte mode, error correction M, versions 1 to 6 (41 x 41). The sign-in link takes version 3 (29 x 29).
// Used by the app (wii/app/signin.h) and the game's sign-in screen (chat_ui.cpp), so it needs no library.
#ifndef WII_QR_VERSIONS
#define WII_QR_VERSIONS 6                     // the largest one: a smaller one saves memory
#endif
namespace wii {
struct Qr {
    enum : int { MaxVersion=WII_QR_VERSIONS,MaxSize=MaxVersion*4+17 };
    int size;
    unsigned char dark[MaxSize][MaxSize],fixed[MaxSize][MaxSize];
};
namespace qr {
using Byte=unsigned char;
inline int positive(int v) { return v<0?-v:v; }
inline Byte mul(Byte x,Byte y) {
    unsigned z=0;
    for(int i=7;i>=0;--i) { z=(z<<1)^((z>>7)*0x11d); z^=((y>>i)&1)*x; }
    return Byte(z);
}
inline unsigned rawModules(int v) {
    unsigned r=unsigned((16*v+128)*v+64);
    if(v>=2) { int a=v/7+2; r-=unsigned((25*a-10)*a-55); if(v>=7) r-=36; }
    return r;
}
static const Byte eccPerBlockM[7]={0,10,16,26,18,24,16},blocksM[7]={0,1,1,1,2,2,4};
inline void set(Qr& q,int x,int y,bool d) { q.dark[y][x]=d; q.fixed[y][x]=1; }
inline bool mask(int m,int x,int y) {
    switch(m) {
    case 0: return (x+y)%2==0;            case 1: return y%2==0;
    case 2: return x%3==0;                case 3: return (x+y)%3==0;
    case 4: return (x/3+y/2)%2==0;        case 5: return x*y%2+x*y%3==0;
    case 6: return (x*y%2+x*y%3)%2==0;    default: return ((x+y)%2+x*y%3)%2==0;
    }
}
inline void format(Qr& q,int m) {
    const int data=0<<3|m;   // M = 00
    int rem=data;
    for(int i=0;i<10;++i) rem=(rem<<1)^((rem>>9)*0x537);
    const int bits=(data<<10|rem)^0x5412;
    auto bit=[&](int i) { return ((bits>>i)&1)!=0; };
    const int s=q.size;
    for(int i=0;i<=5;++i) set(q,8,i,bit(i));
    set(q,8,7,bit(6)); set(q,8,8,bit(7)); set(q,7,8,bit(8));
    for(int i=9;i<15;++i) set(q,14-i,8,bit(i));
    for(int i=0;i<8;++i) set(q,s-1-i,8,bit(i));
    for(int i=8;i<15;++i) set(q,8,s-15+i,bit(i));
    set(q,8,s-8,true);
}
inline long penalty(const Qr& q) {
    const int s=q.size;
    long p=0;
    for(int pass=0;pass<2;++pass) for(int a=0;a<s;++a) {
        int run=1;
        for(int b=1;b<=s;++b) {
            bool same=b<s && (pass?q.dark[b][a]==q.dark[b-1][a]:q.dark[a][b]==q.dark[a][b-1]);
            if(same) ++run;
            else { if(run>=5) p+=run-2; run=1; }
        }
        // 1:1:3:1:1 with four light on a side
        for(int b=0;b+6<s;++b) {
            auto d=[&](int k) { return pass?q.dark[b+k][a]:q.dark[a][b+k]; };
            if(d(0)&&!d(1)&&d(2)&&d(3)&&d(4)&&!d(5)&&d(6)) {
                bool before=true,after=true;
                for(int k=1;k<=4;++k) {
                    if(b-k>=0 && (pass?q.dark[b-k][a]:q.dark[a][b-k])) before=false;
                    if(b+6+k<s && (pass?q.dark[b+6+k][a]:q.dark[a][b+6+k])) after=false;
                }
                if(before||after) p+=40;
            }
        }
    }
    int darkCount=0;
    for(int y=0;y<s;++y) for(int x=0;x<s;++x) {
        darkCount+=q.dark[y][x];
        if(x+1<s && y+1<s && q.dark[y][x]==q.dark[y][x+1] && q.dark[y][x]==q.dark[y+1][x] && q.dark[y][x]==q.dark[y+1][x+1]) p+=3;
    }
    const int total=s*s;
    int k=0;
    while(positive(darkCount*20-total*10)>(k+1)*total) ++k;
    return p+k*10;
}
}
// False: the text does not fit the largest version.
inline bool qrEncode(const char* text,Qr& q) {
    using namespace qr;
    unsigned len=0;
    while(text[len]) ++len;
    int v=1;
    for(;v<=Qr::MaxVersion;++v) {
        unsigned cap=(rawModules(v)/8-eccPerBlockM[v]*blocksM[v])*8;
        if(4+8+8*len<=cap) break;
    }
    if(v>Qr::MaxVersion) return false;
    for(auto& row:q.dark) for(Byte& d:row) d=0;
    for(auto& row:q.fixed) for(Byte& f:row) f=0;
    q.size=v*4+17;
    const int s=q.size;
    // function patterns
    for(int i=0;i<s;++i) { set(q,6,i,i%2==0); set(q,i,6,i%2==0); }
    auto finder=[&](int cx,int cy) {
        for(int dy=-4;dy<=4;++dy) for(int dx=-4;dx<=4;++dx) {
            int d=positive(dx)>positive(dy)?positive(dx):positive(dy),x=cx+dx,y=cy+dy;
            if(x>=0 && x<s && y>=0 && y<s) set(q,x,y,d!=2 && d!=4);
        }
    };
    finder(3,3); finder(s-4,3); finder(3,s-4);
    if(v>=2) {
        int pos[2]={6,s-7};
        for(int i=0;i<2;++i) for(int j=0;j<2;++j) {
            if((i==0&&j==0)||(i==0&&j==1)||(i==1&&j==0)) continue;
            for(int dy=-2;dy<=2;++dy) for(int dx=-2;dx<=2;++dx) {
                int d=positive(dx)>positive(dy)?positive(dx):positive(dy);
                set(q,pos[i]+dx,pos[j]+dy,d!=1);
            }
        }
    }
    format(q,0);   // reserves the format areas; drawn again with the chosen mask
    // data codewords
    const unsigned raw=rawModules(v)/8,ecc=eccPerBlockM[v],blocks=blocksM[v],dataBytes=raw-ecc*blocks;
    Byte data[200]={},all[200]={};
    unsigned bitn=0;
    auto put=[&](unsigned val,int n) { for(int i=n-1;i>=0;--i) { if((val>>i)&1) data[bitn>>3]|=Byte(0x80>>(bitn&7)); ++bitn; } };
    put(4,4); put(len,8);
    for(unsigned i=0;i<len;++i) put(Byte(text[i]),8);
    const unsigned capBits=dataBytes*8;
    put(0,capBits-bitn<4?int(capBits-bitn):4);
    while(bitn%8) put(0,1);
    for(Byte pad=0xec;bitn<capBits;pad^=0xec^0x11) put(pad,8);
    // Reed-Solomon, per block, then interleaved
    Byte gen[30]={};
    gen[ecc-1]=1;
    Byte root=1;
    for(unsigned i=0;i<ecc;++i) {
        for(unsigned j=0;j<ecc;++j) { gen[j]=mul(gen[j],root); if(j+1<ecc) gen[j]^=gen[j+1]; }
        root=mul(root,0x02);
    }
    const unsigned shortBlocks=blocks-raw%blocks,shortLen=raw/blocks;
    Byte block[8][110];
    for(unsigned b=0,k=0;b<blocks;++b) {
        const unsigned dl=shortLen-ecc+(b<shortBlocks?0:1);
        Byte rem[30]={};
        for(unsigned i=0;i<dl;++i) {
            Byte f=data[k+i]^rem[0];
            for(unsigned j=0;j+1<ecc;++j) rem[j]=rem[j+1];
            rem[ecc-1]=0;
            for(unsigned j=0;j<ecc;++j) rem[j]^=mul(gen[j],f);
        }
        unsigned at=0;
        for(unsigned i=0;i<dl;++i) block[b][at++]=data[k+i];
        if(b<shortBlocks) block[b][at++]=0;
        for(unsigned i=0;i<ecc;++i) block[b][at++]=rem[i];
        k+=dl;
    }
    unsigned out=0;
    for(unsigned i=0;i<shortLen+1;++i) for(unsigned b=0;b<blocks;++b)
        if(i!=shortLen-ecc || b>=shortBlocks) all[out++]=block[b][i];
    // zigzag
    unsigned i=0;
    for(int right=s-1;right>=1;right-=2) {
        if(right==6) right=5;
        for(int vert=0;vert<s;++vert) for(int j=0;j<2;++j) {
            int x=right-j;
            bool up=((right+1)&2)==0;
            int y=up?s-1-vert:vert;
            if(!q.fixed[y][x] && i<out*8) { q.dark[y][x]=(all[i>>3]>>(7-(i&7)))&1; ++i; }
        }
    }
    // the mask with the least penalty
    int best=0; long bestScore=-1;
    for(int m=0;m<8;++m) {
        for(int y=0;y<s;++y) for(int x=0;x<s;++x) if(!q.fixed[y][x] && mask(m,x,y)) q.dark[y][x]^=1;
        format(q,m);
        long p=penalty(q);
        if(bestScore<0 || p<bestScore) { bestScore=p; best=m; }
        for(int y=0;y<s;++y) for(int x=0;x<s;++x) if(!q.fixed[y][x] && mask(m,x,y)) q.dark[y][x]^=1;
    }
    for(int y=0;y<s;++y) for(int x=0;x<s;++x) if(!q.fixed[y][x] && mask(best,x,y)) q.dark[y][x]^=1;
    format(q,best);
    return true;
}
}
