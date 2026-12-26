// Input suggestions: source/wii/suggest.cpp's lines and judge (integer, no root) against the PC's InputSuggest.cpp
// (0.2.64, float): every stick value, and 2,000,000 random triples. g++ -O2 suggest_parity.cpp && ./a.out
// 2026-12-20: 0 differences.
// The Wii's integer zones (suggest.cpp) against the PC's float ZonesOf (InputSuggest.cpp, 0.2.64), every stick value.
#include <cmath>
#include <cstdio>
#include <cstdint>
typedef uint8_t u8; typedef int8_t s8;
namespace pc {
constexpr int X_LINES[] = {28, 30, 32, 34, 37, 47, 59, 61, 68, 71, 73, 78, 83, 92};
constexpr int Y_UP[] = {28, 30, 54, 59, 62, 68, 71};
constexpr int Y_DOWN[] = {28, 37, 54, 59, 61, 64, 65, 66, 68, 69, 71, 73, 78};
template <size_t N> s8 LinesPassed(int v, const int (&lines)[N]) { int n = 0; for (const int l : lines) n += v >= l; return (s8)n; }
s8 XZone(int x) { return x >= 0 ? LinesPassed(x, X_LINES) : (s8)-LinesPassed(-x, X_LINES); }
s8 YZone(int y) { return y >= 0 ? LinesPassed(y, Y_UP) : (s8)-LinesPassed(-y, Y_DOWN); }
struct Zones { s8 x, y, c, cx, cy, cax, cay, l, r; };
Zones ZonesOf(const u8* pad) {
  Zones z{}; int x = (s8)pad[0x30]; int y = (s8)pad[0x31];
  if (x * x + y * y > 10000) { const float s = 100.0f / std::sqrt((float)(x * x + y * y)); x = (int)((float)x * s); y = (int)((float)y * s); }
  z.x = XZone(x); z.y = YZone(y);
  const int cx = (s8)pad[0x32]; const int cy = (s8)pad[0x33]; const int c2 = cx * cx + cy * cy;
  if (c2 > 2500) { const float k = 100.0f / std::sqrt((float)c2); const int mx = (int)((float)cx * k * 0.32f); const int my = (int)((float)cy * k * 0.32f);
    z.c = 1; z.cx = (s8)(mx >= X_LINES[0] ? 1 : mx <= -X_LINES[0] ? -1 : 0); z.cy = (s8)(my >= Y_UP[0] ? 1 : my <= -Y_DOWN[0] ? -1 : 0); }
  z.cax = (s8)(cx >= 51 ? 1 : cx <= -51 ? -1 : 0); z.cay = (s8)(cy >= 51 ? 1 : cy <= -51 ? -1 : 0);
  z.l = pad[0x34] >= 45; z.r = pad[0x35] >= 45; return z;
}
}
namespace wii {
using U=unsigned; using Byte=unsigned char;
const Byte XLines[]={28,30,32,34,37,47,59,61,68,71,73,78,83,92};
const Byte YUp[]={28,30,54,59,62,68,71};
const Byte YDown[]={28,37,54,59,61,64,65,66,68,69,71,73,78};
int zone(int v,int r2,const Byte* up,U nUp,const Byte* down,U nDown) {
    const int a=v<0?-v:v; const Byte* l=v<0?down:up; const U n=v<0?nDown:nUp; int k=0;
    for(U i=0;i<n;++i) k+=a*a*10000>=int(l[i])*l[i]*r2;
    return v<0?-k:k;
}
struct Zones { signed char x,y,c,cx,cy,cax,cay,l,r; };
Zones zonesOf(const Byte* pad) {
    Zones z={}; const int x=(signed char)pad[0x30],y=(signed char)pad[0x31];
    int r2=x*x+y*y; if(r2<10000) r2=10000;
    z.x=zone(x,r2,XLines,14,XLines,14); z.y=zone(y,r2,YUp,7,YDown,13);
    const int cx=(signed char)pad[0x32],cy=(signed char)pad[0x33],c2=cx*cx+cy*cy;
    if(c2>2500) { z.c=1; if(cx*cx*1024>=784*c2) z.cx=cx>0?1:-1; if(cy*cy*1024>=784*c2) z.cy=cy>0?1:-1; }
    z.cax=cx>=51?1:cx<=-51?-1:0; z.cay=cy>=51?1:cy<=-51?-1:0; z.l=pad[0x34]>=45; z.r=pad[0x35]>=45; return z;
}
}
int zt_main() {
  long main_diff=0, c_diff=0, n=0;
  for (int x=-128;x<128;++x) for (int y=-128;y<128;++y) {
    u8 p[64]={}; p[0x30]=(u8)x; p[0x31]=(u8)y; p[0x32]=(u8)x; p[0x33]=(u8)y;
    auto a=pc::ZonesOf(p); auto b=wii::zonesOf(p); ++n;
    if(a.x!=b.x||a.y!=b.y) { if(main_diff<8) printf("main x=%d y=%d pc %d,%d wii %d,%d\n",x,y,a.x,a.y,b.x,b.y); ++main_diff; }
    if(a.c!=b.c||a.cx!=b.cx||a.cy!=b.cy||a.cax!=b.cax||a.cay!=b.cay) { if(c_diff<8) printf("c x=%d y=%d pc %d %d,%d wii %d %d,%d\n",x,y,a.c,a.cx,a.cy,b.c,b.cx,b.cy); ++c_diff; }
  }
  printf("stick values %ld: main stick zones differ %ld, C-stick zones differ %ld\n",n,main_diff,c_diff); return 0;
}

