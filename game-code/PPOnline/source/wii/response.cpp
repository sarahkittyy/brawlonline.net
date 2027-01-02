#include "wii/ticket.h"

namespace wii {
namespace {
// Bounded JSON cursor. Protocol identifiers are ASCII without escapes.
// Unknown nested fields (rules, chat, ranks) are consumed, never searched for keys.
struct Text {
    const char* p;
    unsigned n;
    bool eq(const char* s) const {
        for(unsigned i=0;i<n;++i) if(!s[i] || s[i]!=p[i]) return false;
        return !s[n];
    }
    bool same(Text x) const {
        if(n!=x.n) return false;
        for(unsigned i=0;i<n;++i) if(p[i]!=x.p[i]) return false;
        return true;
    }
    bool token() const {
        if(!n) return false;
        for(unsigned i=0;i<n;++i) if(p[i]<33 || p[i]>126 || p[i]=='\\') return false;
        return true;
    }
};
bool digit(char c) { return c>='0' && c<='9'; }
struct Cursor {
    const char *p,*end;
    void ws() { while(p<end && (*p==' ' || *p=='\r' || *p=='\n' || *p=='\t')) ++p; }
    bool eat(char c) { if(p==end || *p!=c) return false; ++p; return true; }
    bool take(char c) { ws(); return eat(c); }
    bool literal(const char* s) {
        const char* q=p;
        while(*s) if(q==end || *q++!=*s++) return false;
        p=q; return true;
    }
    bool boolean(bool& value) {
        ws(); value=literal("true"); return value || literal("false");
    }
    bool string(Text& t) {
        if(!take('"')) return false;
        t.p=p;
        while(p<end) {
            unsigned char c=*p++;
            if(c=='"') { t.n=(unsigned)(p-1-t.p); return true; }
            if(c<32) return false;
            if(c=='\\') {
                if(p==end) return false;
                char e=*p++;
                if(e=='u') {
                    for(int i=0;i<4;++i) {
                        if(p==end) return false;
                        char h=*p++;
                        if(!digit(h) && !(h>='a'&&h<='f') && !(h>='A'&&h<='F')) return false;
                    }
                } else if(e!='"' && e!='\\' && e!='/' && e!='b' && e!='f' &&
                          e!='n' && e!='r' && e!='t') return false;
            }
        }
        return false;
    }
    bool digits() {
        const char* start=p;
        while(p<end && digit(*p)) ++p;
        return p!=start;
    }
    bool skip(unsigned depth=0) {
        ws();
        if(p==end || depth>10) return false;
        Text t;
        if(*p=='"') return string(t);
        bool obj=*p=='{';
        if(obj || *p=='[') {
            ++p;
            char close=obj?'}':']';
            if(take(close)) return true;
            do {
                if(obj && (!string(t) || !take(':'))) return false;
                if(!skip(depth+1)) return false;
            } while(take(','));
            return take(close);
        }
        if(literal("true") || literal("false") || literal("null")) return true;
        eat('-');
        if(!eat('0') && !digits()) return false;
        if(eat('.') && !digits()) return false;
        if(eat('E') || eat('e')) {
            if(!eat('+')) eat('-');
            if(!digits()) return false;
        }
        return true;
    }
    bool number(unsigned& value,unsigned limit) {
        value=0;
        if(p==end || !digit(*p)) return false;
        if(eat('0')) return true;
        while(p<end && digit(*p)) {
            unsigned d=*p++-'0';
            if(value>429496729u || (value==429496729u && d>5)) return false;
            value=value*10+d;
            if(value>limit) return false;
        }
        return true;
    }
};
bool address(Text t,Endpoint& out) {
    if(!t.n) return false;
    Cursor c={t.p,t.p+t.n};
    unsigned x;
    out.ip=0;
    for(int i=0;i<4;++i) {
        if(!c.number(x,255) || !c.eat(i==3?':':'.')) return false;
        out.ip=(out.ip<<8)|x;
    }
    if(!c.number(x,65535) || c.p!=c.end) return false;
    out.port=(unsigned short)x;
    return out.valid();
}
// Matchmaking::ConnectToken hashes the public endpoint even on a LAN.
unsigned token(Text match,Text external,unsigned port) {
    unsigned h=2166136261u;
    for(unsigned i=0;i<match.n;++i) h=(h^(unsigned char)match.p[i])*16777619u;
    h=(h^'|')*16777619u;
    h=(h^('0'+port))*16777619u;
    h=(h^'|')*16777619u;
    for(unsigned i=0;i<external.n;++i) h=(h^(unsigned char)external.p[i])*16777619u;
    return h?h:1;
}
bool once(unsigned& mask,unsigned flag) {
    if(mask&flag) return false;
    mask|=flag; return true;
}
struct Player {
    Text uid,externalText,name,code;
    Endpoint external,lan;
    unsigned slot;
    bool local,hasLan;
    bool parse(Cursor& c) {
        unsigned mask=0;
        hasLan=false;
        if(!c.take('{')) return false;
        do {
            Text key,t;
            if(!c.string(key) || !key.token() || !c.take(':')) return false;
            if(key.eq("uid")) {
                if(!once(mask,1) || !c.string(uid) || !uid.token()) return false;
            } else if(key.eq("port")) {
                c.ws();
                if(!once(mask,2) || !c.number(slot,4) || !slot) return false;
            } else if(key.eq("isLocalPlayer")) {
                if(!once(mask,4) || !c.boolean(local)) return false;
            } else if(key.eq("ipAddress")) {
                if(!once(mask,8) || !c.string(t) || !address(t,external)) return false;
                externalText=t;
            } else if(key.eq("ipAddressLan")) {
                if(!once(mask,16) || !c.string(t)) return false;
                hasLan=t.n!=0;
                if(hasLan && !address(t,lan)) return false;
            } else if(key.eq("displayName")) {
                if(!once(mask,64) || !c.string(name)) return false;
            } else if(key.eq("connectCode")) {
                if(!once(mask,128) || !c.string(code)) return false;
            } else if(key.eq("isBot")) {
                bool bot;
                if(!once(mask,32) || !c.boolean(bot) || bot) return false;
            } else if(!c.skip()) return false;
        } while(c.take(','));
        return c.take('}') && (mask&15)==15;
    }
};
}

// PPOM displays the BMP. A supplementary character occupies one fallback
// glyph, whether transported as UTF-8 or a JSON surrogate pair.
void displayText(unsigned short* dst,unsigned units,const char* s,unsigned bytes,bool json) {
    unsigned out=0;
    for(unsigned i=0;s && i<bytes && out+1<units;) {
        unsigned cp=(unsigned char)s[i++];
        if(json && cp=='\\') {
            if(i>=bytes) break;
            cp=(unsigned char)s[i++];
            if(cp=='u') {
                if(bytes-i<4) break;
                cp=0;
                for(unsigned k=0;k<4;k++) {
                    // Cursor::string has already validated these digits.
                    unsigned ch=(unsigned char)s[i++];
                    cp=cp*16+(ch<='9'?ch-'0':(ch|32)-'a'+10);
                }
                if(cp>=0xd800 && cp<=0xdbff && bytes-i>=6 && s[i]=='\\' && s[i+1]=='u' &&
                   (s[i+2]|32)=='d' && (s[i+3]|32)>='c' && (s[i+3]|32)<='f') i+=6;
            } else if(cp!='\\' && cp!='"' && cp!='/') cp='?';
        } else if(cp>=128) {
            unsigned n=cp>=0xf0?3:cp>=0xe0?2:1;
            bool ok=cp>=0xc2 && cp<=0xf4;
            cp&=0x7f>>(n+1);
            for(unsigned j=0;ok && j<n;++j) {
                if(i>=bytes || (s[i]&0xc0)!=0x80) { ok=false; break; }
                cp=(cp<<6)|(s[i++]&63);
            }
            if(!ok || n==3 || (n==2 && cp<0x800)) cp='?';
        }
        if((cp<32 && (json || cp!='\n')) || (cp>=127 && cp<160) || (cp>=0xd800 && cp<=0xdfff)) cp='?';
        dst[out++]=(unsigned short)cp;
    }
    while(out<units) dst[out++]=0;
}

TicketState parseReply(const char* bytes,unsigned n,TicketState stage,const char* uid,Match& result) {
    if(!bytes || !uid || !n || n>8192) return InvalidReply;
    Cursor c={bytes,bytes+n};
    Text type={},id={};
    unsigned mask=0;
    Player pair[2]={};
    bool host=false,alive=false;
    if(!c.take('{')) return InvalidReply;
    do {
        Text key;
        if(!c.string(key) || !key.token() || !c.take(':')) return InvalidReply;
        if(key.eq("type")) {
            if(!once(mask,1) || !c.string(type)) return InvalidReply;
        } else if(key.eq("error")) {
            Text reason;
            if(!once(mask,2) || !c.string(reason) || !reason.n) return InvalidReply;
        } else if(stage==AwaitingLogin && key.eq("gameAlive")) {
            if(!once(mask,32) || !c.boolean(alive)) return InvalidReply;
        } else if(key.eq("matchId")) {
            if(!once(mask,4) || !c.string(id) || !id.token() || id.n>=sizeof(result.id)) return InvalidReply;
        } else if(key.eq("isHost")) {
            if(!once(mask,8) || !c.boolean(host)) return InvalidReply;
        } else if(key.eq("players")) {
            if(!once(mask,16) || !c.take('[') || !pair[0].parse(c) || !c.take(',') ||
               !pair[1].parse(c) || !c.take(']')) return InvalidReply;
        } else if(!c.skip()) return InvalidReply;
    } while(c.take(','));
    if(!c.take('}')) return InvalidReply;
    c.ws();
    if(c.p!=c.end) return InvalidReply;
    if(stage==AwaitingLogin) {
        if(!type.eq("hello-resp")) return InvalidReply;
        if(mask&2) return Rejected;
        return mask==33 && alive ? Authenticated : InvalidReply;
    }
    if(stage==AwaitingAck && type.eq("create-ticket-resp"))
        return mask&2 ? Rejected : (mask==1 ? InQueue : InvalidReply);
    if(stage!=InQueue || !type.eq("get-ticket-resp")) return InvalidReply;
    if(mask&2) return Rejected;
    if(mask!=29) return InvalidReply;
    const Player& us=pair[pair[0].local?0:1];
    const Player& them=pair[pair[0].local?1:0];
    if(!us.local || them.local || !us.uid.eq(uid) || us.uid.same(them.uid) ||
       us.slot==them.slot) return InvalidReply;
    result.opponent=(us.external.ip==them.external.ip && them.hasLan)?them.lan:them.external;
#ifdef WII_STAGING
    // Both test processes are local. A desktop may advertise a separate LAN
    // interface despite registering the ticket over loopback.
    if(them.external.ip==0x7f000001 && result.opponent.ip!=0x7f000001)
        result.opponent=them.external;
    if(result.opponent.ip!=0x7f000001) return InvalidReply;
#endif
    result.localPort=us.slot;
    result.remotePort=them.slot;
    result.localToken=token(id,us.externalText,us.slot);
    result.remoteToken=token(id,them.externalText,them.slot);
    result.host=host;
    displayText(result.peerName,16,them.name.p,them.name.n,true);
    displayText(result.peerCode,9,them.code.p,them.code.n,true);
    for(unsigned i=0;i<id.n;++i) result.id[i]=id.p[i];
    result.id[id.n]=0;
    return Matched;
}
}

