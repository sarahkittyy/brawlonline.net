#include "wii/json.h"
namespace wii {
namespace {
bool blank(char c) { return c==' ' || c=='\n' || c=='\r' || c=='\t'; }
bool digit(char c) { return c>='0' && c<='9'; }
int hex(char h) {
    if(digit(h)) return h-'0';
    h|=32;
    return h>='a' && h<='f' ? h-'a'+10 : -1;
}
struct Check {
    const char *p,*end;
    void ws() { while(p<end && blank(*p)) ++p; }
    bool eat(char c) { if(p==end || *p!=c) return false; ++p; return true; }
    bool word(const char* s) { for(;*s;++s) if(!eat(*s)) return false; return true; }
    bool digits() { const char* a=p; while(p<end && digit(*p)) ++p; return p!=a; }
    bool string() {
        if(!eat('"')) return false;
        while(p<end) {
            unsigned char c=*p++;
            if(c=='"') return true;
            if(c<32) return false;
            if(c!='\\') continue;
            if(p==end) return false;
            char e=*p++;
            if(e=='u') {
                for(int i=0;i<4;++i) if(p==end || hex(*p++)<0) return false;
            } else {
                const char* ok="\"\\/bfnrt";
                while(*ok && *ok!=e) ++ok;
                if(!*ok) return false;
            }
        }
        return false;
    }
    bool value(unsigned depth) {
        ws();
        if(p==end) return false;
        char c=*p;
        if(c=='"') return string();
        if(c=='{' || c=='[') {
            if(!depth) return false;
            ++p; ws();
            const char close=c=='{'?'}':']';
            if(eat(close)) return true;
            do {
                ws();
                if(c=='{') { if(!string()) return false; ws(); if(!eat(':')) return false; }
                if(!value(depth-1)) return false;
                ws();
            } while(eat(','));
            return eat(close);
        }
        if(c=='t') return word("true");
        if(c=='f') return word("false");
        if(c=='n') return word("null");
        eat('-');
        if(!eat('0') && !digits()) return false;
        if(eat('.') && !digits()) return false;
        if(p<end && (*p|32)=='e') { ++p; if(!eat('+')) eat('-'); if(!digits()) return false; }
        return true;
    }
};
// The end of the (already checked) value at p.
const char* past(const char* p,const char* end) {
    unsigned depth=0;
    bool quoted=false;
    for(;p<end;++p) {
        const char c=*p;
        if(quoted) { if(c=='\\') ++p; else if(c=='"') { quoted=false; if(!depth) return p+1; } continue; }
        if(c=='"') quoted=true;
        else if(c=='{' || c=='[') ++depth;
        else if(c=='}' || c==']') { if(!depth) return p; if(!--depth) return p+1; }
        else if(!depth && (c==',' || blank(c))) return p;
    }
    return end;
}
const char* skip(const char* p,const char* end) { while(p<end && blank(*p)) ++p; return p; }
unsigned utf8(unsigned cp,char* o) {
    if(cp<0x80) { o[0]=char(cp); return 1; }
    if(cp<0x800) { o[0]=char(0xc0|cp>>6); o[1]=char(0x80|(cp&63)); return 2; }
    if(cp<0x10000) { o[0]=char(0xe0|cp>>12); o[1]=char(0x80|((cp>>6)&63)); o[2]=char(0x80|(cp&63)); return 3; }
    o[0]=char(0xf0|cp>>18); o[1]=char(0x80|((cp>>12)&63)); o[2]=char(0x80|((cp>>6)&63)); o[3]=char(0x80|(cp&63));
    return 4;
}
// One character of UTF-8, 0xFFFD for bytes that are none.
unsigned decode(const char*& p,const char* end) {
    const unsigned c=(unsigned char)*p++;
    if(c<0x80) return c;
    const unsigned n=c>=0xf0 && c<0xf5 ? 3 : c>=0xe0 ? 2 : c>=0xc2 ? 1 : 0;
    if(!n || c>=0xf5 || unsigned(end-p)<n) return 0xfffd;
    unsigned cp=c&(0x3f>>n);
    for(unsigned i=0;i<n;++i) {
        if((p[i]&0xc0)!=0x80) return 0xfffd;
        cp=cp<<6|(p[i]&63);
    }
    p+=n;
    return (n==2 && (cp<0x800 || (cp>=0xd800 && cp<0xe000))) || (n==3 && (cp<0x10000 || cp>0x10ffff)) ? 0xfffd : cp;
}
bool hidden(unsigned cp) {     // control, line and bidi characters
    return cp<0x20 || (cp>=0x7f && cp<0xa0) || cp==0x2028 || cp==0x2029;
}
}
bool parseJson(const char* text,unsigned n,Json& root,unsigned depth) {
    root=Json{};
    if(!text || !n) return false;
    Check c={text,text+n};
    c.ws();
    const char* start=c.p;
    if(!c.value(depth)) return false;
    const char* stop=c.p;
    c.ws();
    if(c.p!=c.end) return false;
    root.p=start; root.end=stop;
    return true;
}
Json Json::at(const char* key) const {
    Json found;
    if(!object()) return found;
    const char* q=skip(p+1,end);
    while(q<end && *q=='"') {
        const char* name=q+1;
        const char* stop=past(q,end);
        const char* k=key;
        while(name<stop-1 && *k && *name==*k) { ++name; ++k; }
        const bool hit=!*k && name==stop-1;
        q=skip(stop,end);
        q=skip(q+1,end);                                  // the colon
        const char* v=q;
        q=past(q,end);
        if(hit) { found.p=v; found.end=q; }
        q=skip(q,end);
        if(q>=end || *q!=',') break;
        q=skip(q+1,end);
    }
    return found;
}
Json Json::first() const {
    Json e;
    if(!array()) return e;
    const char* q=skip(p+1,end);
    if(q>=end || *q==']') return e;
    e.p=q; e.end=past(q,end);
    return e;
}
Json Json::next(Json entry) const {
    Json e;
    if(!array() || !entry) return e;
    const char* q=skip(entry.end,end);
    if(q>=end || *q!=',') return e;
    q=skip(q+1,end);
    e.p=q; e.end=past(q,end);
    return e;
}
unsigned Json::size() const {
    unsigned n=0;
    for(Json e=first();e;e=next(e)) ++n;
    return n;
}
bool Json::flag(bool fallback) const { return isFlag() ? *p=='t' : fallback; }
bool Json::number(long long lo,long long hi,long long& out) const {
    if(!p || !(digit(*p) || *p=='-')) return false;
    const char* q=p;
    const bool minus=*q=='-';
    if(minus) ++q;
    long long v=0;
    for(;q<end && digit(*q);++q) { if(v>922337203685477579ll) return false; v=v*10+(*q-'0'); }
    if(q<end && *q=='.') for(++q;q<end && digit(*q);++q) if(*q!='0') return false;    // 3.0 is 3
    if(q!=end) return false;
    if(minus) v=-v;
    if(v<lo || v>hi) return false;
    out=v;
    return true;
}
bool Json::decimal(double& out) const {
    if(!p || !(digit(*p) || *p=='-')) return false;
    const char* q=p;
    const bool minus=*q=='-';
    if(minus) ++q;
    double v=0;
    for(;q<end && digit(*q);++q) v=v*10+(*q-'0');
    int scale=0;
    if(q<end && *q=='.') for(++q;q<end && digit(*q);++q) { v=v*10+(*q-'0'); --scale; }
    if(q<end && (*q|32)=='e') {
        ++q;
        bool neg=false;
        if(q<end && (*q=='+' || *q=='-')) neg=*q++=='-';
        int x=0;
        for(;q<end && digit(*q);++q) if(x<1000) x=x*10+(*q-'0');
        scale+=neg?-x:x;
    }
    if(scale>300 || scale<-600) return false;
    double ten=1;
    for(int i=scale<0?-scale:scale;i;--i) ten*=10;
    v=scale<0?v/ten:v*ten;
    if(!(v<1e300)) return false;
    out=minus?-v:v;
    return true;
}
unsigned Json::text(char* out,unsigned cap) const {
    if(!cap) return 0;
    out[0]=0;
    if(!string()) return 0;
    const char *q=p+1,*stop=end-1;
    unsigned n=0;
    while(q<stop) {
        unsigned cp;
        if(*q!='\\') cp=decode(q,stop);
        else {
            const char e=q[1];
            q+=2;
            if(e!='u') cp=e=='"'||e=='\\'||e=='/' ? (unsigned char)e : 0;
            else {
                cp=hex(q[0])<<12|hex(q[1])<<8|hex(q[2])<<4|hex(q[3]);
                q+=4;
                if(cp>=0xd800 && cp<0xdc00 && stop-q>=6 && q[0]=='\\' && q[1]=='u') {
                    const unsigned lo=hex(q[2])<<12|hex(q[3])<<8|hex(q[4])<<4|hex(q[5]);
                    if(lo>=0xdc00 && lo<0xe000) { cp=0x10000+((cp-0xd800)<<10)+(lo-0xdc00); q+=6; }
                }
                if(cp>=0xd800 && cp<0xe000) cp=0xfffd;
            }
        }
        if(hidden(cp)) continue;
        char ch[4];
        const unsigned k=utf8(cp,ch);
        if(n+k>=cap) break;
        for(unsigned i=0;i<k;++i) out[n++]=ch[i];
    }
    out[n]=0;
    return n;
}
bool Json::is(const char* s) const {
    if(!string()) return false;
    const char* q=p+1;
    while(q<end-1 && *s && *q==*s) { ++q; ++s; }
    return !*s && q==end-1;
}
JsonOut& JsonOut::text(const char* s) {
    sep();
    put('"');
    for(;*s;++s) {
        const unsigned char c=*s;
        if(c<32) { raw("\\u00"); put("0123456789abcdef"[c>>4]); put("0123456789abcdef"[c&15]); }
        else { if(c=='"' || c=='\\') put('\\'); put(char(c)); }
    }
    put('"');
    return *this;
}
JsonOut& JsonOut::num(long long v) {
    sep();
    char d[20]; unsigned i=0;
    unsigned long long u=v<0?0ull-(unsigned long long)v:(unsigned long long)v;
    if(v<0) put('-');
    if(u>>32) {   // no 64-bit division helper in the game's runtime
        unsigned hi=unsigned(u>>32),lo=unsigned(u);
        do {
            unsigned r=hi%10; hi/=10;
            unsigned a=(r<<16)|(lo>>16); r=a%10; a/=10;
            unsigned b=(r<<16)|(lo&0xffff); r=b%10; b/=10;
            lo=(a<<16)|b;
            d[i++]=char('0'+r);
        } while(hi|lo);
    } else { unsigned x=unsigned(u); do { d[i++]=char('0'+x%10); x/=10; } while(x); }
    while(i) put(d[--i]);
    return *this;
}
unsigned length(const char* s) { unsigned n=0; while(s && s[n]) ++n; return n; }
bool same(const char* a,const char* b) { while(*a && *a==*b) { ++a; ++b; } return *a==*b; }
void copyText(char* dst,unsigned cap,const char* src) { if(cap) Line(dst,cap).add(src); }
Line& Line::add(const char* t) {
    while(*t) {
        unsigned k=1;
        while((t[k]&0xc0)==0x80) ++k;
        if(n+k>=cap) break;
        while(k--) s[n++]=*t++;
    }
    s[n]=0;
    return *this;
}
Line& Line::num(long long v) {
    char d[24];
    JsonOut o(d,sizeof d);
    o.num(v); o.ok();
    return add(d);
}
void toUnits(unsigned short* dst,unsigned units,const char* s) {
    unsigned n=0;
    const char* end=s+length(s);
    while(s<end && n+1<units) {
        unsigned cp=decode(s,end);
        if(cp>0xffff || cp==0xfffd || hidden(cp) || (cp>=0x202a && cp<=0x202e) || (cp>=0x2066 && cp<=0x2069) || cp==0xfeff) cp='?';
        dst[n++]=(unsigned short)cp;
    }
    while(n<units) dst[n++]=0;
}
}