#include <random>
namespace pc { bool AxisWorse(int p,int s,int r){ if(s==r) return false; if(p==r||(s>r)!=(p>r)) return true; return std::abs(s-r)>std::abs(p-r);}
uint16_t Buttons(const u8* pad){return (uint16_t)(((pad[2]&0x1F)<<8)|(pad[3]&0x7F));}
unsigned WorseCost(const u8* previous,const u8* suggested,const u8* real){
 const uint16_t pw=Buttons(previous)^Buttons(real), sw=Buttons(suggested)^Buttons(real);
 if(sw&~pw) return 3; if(sw!=pw) return 0;
 const Zones p=ZonesOf(previous),s=ZonesOf(suggested),r=ZonesOf(real);
 return (AxisWorse(p.x,s.x,r.x)||AxisWorse(p.y,s.y,r.y)||AxisWorse(p.c,s.c,r.c)||AxisWorse(p.cx,s.cx,r.cx)||AxisWorse(p.cy,s.cy,r.cy)||AxisWorse(p.cax,s.cax,r.cax)||AxisWorse(p.cay,s.cay,r.cay)||AxisWorse(p.l,s.l,r.l)||AxisWorse(p.r,s.r,r.r))?1:0;}
bool Meaningful(const u8* a,const u8* b){ auto x=ZonesOf(a),y=ZonesOf(b); return Buttons(a)!=Buttons(b)||x.x!=y.x||x.y!=y.y||x.c!=y.c||x.cx!=y.cx||x.cy!=y.cy||x.cax!=y.cax||x.cay!=y.cay||x.l!=y.l||x.r!=y.r;}
}
namespace wii {
U buttons(const Byte* p) { return ((p[2]&0x1F)<<8)|(p[3]&0x7F); }
bool meaningful(const Byte* a,const Byte* b) { if(buttons(a)!=buttons(b)) return true; const Zones p=zonesOf(a),q=zonesOf(b); for(U i=0;i<sizeof p;++i) if((&p.x)[i]!=(&q.x)[i]) return true; return false; }
unsigned worseCost(const Byte* previous,const Byte* suggested,const Byte* real) {
    const U pw=buttons(previous)^buttons(real),sw=buttons(suggested)^buttons(real);
    if(sw&~pw) return 3; if(sw!=pw) return 0;
    const Zones p=zonesOf(previous),s=zonesOf(suggested),r=zonesOf(real);
    const signed char *a=&p.x,*b=&s.x,*c=&r.x;
    for(U i=0;i<sizeof p;++i) { if(b[i]==c[i]) continue; if(a[i]==c[i] || (b[i]>c[i])!=(a[i]>c[i])) return 1;
        const int sd=b[i]>c[i]?b[i]-c[i]:c[i]-b[i],pd=a[i]>c[i]?a[i]-c[i]:c[i]-a[i]; if(sd>pd) return 1; }
    return 0;
}}
int main(){ zt_main(); std::mt19937 g(7); long dc=0,dm=0,n=2000000;
 for(long i=0;i<n;++i){ u8 a[64]={},b[64]={},c[64]={}; u8* v[3]={a,b,c};
  for(auto* p:v){ p[2]=g()&0x1F; p[3]=g()&0x7F; for(int k=0x30;k<0x36;++k) p[k]=(g()%3==0)?0:(u8)g(); }
  if(g()%2) { b[2]=a[2]; b[3]=a[3]; } if(g()%2) { c[2]=a[2]; c[3]=a[3]; }
  if(pc::WorseCost(a,b,c)!=wii::worseCost(a,b,c)) ++dc; if(pc::Meaningful(a,b)!=wii::meaningful(a,b)) ++dm; }
 printf("random triples %ld: judge differs %ld, meaningful differs %ld\n",n,dc,dm); }