#include "wii/lobby.h"
namespace wii {
namespace {
int nibble(char h) {
    if(digit(h)) return h-'0';
    if(h>='a' && h<='f') return h-'a'+10;
    if(h>='A' && h<='F') return h-'A'+10;
    return -1;
}
bool readPointer(Cursor& c,Pointer& out,bool stage=false) {
    unsigned page,x,y,turns;
    if(!c.take('[')) return false;
    c.ws();
    if(!c.number(page,7) || !c.take(',')) return false;
    c.ws();
    bool nx=c.eat('-');
    if(!c.number(x,4096) || !c.take(',')) return false;
    c.ws();
    bool ny=c.eat('-');
    if(!c.number(y,4096)) return false;
    if(stage && c.take(']')) turns=0;
    else {
        if(!c.take(',')) return false;
        c.ws();
        if(!c.number(turns,255) || !c.take(']')) return false;
    }
    out.x=nx?-int(x):int(x); out.y=ny?-int(y):int(y);
    out.page=page; out.turns=turns; out.on=true;
    return true;
}
bool readPick(Cursor& c,Pick& out,unsigned number,bool& pastLock) {
    if(!c.take('{')) return false;
    unsigned flags=0,high=0,team=255;
    do {
        Text k;
        if(!c.string(k) || !k.token() || !c.take(':')) return false;
        c.ws();
        if(k.eq("ready")) {
            if(!once(flags,1) || !c.boolean(out.ready)) return false;
        } else if(k.eq("css")) {
            if(!once(flags,2) || !c.number(out.css,255)) return false;
        } else if(k.eq("kind")) {
            if(!once(flags,4) || !c.number(out.kind,255)) return false;
        } else if(k.eq("costume")) {
            if(!once(flags,8) || !c.number(out.costume,255)) return false;
        } else if(k.eq("stage")) {
            if(!once(flags,16) || !c.number(out.stage,65535)) return false;
        } else if(k.eq("game")) {
            if(!once(flags,32) || !c.number(out.game,number)) return false;
        } else if(k.eq("asl")) {
            if(!once(flags,64) || !c.number(out.asl,255)) return false;
        } else if(k.eq("aslh")) {
            if(!once(flags,128) || !c.number(high,31)) return false;
        } else if(k.eq("team")) {
            // A room's peer names its colour also in a 1v1, where teams have no effect.
            if(!once(flags,256) || !c.number(team,255) || (team!=255 && team>2)) return false;
        } else if(k.eq("pv")) {
            Text pv;
            if(!once(flags,512) || !c.string(pv) || pv.n!=120) return false;
            for(unsigned i=0;i<60;++i) {
                int a=nibble(pv.p[2*i]),b=nibble(pv.p[2*i+1]);
                if(a<0 || b<0) return false;
                out.controls[i]=(unsigned char)((a<<4)|b);
            }
            out.controls[0]&=3;                 // PV_TAG, PV_SHOWN_RED
            out.controls[1]=0;
            if(out.controls[57]>99) out.controls[57]=0;
            if(out.controls[58]>13) out.controls[58]=0;
            out.controls[59]&=1;
        } else if(!c.skip()) return false;   // px: picks for special modes, which this lobby never plays
    } while(c.take(','));
    if(!(out.asl&128)) out.asl|=high<<8;
    if(!c.take('}') || (flags&127)!=127) return false;
    // During the rematch grid the desktop can still advertise the previous
    // lock. Never apply it to this game. Keep only independently fresh CSS
    // data from a packet whose outer match index was already validated.
    // Before a Ranked set's game 1 that is the search's own lock, for game 0.
    const bool search=number==1 && !out.game;
    if(out.ready && out.game+1==number && (search || out.valid(number-1))) {
        pastLock=!search; out.ready=false;
        out.kind=out.css=255;
        out.costume=0; out.stage=65535; out.asl=0;
        for(auto& value:out.controls) value=0;
    }
    return out.valid(number);
}
}

namespace {
bool readSetup(Cursor& c,Setup& s,unsigned expected) {
    if(!c.take('{')) return false;
    unsigned mask=0,game=0,high=0;
    do {
        Text key;
        if(!c.string(key) || !key.token() || !c.take(':')) return false;
        c.ws();
        if(key.eq("game")) {
            if(!once(mask,1) || !c.number(game,expected) || game!=expected) return false;
        } else if(key.eq("stage")) {
            if(!once(mask,2) || !c.number(s.stage,127)) return false;
        } else if(key.eq("asl")) {
            if(!once(mask,4) || !c.number(s.asl,255)) return false;
        } else if(key.eq("aslh")) {
            if(!once(mask,16) || !c.number(high,31)) return false;
        } else if(key.eq("players")) {
            if(!once(mask,8) || !c.take('[')) return false;
            for(unsigned i=0;i<2;++i) {
                Fighter& f=s.player[i];
                Text pv;
                if((i && !c.take(',')) || !c.take('[')) return false;
                c.ws();
                if(!c.number(f.kind,255) || !c.take(',')) return false;
                c.ws();
                if(!c.number(f.costume,255) || !c.take(',') || !c.string(pv) ||
                   pv.n!=120 || !c.take(']')) return false;
                for(unsigned j=0;j<60;++j) {
                    int a=nibble(pv.p[2*j]),b=nibble(pv.p[2*j+1]);
                    if(a<0 || b<0) return false;
                    f.controls[j]=(unsigned char)(a*16+b);
                }
            }
            if(!c.take(']')) return false;
        } else if(key.eq("teams") || key.eq("rs") || !c.skip()) return false;
        // Teams and a desynced game played again are not for this lobby. The rest is for the PCs: px, and sk, the
        // players' skins. Refusing sk refused every later state of a host with a skin on (bug report #1276).
    } while(c.take(','));
    if(!(s.asl&128)) s.asl|=high<<8;
    return (mask&15)==15 && c.take('}');
}
}
namespace {
bool words(Cursor& c,unsigned* out,unsigned n,unsigned max) {
    if(!c.take('[')) return false;
    for(unsigned i=0;i<n;++i) {
        if(i && !c.take(',')) return false;
        c.ws();
        if(!c.number(out[i],max)) return false;
    }
    return c.take(']');
}
bool syncFields(Cursor& c,StartData& s) {
    if(!c.take('{')) return false;
    unsigned mask=0;
    do {
        Text k;
        if(!c.string(k) || !c.take(':')) return false;
        c.ws();
        if(k.eq("game_frame")) {
            Text t;
            if(!once(mask,1) || !c.string(t) || t.n!=48) return false;
            for(unsigned i=0;i<6;++i) {
                unsigned x=0;
                for(unsigned j=0;j<8;++j) {
                    int v=nibble(t.p[8*i+j]);
                    if(v<0) return false;
                    x=x*16+v;
                }
                s.frame[i]=x;
            }
            if(s.frame[1]!=1 || s.frame[5]<=1 || (s.frame[3]&0x7f800000)==0x7f800000) return false;
        } else if(k.eq("app")) {
            if(!once(mask,2) || !c.number(s.app,~0u)) return false;
        } else if(k.eq("rng")) {
            if(!once(mask,4) || !words(c,s.rng,3,~0u)) return false;
        } else if(k.eq("serial")) {
            if(!once(mask,8) || !c.number(s.serial,~0u)) return false;
        } else if(k.eq("start_pos")) {
            if(!once(mask,16) || !words(c,s.points,4,~0u)) return false;
            s.positions=true;
        } else return false;
    } while(c.take(','));
    return c.take('}') && (mask&15)==15;
}
bool taskNames(Cursor& c,StartData& s) {
    if(!c.take('[')) return false;
    for(unsigned list=0;list<71;++list) {
        if((list && !c.take(',')) || !c.take('[')) return false;
        if(!c.take(']')) {
            do {
                Text t;
                if(!c.string(t) || t.n>48 || s.used+1+t.n>=sizeof s.names || ++s.count>768) return false;
                s.names[s.used++]=char(t.n);
                for(unsigned i=0;i<t.n;++i) {
                    unsigned char ch=t.p[i];
                    if(ch<32 || ch>=127 || ch==92) return false;
                    s.names[s.used++]=ch;
                }
            } while(c.take(','));
            if(!c.take(']')) return false;
        }
        if(s.used>=sizeof s.names) return false;
        s.names[s.used++]=char(255);
    }
    return c.take(']') && s.count;
}
}
// Call only for an accepted, configured host state for the current match.
// A partial message must never authorize an apply.
bool readStart(const char* data,unsigned size,StartData& s,unsigned wanted) {
    s.flags=s.count=s.used=s.holdsUntil=0;
    s.positions=false;
    if(!data || !size || size>16384) return false;
    Cursor c={data,data+size};
    if(!c.take('{')) return false;
    do {
        Text k;
        if(!c.string(k) || !k.token() || !c.take(':')) return false;
        c.ws();
        if(k.eq("sync")) {
            if(!once(s.flags,1) || !syncFields(c,s)) return false;
        } else if(k.eq("ports")) {
            unsigned ports;
            if(!once(s.flags,2) || !c.number(ports,15) || ports!=wanted) return false;
        } else if(k.eq("tasks")) {
            if(!once(s.flags,4) || !taskNames(c,s)) return false;
        } else if(k.eq("holds")) {
            if(!once(s.flags,8) || !words(c,s.holds,4,65535)) return false;
            for(unsigned i=0;i<4;++i) {
                if(s.holds[i] && !(wanted>>i&1)) return false;
                s.holds[i]&=0x3f7f;           // the PC's HOLD_MASK: buttons, and the controller type in bits 12-13
            }
        } else if(k.eq("holds_until")) {
            if(s.holdsUntil || !c.number(s.holdsUntil,65535)) return false;
            if(s.holdsUntil>180) s.holdsUntil=180;
        } else if(!c.skip()) return false;
    } while(c.take(','));
    if(!c.take('}')) return false;
    c.ws();
    return c.p==c.end && s.flags==15;
}
namespace {
// A set's stage steps: {"gs":{"g":game,"a":[stages],"l":alternate,"lh":its high byte}}, and Ranked's ping check beside them:
// "pg":{"r":round trip,"a":answer}. Whole or nothing.
bool readSteps(Cursor& c,GsMessage& out) {
    out=GsMessage{};
    if(!c.take('{')) return false;
    if(c.take('}')) return true;
    unsigned seen=0;
    do {
        Text k;
        if(!c.string(k) || !c.take(':')) return false;
        c.ws();
        unsigned fields=0,n=0;
        if(k.eq("pg")) {
            if(!once(seen,2) || !c.take('{')) return false;
            do {
                if(!c.string(k) || !c.take(':')) return false;
                c.ws();
                if(k.eq("r")) { if(!once(fields,1) || !c.number(n,9999)) return false; out.ping=(unsigned short)(n+1); }
                else if(k.eq("a")) { if(!once(fields,2) || !c.number(n,2)) return false; out.pingAnswer=(unsigned char)n; }
                else if(!c.skip()) return false;
            } while(c.take(','));
            if(!c.take('}')) return false;
            continue;
        }
        if(!k.eq("gs")) { if(!c.skip()) return false; continue; }
        if(!once(seen,1) || !c.take('{')) return false;
        do {
            if(!c.string(k) || !c.take(':')) return false;
            c.ws();
            if(k.eq("g")) { if(!once(fields,1) || !c.number(n,255) || !n) return false; out.game=(unsigned char)n; }
            else if(k.eq("l")) { if(!once(fields,2) || !c.number(n,255)) return false; out.asl=(unsigned char)n; }
            else if(k.eq("lh")) { if(!once(fields,4) || !c.number(n,255)) return false; out.aslHigh=(unsigned char)n; }
            else if(k.eq("a")) {
                if(!once(fields,8) || !c.take('[')) return false;
                if(!c.take(']')) {
                    do {
                        c.ws();
                        if(out.actions.count>=sizeof out.actions.stage || !c.number(n,255) || !n) return false;
                        out.actions.stage[out.actions.count++]=(unsigned char)n;
                    } while(c.take(','));
                    if(!c.take(']')) return false;
                }
            } else if(!c.skip()) return false;
        } while(c.take(','));
        if(!c.take('}') || (fields&9)!=9) return false;
    } while(c.take(','));
    return c.take('}');
}
}
static Control readRoom(Cursor& c,const Match& m,Pick& result,Offer* offer,unsigned expected) {
    Offer extra={};
    Text type={},game={};
    bool pastLock=false,pastSetup=false,pastInit=false;
    unsigned flags=0,slot=0,v=0,index=0;
    bool host=false;
    Pick pick={};
    if(!c.take('{')) return Ignore;
    do {
        Text k;
        if(!c.string(k) || !k.token() || !c.take(':')) return Ignore;
        c.ws();
        if(k.eq("t")) {
            if(!once(flags,1) || !c.string(type)) return Ignore;
        } else if(k.eq("v")) {
            if(!once(flags,2) || !c.number(v,1) || v!=1) return Ignore;
        } else if(k.eq("slot")) {
            if(!once(flags,4) || !c.number(slot,3) || slot+1!=m.remotePort) return Ignore;
        } else if(k.eq("host")) {
            if(!once(flags,8) || !c.boolean(host) || host==m.host) return Ignore;
        } else if(k.eq("game")) {
            if(!once(flags,16) || !c.string(game) || !game.eq("RSBE01")) return Ignore;
        } else if(k.eq("match")) {
            if(!once(flags,32) || !c.number(index,expected) || index!=expected) return Ignore;
        } else if(k.eq("sp")) {
            unsigned version;
            if(!once(flags,32768) || !c.number(version,0xffffffffu)) return Ignore;
            extra.smallPieces=version>=1;
        } else if(k.eq("gb")) {
            unsigned version;
            if(!c.number(version,0xffffffffu)) return Ignore;
            extra.bundles=version>=1;
        } else if(k.eq("init_match")) {
            unsigned number;
            if(m.host || !once(flags,65536) || !c.number(number,expected)) return Ignore;
            if(number!=expected) {
                if(!expected || number+1!=expected) return Ignore;
                pastInit=true;
            }
        } else if(k.eq("init")) {
            Text init;
            if(m.host || !once(flags,131072) || !c.string(init) || init.n!=64) return Ignore;
            for(unsigned i=0;i<32;++i) {
                int hi=nibble(init.p[i*2]),lo=nibble(init.p[i*2+1]);
                if(hi<0 || lo<0) return Ignore;
                extra.init[i]=hi*16+lo;
            }
            if(extra.init[20]>15) return Ignore;
            extra.haveInit=true;
        } else if(k.eq("wii_css")) {
            if(!once(flags,524288)) return Ignore;
            Cursor trial=c;
            Pointer p={};
            if(readPointer(trial,p)) {
                if(p.page==1 && !p.turns) pick.hand=p;
                c=trial;
            } else if(!c.skip()) return Ignore;
        } else if(k.eq("sc")) {
            if(!once(flags,262144)) return Ignore;
            Cursor trial=c;
            if(readPointer(trial,pick.stagePointer,true)) c=trial;
            else if(!c.skip()) return Ignore;
        } else if(k.eq("x")) {
            if(!once(flags,1048576)) return Ignore;
            Cursor trial=c;
            if(readSteps(trial,extra.steps)) c=trial;
            else { extra.steps=GsMessage{}; if(!c.skip()) return Ignore; }
        } else if(k.eq("abort")) {
            Text what;
            if(!c.string(what)) return Ignore;
            extra.quality=what.eq("quality");
        } else if(k.eq("m")) {
            if(!once(flags,8388608) || !c.number(index,255)) return Ignore;
        } else if(k.eq("sg")) {
            unsigned version;
            if(!once(flags,16384) || !c.number(version,0xffffffffu)) return Ignore;
            extra.suggestions=version>=1;
        } else if(k.eq("seed")) {
            if(m.host || !once(flags,128) || !c.number(extra.seed,0xffffffffu)) return Ignore;
            extra.seeded=true;
        } else if(k.eq("match_setup")) {
            if(m.host || !once(flags,256)) return Ignore;
            Cursor trial=c;
            if(readSetup(trial,extra.setup,expected+1)) c=trial;
            else {
                extra.setup={};
                if(!expected || !readSetup(c,extra.setup,expected)) return Ignore;
                pastSetup=true;
            }
            extra.configured=true;
        } else if(k.eq("at_s")) {
            if(!once(flags,512) || !c.boolean(extra.status.atS)) return Ignore;
        } else if(k.eq("applied")) {
            if(!once(flags,1024) || !c.boolean(extra.status.applied)) return Ignore;
        } else if(k.eq("at_start")) {
            if(!once(flags,2048) || !c.boolean(extra.status.atStart)) return Ignore;
        } else if(k.eq("go")) {
            if(!once(flags,4096) || !c.boolean(extra.status.go)) return Ignore;
        } else if(k.eq("hold")) {
            if(!once(flags,2097152)) return Ignore;
            Cursor trial=c;
            unsigned held;
            if(trial.number(held,65535)) { c=trial; extra.status.hold=held&0x3f7f; extra.status.holdKnown=true; }
            else if(!c.skip()) return Ignore;
        } else if(k.eq("hold_after")) {
            if(!once(flags,4194304)) return Ignore;
            Cursor trial=c;
            if(trial.boolean(extra.status.holdAfter)) c=trial;
            else if(!c.skip()) return Ignore;
        } else if(k.eq("setup")) {
            Text hash;
            if(!once(flags,8192) || !c.string(hash) || hash.n!=16) return Ignore;
            for(unsigned i=0;i<16;++i) {
                int v=nibble(hash.p[i]);
                if(v<0) return Ignore;
                unsigned& word=extra.status.hash[i/8];
                word=word*16+v;
            }
        } else if(k.eq("lock")) {
            if(!once(flags,64) || !readPick(c,pick,expected+1,pastLock)) return Ignore;
        } else if(!c.skip()) return Ignore;
    } while(c.take(','));
    if(!c.take('}')) return Ignore;
    c.ws();
    if(c.p!=c.end) return Ignore;
    if(type.eq("desync")) return (flags&8388611)==8388611 && index==expected?DesyncMessage:Ignore;
    if((flags&7)!=7) return Ignore;
    if(type.eq("leave")) { if(offer) offer->quality=extra.quality; return LeaveMessage; }
    if(!type.eq("st") || (flags&127)!=127) return Ignore;
    if(bool(flags&65536)!=extra.haveInit) return Ignore;
    // Filter before publishing stage pointers to the game. Older Wii
    // builds can also send a separate wii_css field.
    if(pick.stagePointer.on && pick.stagePointer.page==7 && !pick.stagePointer.turns) {
        pick.hand=pick.stagePointer;
        pick.stagePointer={};
    }
    // A desktop host carries last game's init, setup and lock for a while
    // after Game Set (stock clients too, which send no Wii hand pointer).
    // Drop only the stale parts. readPick already cleared a stale lock.
    // The rest of the envelope (liveness, status, cursors) is current.
    if(pastLock || pastSetup || pastInit) {
        if(!expected) return Ignore;
        if(pastInit) {
            extra.haveInit=false;
            for(auto& b:extra.init) b=0;
        }
        if(pastSetup) {
            extra.configured=false;
            extra.setup={};
        }
    }
    if(offer) *offer=extra;
    result=pick;
    return StateMessage;
}
char roomRefused[64];
Control parseRoom(const char* data,unsigned size,const Match& m,Pick& result,Offer* offer,unsigned expected) {
    if(expected>=255 || !data || !size || size>16384) return Ignore;
    Cursor c={data,data+size};
    const Control read=readRoom(c,m,result,offer,expected);
    if(read==Ignore) {
        const char* from=unsigned(c.p-data)>=sizeof roomRefused ? c.p-(sizeof roomRefused-1) : data;
        unsigned n=0;
        for(;from<c.p;++from) roomRefused[n++]=*from>=32 && *from<127 ? *from : '?';
        roomRefused[n]=0;
    }
    return read;
}
}
