#pragma once
// Sign in without a PC: the parts that do not touch the Wii (host tests: test_signin.cpp).
// The phone's form, the pairing code, Brawl Online's JSON answers, HTTP heads, the bo-player.bin
// profile (companion/wii_account.py encode) and the QR code on the TV.
// Nothing here keeps a password or a session token: the caller owns and clears every buffer.
#include <stdint.h>
#include <string.h>
#include <stdio.h>
#include <stdlib.h>
#include "wii/qr.h"
namespace signin {
using Byte=unsigned char;
using wii::Qr;
using wii::qrEncode;
inline void wipe(void* p,unsigned n) { auto b=(volatile Byte*)p; while(n--) *b++=0; }

// ---- the pairing code: 6 letters and digits a phone keyboard and a TV both show without doubt (no 0/O, 1/I/L)
static const char codeAlphabet[]="ABCDEFGHJKMNPQRSTUVWXYZ23456789";   // 31: a byte modulo 31 is near even
inline void makeCode(const Byte* seed,unsigned n,char out[7]) {
    for(unsigned i=0;i<6;++i) out[i]=codeAlphabet[(n?seed[i%n]:0)%31];
    out[6]=0;
}
// What the player typed or the link carried: case, spaces and dashes do not count. Constant time over the 6.
inline bool codeMatches(const char* given,const char* expected) {
    if(!given || !expected || strlen(expected)!=6) return false;
    char norm[7]={};
    unsigned n=0;
    for(const char* s=given;*s && n<7;++s) {
        char c=*s;
        if(c==' ' || c=='-') continue;
        if(c>='a' && c<='z') c-='a'-'A';
        norm[n<6?n:6]=c; ++n;
    }
    if(n!=6) return false;
    unsigned diff=0;
    for(unsigned i=0;i<6;++i) diff|=unsigned(norm[i]^expected[i]);
    return !diff;
}

// ---- application/x-www-form-urlencoded (the phone's POST) and the query of a GET
inline int hexval(char c) { return c>='0'&&c<='9'?c-'0':c>='a'&&c<='f'?c-'a'+10:c>='A'&&c<='F'?c-'A'+10:-1; }
// One value, decoded. False: missing, damaged or longer than cap-1 (then out is empty).
inline bool validPhoneEmail(const char* text) {
    if(!text || !*text) return false;
    const char* at=nullptr;
    for(const char* x=text;*x;++x) {
        if((unsigned char)*x<=32 || (unsigned char)*x>=127) return false;
        if(*x=='@') { if(at || x==text) return false; at=x; }
    }
    return at && at[1] && at[1]!='.' && text[strlen(text)-1]!='.';
}
inline bool formField(const char* body,unsigned n,const char* name,char* out,unsigned cap) {
    if(!cap) return false;
    out[0]=0;
    const unsigned len=strlen(name);
    for(unsigned at=0;at<=n;) {
        unsigned end=at;
        while(end<n && body[end]!='&') ++end;
        if(end-at>len && !memcmp(body+at,name,len) && body[at+len]=='=') {
            unsigned k=0;
            for(unsigned i=at+len+1;i<end;++i) {
                char c=body[i];
                if(c=='+') c=' ';
                else if(c=='%') {
                    if(i+2>=end) { wipe(out,cap); return false; }
                    int h=hexval(body[i+1]),l=hexval(body[i+2]);
                    if(h<0 || l<0) { wipe(out,cap); return false; }
                    c=char(h*16+l); i+=2;
                }
                if(k+1>=cap || c==0) { wipe(out,cap); return false; }
                out[k++]=c;
            }
            out[k]=0;
            return true;
        }
        at=end+1;
    }
    return false;
}

// ---- HTTP requests the Wii's small server takes: a GET for the form, a POST with it
struct Request {
    char method[8],path[48],query[64];
    unsigned head,length;   // bytes of the head with its blank line; Content-Length
};
// 1: a whole head is in buf (body may still follow), 0: read more, -1: refuse (too big, not HTTP/1.x, bad length)
inline int parseRequest(const char* buf,unsigned n,Request& r,unsigned maxBody) {
    memset(&r,0,sizeof r);
    unsigned end=0;
    for(unsigned i=3;i<n;++i) if(buf[i-3]=='\r' && buf[i-2]=='\n' && buf[i-1]=='\r' && buf[i]=='\n') { end=i+1; break; }
    if(!end) return n>=2048?-1:0;
    unsigned i=0,k=0;
    while(i<end && buf[i]>='A' && buf[i]<='Z' && k<sizeof r.method-1) r.method[k++]=buf[i++];
    if(!k || buf[i++]!=' ') return -1;
    k=0;
    while(i<end && buf[i]!=' ' && buf[i]!='?') { if(k>=sizeof r.path-1) return -1; r.path[k++]=buf[i++]; }
    if(buf[i]=='?') {
        ++i; k=0;
        while(i<end && buf[i]!=' ') { if(k<sizeof r.query-1) r.query[k++]=buf[i]; ++i; }
    }
    if(r.path[0]!='/' || i+9>end || memcmp(buf+i," HTTP/1.",8)) return -1;
    // Content-Length, case blind, once
    bool seen=false;
    for(unsigned line=i;line<end;) {
        unsigned e=line;
        while(e<end && buf[e]!='\n') ++e;
        static const char key[]="content-length:";
        if(e-line>15) {
            bool same=true;
            for(unsigned j=0;j<15 && same;++j) { char c=buf[line+j]; if(c>='A'&&c<='Z') c+=32; same=c==key[j]; }
            if(same) {
                if(seen) return -1;
                seen=true;
                unsigned v=0,j=line+15,digits=0;
                while(j<e && buf[j]==' ') ++j;
                while(j<e && buf[j]>='0' && buf[j]<='9') { v=v*10+unsigned(buf[j]-'0'); if(++digits>6) return -1; ++j; }
                if(!digits) return -1;
                r.length=v;
            }
        }
        line=e+1;
    }
    if(r.length>maxBody) return -1;
    if(!strcmp(r.method,"POST") && !seen) return -1;
    r.head=end;
    return 1;
}

// ---- HTTP answers from Brawl Online (the whole answer, Connection: close)
struct Answer { int status; const char* body; unsigned length; };
// Splits head and body, undoes chunked transfer in place. False: not an HTTP answer this can read.
inline bool parseAnswer(char* buf,unsigned n,Answer& a) {
    a={0,nullptr,0};
    if(n<12 || memcmp(buf,"HTTP/1.",7) || buf[8]!=' ') return false;
    int s=0;
    for(unsigned i=9;i<12;++i) { if(buf[i]<'0'||buf[i]>'9') return false; s=s*10+(buf[i]-'0'); }
    unsigned end=0;
    for(unsigned i=3;i<n;++i) if(buf[i-3]=='\r' && buf[i-2]=='\n' && buf[i-1]=='\r' && buf[i]=='\n') { end=i+1; break; }
    if(!end) return false;
    bool chunked=false; long length=-1;
    for(unsigned line=0;line<end;) {
        unsigned e=line;
        while(e<end && buf[e]!='\n') ++e;
        char low[40]={};
        for(unsigned j=0;j<39 && line+j<e;++j) { char c=buf[line+j]; low[j]=c>='A'&&c<='Z'?char(c+32):c; }
        if(!strncmp(low,"transfer-encoding:",18) && strstr(low,"chunked")) chunked=true;
        if(!strncmp(low,"content-length:",15)) {
            length=0;
            for(unsigned j=line+15;j<e;++j) if(buf[j]>='0'&&buf[j]<='9') { length=length*10+(buf[j]-'0'); if(length>1<<24) return false; }
        }
        line=e+1;
    }
    char* body=buf+end;
    unsigned have=n-end;
    if(chunked) {
        unsigned in=0,out=0;
        for(;;) {
            unsigned size=0,digits=0;
            while(in<have && hexval(body[in])>=0) { size=size*16+unsigned(hexval(body[in++])); if(++digits>6) return false; }
            if(!digits) return false;
            while(in<have && body[in]!='\n') ++in;
            if(in>=have) return false;
            ++in;
            if(!size) break;
            if(size>have-in) return false;
            memmove(body+out,body+in,size);
            out+=size; in+=size;
            if(in+2>have || body[in]!='\r' || body[in+1]!='\n') return false;
            in+=2;
        }
        have=out;
    } else if(length>=0) {
        if(unsigned(length)>have) return false;
        have=unsigned(length);
    }
    a.status=s; a.body=body; a.length=have;
    return true;
}

// ---- JSON: what the accounts service sends (serde_json): objects, arrays, strings, numbers, true/false/null
struct Json {
    const char* s; unsigned n,i;
    void ws() { while(i<n && (s[i]==' '||s[i]=='\n'||s[i]=='\r'||s[i]=='\t')) ++i; }
    // A string at i into out (UTF-8, at most cap-1 bytes); out may be null to skip it.
    bool str(char* out,unsigned cap) {
        if(i>=n || s[i]!='"') return false;
        ++i;
        unsigned k=0;
        auto put=[&](unsigned c)->bool {
            Byte b[4]; unsigned m;
            if(c<0x80) { b[0]=Byte(c); m=1; }
            else if(c<0x800) { b[0]=Byte(0xc0|c>>6); b[1]=Byte(0x80|(c&63)); m=2; }
            else if(c<0x10000) { b[0]=Byte(0xe0|c>>12); b[1]=Byte(0x80|(c>>6&63)); b[2]=Byte(0x80|(c&63)); m=3; }
            else { b[0]=Byte(0xf0|c>>18); b[1]=Byte(0x80|(c>>12&63)); b[2]=Byte(0x80|(c>>6&63)); b[3]=Byte(0x80|(c&63)); m=4; }
            if(!out) return true;
            if(k+m>=cap) return false;
            memcpy(out+k,b,m); k+=m; return true;
        };
        while(i<n && s[i]!='"') {
            unsigned c=Byte(s[i++]);
            if(c<0x20) return false;
            if(c=='\\') {
                if(i>=n) return false;
                char e=s[i++];
                if(e=='u') {
                    auto hex4=[&](unsigned& v)->bool {
                        if(i+4>n) return false;
                        v=0;
                        for(int j=0;j<4;++j) { int h=hexval(s[i++]); if(h<0) return false; v=v*16+unsigned(h); }
                        return true;
                    };
                    if(!hex4(c)) return false;
                    if(c>=0xd800 && c<0xdc00) {
                        unsigned lo;
                        if(i+2>n || s[i]!='\\' || s[i+1]!='u') return false;
                        i+=2;
                        if(!hex4(lo) || lo<0xdc00 || lo>=0xe000) return false;
                        c=0x10000+((c-0xd800)<<10)+(lo-0xdc00);
                    } else if(c>=0xdc00 && c<0xe000) return false;
                    if(!c) return false;
                } else {
                    static const char from[]="\"\\/bfnrt",to[]="\"\\/\b\f\n\r\t";
                    const char* p=strchr(from,e);
                    if(!p || !e) return false;
                    c=Byte(to[p-from]);
                }
                if(!put(c)) return false;
            } else {
                if(out) { if(k+1>=cap) return false; out[k++]=char(c); }
            }
        }
        if(i>=n) return false;
        ++i;
        if(out) out[k]=0;
        return true;
    }
    bool value(int depth=0) {
        ws();
        if(i>=n || depth>16) return false;
        char c=s[i];
        if(c=='"') return str(nullptr,0);
        if(c=='{' || c=='[') {
            const char close=c=='{'?'}':']';
            ++i; ws();
            if(i<n && s[i]==close) { ++i; return true; }
            for(;;) {
                if(close=='}') { ws(); if(!str(nullptr,0)) return false; ws(); if(i>=n || s[i++]!=':') return false; }
                if(!value(depth+1)) return false;
                ws();
                if(i>=n) return false;
                if(s[i]==',') { ++i; continue; }
                if(s[i]==close) { ++i; return true; }
                return false;
            }
        }
        unsigned start=i;
        while(i<n && (s[i]=='-'||s[i]=='+'||s[i]=='.'||s[i]=='e'||s[i]=='E'||(s[i]>='0'&&s[i]<='9')||(s[i]>='a'&&s[i]<='z'))) ++i;
        return i>start;
    }
    // In the object at i, move to the value of `key` (top level of that object). False: absent or damaged.
    bool find(const char* key) {
        ws();
        if(i>=n || s[i]!='{') return false;
        ++i;
        for(;;) {
            ws();
            if(i<n && s[i]=='}') return false;
            char k[40];
            unsigned save=i;
            if(!str(k,sizeof k)) { i=save; if(!str(nullptr,0)) return false; k[0]=0; }
            ws();
            if(i>=n || s[i++]!=':') return false;
            ws();
            if(!strcmp(k,key)) return true;
            if(!value()) return false;
            ws();
            if(i<n && s[i]==',') { ++i; continue; }
            return false;
        }
    }
};
// A string at "a" or "a.b" of a JSON object. The whole text must be one valid value.
inline bool jsonString(const char* text,unsigned n,const char* path,char* out,unsigned cap) {
    if(cap) out[0]=0;
    Json check{text,n,0};
    if(!check.value()) return false;
    check.ws();
    if(check.i!=n) return false;
    Json j{text,n,0};
    char part[40];
    for(const char* p=path;;) {
        const char* dot=strchr(p,'.');
        unsigned len=dot?unsigned(dot-p):unsigned(strlen(p));
        if(len>=sizeof part) return false;
        memcpy(part,p,len); part[len]=0;
        if(!j.find(part)) return false;
        if(!dot) break;
        p=dot+1;
    }
    j.ws();
    if(j.i>=n || text[j.i]!='"') return false;
    const bool ok=j.str(out,cap);
    if(!ok) wipe(out,cap);   // never half a value (a token cut short is no token)
    return ok;
}
// Into a JSON string literal's inside. 0: does not fit.
inline unsigned jsonEscape(const char* in,char* out,unsigned cap) {
    unsigned k=0;
    for(;*in;++in) {
        Byte c=Byte(*in);
        char tmp[8]; unsigned m;
        if(c=='"' || c=='\\') { tmp[0]='\\'; tmp[1]=char(c); m=2; }
        else if(c<0x20) { snprintf(tmp,sizeof tmp,"\\u%04x",c); m=6; }
        else { tmp[0]=char(c); m=1; }
        if(k+m>=cap) { wipe(out,cap); return 0; }
        memcpy(out+k,tmp,m); k+=m;
    }
    out[k]=0;
    return k;
}
// For the phone's page: <, >, &, " and ' as entities. 0: does not fit.
inline unsigned htmlEscape(const char* in,char* out,unsigned cap) {
    unsigned k=0;
    for(;*in;++in) {
        const char* e=*in=='<'?"&lt;":*in=='>'?"&gt;":*in=='&'?"&amp;":*in=='"'?"&quot;":*in=='\''?"&#39;":nullptr;
        unsigned m=e?unsigned(strlen(e)):1;
        if(k+m>=cap) { out[0]=0; return 0; }
        if(e) memcpy(out+k,e,m); else out[k]=*in;
        k+=m;
    }
    out[k]=0;
    return k;
}

// ---- What a sign-in answer means for the player: Brawl Online's own message where it sent one.
// {"error":{"code":"...","message":"..."}}: 401 bad_credentials "Wrong email or password", 429 rate_limited
// "Too many attempts. Try again in N s.", 409 not_activated "Verify your email and pick a connect code first".
inline void errorText(int status,const char* body,unsigned n,char* out,unsigned cap) {
    if(!cap) return;
    char message[120];
    if(body && jsonString(body,n,"error.message",message,sizeof message) && message[0]) {
        unsigned k=0;
        for(const char* p=message;*p && k+1<cap;++p) out[k++]=(*p>=32 && *p<127)?*p:' ';
        out[k]=0;
        return;
    }
    snprintf(out,cap,status==401?"Wrong email or password":status==429?"Too many attempts. Try again later.":
        status==409?"Verify your email and pick a connect code first":
        status>=500?"Brawl Online is busy. Try again later.":"Brawl Online declined the sign-in (%d).",status);
}

// ---- bo-player.bin: exactly companion/wii_account.py encode ("BWA1", uid 64, playKey 256, code 9, name 61, game 42, CRC-32)
enum : unsigned { ProfileSize=440 };
struct UserJson { char uid[64],playKey[256],connectCode[9],displayName[61]; };
inline unsigned crc32(const Byte* p,unsigned n) {
    unsigned crc=~0u;
    for(unsigned i=0;i<n;++i) { crc^=p[i]; for(unsigned j=0;j<8;++j) crc=(crc>>1)^((crc&1)?0xedb88320u:0); }
    return ~crc;
}
// Reads uid, playKey, connectCode and displayName from GET /v1/me/user-json. Null: the profile is usable,
// else what to tell the player. Every field is bounded as the companion's game_identity and encode do.
inline const char* readUser(const char* body,unsigned n,UserJson& u) {
    memset(&u,0,sizeof u);
    if(!jsonString(body,n,"uid",u.uid,sizeof u.uid) || !jsonString(body,n,"playKey",u.playKey,sizeof u.playKey) ||
       !jsonString(body,n,"connectCode",u.connectCode,sizeof u.connectCode) ||
       !jsonString(body,n,"displayName",u.displayName,sizeof u.displayName)) {
        wipe(&u,sizeof u); return "This profile does not fit the Wii account format.";
    }
    auto ascii=[](const char* s) { if(!*s) return false; for(;*s;++s) if(*s<33 || *s>126) return false; return true; };
    auto printable=[](const char* s) {
        if(!*s) return false;
        bool any=false;
        for(;*s;++s) { Byte c=Byte(*s); if(c<32 || c==127) return false; if(c!=' ') any=true; }
        return any;
    };
    if(!ascii(u.uid) || !ascii(u.playKey) || !printable(u.displayName)) { wipe(&u,sizeof u); return "Refresh your Brawl Online profile and try again."; }
    // [A-Z]{2,4}#[1-9][0-9]{0,3}
    const char* c=u.connectCode;
    unsigned k=0;
    while(c[k]>='A' && c[k]<='Z') ++k;
    bool ok=k>=2 && k<=4 && c[k]=='#' && c[k+1]>='1' && c[k+1]<='9';
    if(ok) { unsigned d=k+2; while(c[d]>='0' && c[d]<='9') ++d; ok=!c[d] && d-(k+1)<=4; }
    if(!ok) { wipe(&u,sizeof u); return "Check your connect code in Brawl Online."; }
    return nullptr;
}
inline bool gameKeyValid(const char* game) {
    if(strlen(game)!=41 || memcmp(game,"Project+:",9)) return false;
    for(unsigned i=9;i<41;++i) if(!((game[i]>='0'&&game[i]<='9')||(game[i]>='a'&&game[i]<='f'))) return false;
    return true;
}
inline bool encodeProfile(const UserJson& u,const char* game,Byte out[ProfileSize]) {
    memset(out,0,ProfileSize);
    if(!gameKeyValid(game)) return false;
    memcpy(out,"BWA1",4);
    memcpy(out+4,u.uid,strlen(u.uid));
    memcpy(out+68,u.playKey,strlen(u.playKey));
    memcpy(out+324,u.connectCode,strlen(u.connectCode));
    memcpy(out+333,u.displayName,strlen(u.displayName));
    memcpy(out+394,game,41);
    const unsigned crc=crc32(out,436);
    out[436]=Byte(crc>>24); out[437]=Byte(crc>>16); out[438]=Byte(crc>>8); out[439]=Byte(crc);
    return true;
}
// companion/wii_account.py build_key: "boot=<hex>\n" and the four codes files' SHA-256 ("-" when absent), in this order.
static const char* const codeFiles[4]={"NETPLAY.GCT","NETBOOST.GCT","RSBE01.GCT","BOOST.GCT"};
inline unsigned buildKeyText(const char* bootHex,const char* const digests[4],char* out,unsigned cap) {
    int n=snprintf(out,cap,"boot=%s\n%s=%s\n%s=%s\n%s=%s\n%s=%s\n",bootHex,codeFiles[0],digests[0],codeFiles[1],digests[1],
                   codeFiles[2],digests[2],codeFiles[3],digests[3]);
    return n>0 && unsigned(n)<cap?unsigned(n):0;
}
inline void toHex(const Byte* d,unsigned n,char* out) {
    static const char x[]="0123456789abcdef";
    for(unsigned i=0;i<n;++i) { out[2*i]=x[d[i]>>4]; out[2*i+1]=x[d[i]&15]; }
    out[2*n]=0;
}
// "Project+:" and the first 32 hex digits of the SHA-256 of that text.
inline void gameKey(const Byte sha[32],char out[42]) {
    memcpy(out,"Project+:",9);
    toHex(sha,16,out+9);
}
}
