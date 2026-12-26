#include "wii/chat_core.h"
namespace wii { namespace chat {
using namespace chatcrypto;
namespace {
enum class Group : byte { None,Room,Match };
constexpr unsigned KeyResend=3000,RejoinWait=100000,Burst=8*2000;
struct Queue {                                // whole texts, oldest first
    unsigned used; char* bytes; unsigned cap;
    bool push(const char* s,unsigned n) {
        if(n>cap || used+3+n>cap) return false;
        bytes[used]=char(n>>8); bytes[used+1]=char(n);
        for(unsigned i=0;i<n;++i) bytes[used+2+i]=s[i];
        bytes[used+2+n]=0; used+=n+3;
        return true;
    }
    const char* front(unsigned& n) const {
        if(!used) return nullptr;
        n=(unsigned char)bytes[0]<<8|(unsigned char)bytes[1];
        return bytes+2;
    }
    void pop() {
        unsigned n;
        if(!front(n)) return;
        used-=n+3;
        for(unsigned i=0;i<used;++i) bytes[i]=bytes[i+n+3];
    }
};
Queue inbox,outbox;                           // no room at all before memory()
byte* lineBytes;
unsigned lineUsed,lineN,nextId=1;
byte seedKey[32],identity[32];
char identityHex[65],myUid[37];
bool haveSeed,ready;
Group kind;
char groupId[MaxGroup+1];
Member member_[MaxMembers];
unsigned memberN;
byte secret[32],own[32],ownSig[64];
bool keyWanted,haveKey,keySent;
unsigned keySentAt,epoch,serial_,groupNumber,now;
unsigned long long seq;
char pending[MaxPending][MaxText+1];
unsigned pendingN,sentAt[30],sentN,rejoinAt;
bool matchConnected,rejoinDue,rejoinSent;
byte ignored_[MaxIgnored][16];
unsigned ignoredN;
bool ignoredChanged;
Counts c;
char build[MaxOut+1];                         // the one buffer a message out is built in

void bytesCopy(byte* d,const byte* s,unsigned n) { for(unsigned i=0;i<n;++i) d[i]=s[i]; }
bool bytesSame(const byte* a,const byte* b,unsigned n) { while(n--) if(a[n]!=b[n]) return false; return true; }
bool uidOf(const char* s,byte out[16]) {      // 36 characters, lower case, hyphens in their places
    char hex[32]; unsigned n=0;
    for(unsigned i=0;i<36;++i) {
        const char ch=s[i];
        if(i==8||i==13||i==18||i==23) { if(ch!='-') return false; }
        else if((ch>='0'&&ch<='9')||(ch>='a'&&ch<='f')) hex[n++]=ch;
        else return false;
    }
    return !s[36] && fromHex(out,hex,32);
}
bool groupOk(const char* s) {
    for(;*s;++s) {
        const char ch=*s;
        if(!((ch>='A'&&ch<='Z')||(ch>='a'&&ch<='z')||(ch>='0'&&ch<='9')||ch=='.'||ch=='_'||ch==':'||ch=='+'||ch=='-')) return false;
    }
    return true;
}
// A string of at most `max` bytes. `out` has room for more than that, so one that is too long shows.
template<unsigned N> bool str(const Json& o,const char* key,char (&out)[N],unsigned max) {
    static_assert(N>2,"");
    const Json v=o.at(key);
    return v.string() && v.text(out,N)<=max;
}
bool hexField(const Json& v,byte* out,unsigned n) {
    return v.string() && unsigned(v.end-v.p)==2*n+2 && fromHex(out,v.p+1,2*n);
}
Member* find(const char* uid) {
    for(unsigned i=0;i<memberN;++i) if(same(member_[i].uid,uid)) return &member_[i];
    return nullptr;
}
bool me(const Member& m) { return same(m.uid,myUid); }
void touch() { ++serial_; }
void dropLine() {
    const unsigned n=((Line64*)lineBytes)->size;
    lineUsed-=n; --lineN;
    for(unsigned i=0;i<lineUsed;++i) lineBytes[i]=lineBytes[i+n];
}
void addLine(LineKind k,const Member* m,const char* text,unsigned textN,const Opened* signedText) {
    const char* name=m?m->name:"";
    const unsigned nameN=length(name);
    bool changed=signedText && signedText->n!=textN;
    if(signedText && !changed) for(unsigned i=0;i<textN;++i) changed|=signedText->text[i]!=text[i];
    const unsigned rawN=changed?signedText->n:0;
    const unsigned size=(sizeof(Line64)+nameN+1+textN+1+(rawN?rawN+1:0)+(signedText?64:0)+7)&~7u;
    while(lineN && (lineN>=MaxLines || lineUsed+size>LineBytes)) dropLine();
    Line64& l=*(Line64*)(lineBytes+lineUsed);
    l.size=(unsigned short)size; l.textN=(unsigned short)textN; l.rawN=(unsigned short)rawN;
    l.kind=k; l.nameN=byte(nameN); l.revealed=false; l.id=nextId++; l.at=now; l.color=m?byte(m-member_):0;
    l.seq=signedText?signedText->seq:0;
    for(unsigned i=0;i<16;++i) l.uid[i]=0;
    if(m) uidOf(m->uid,l.uid);
    char* p=(char*)(&l+1);
    for(unsigned i=0;i<nameN;++i) *p++=name[i];
    *p++=0;
    for(unsigned i=0;i<textN;++i) *p++=text[i];
    *p++=0;
    if(rawN) { for(unsigned i=0;i<rawN;++i) *p++=signedText->text[i]; *p++=0; }
    if(signedText) for(unsigned i=0;i<64;++i) *p++=char(signedText->sig[i]);
    lineUsed+=size; ++lineN;
    touch();
}
void system(const char* a,const char* b="",const char* d="") {
    static char t[400];                       // a name or an error line of at most 300 bytes, and a few words
    Line(t,sizeof t).add(a).add(b).add(d);
    addLine(LineKind::System,nullptr,t,length(t),nullptr);
}
bool queueOut(JsonOut& o) {
    if(o.ok() && outbox.push(o.out,o.n)) return true;
    ++c.dropFull;
    return false;
}
void leave() {
    if(kind==Group::None) return;
    ++epoch;
    wipe(secret,32);
    wipe(member_,sizeof member_);
    kind=Group::None; groupId[0]=0; memberN=0; seq=0;
    haveKey=keyWanted=keySent=false;
    pendingN=lineUsed=lineN=0;
    matchConnected=rejoinDue=rejoinSent=false;
    touch();
}
void rememberKey(Member& m) {
    unsigned n=0;
    for(unsigned i=0;i<m.pastCount;++i) if(!bytesSame(m.past[i].kx,m.kx,32)) { if(n!=i) m.past[n]=m.past[i]; ++n; }
    if(n==8) { for(unsigned i=1;i<8;++i) m.past[i-1]=m.past[i]; --n; }
    bytesCopy(m.past[n].kx,m.kx,32);
    m.past[n].seq=m.lastSeq;
    m.pastCount=n+1;
}
// The member's verified group key is now `kx` (null: none), with `pair` as the key shared with them.
void setKx(Member& m,const byte* kx,const byte* sig,const byte* pair) {
    if(kx && m.hasKx && bytesSame(kx,m.kx,32)) { bytesCopy(m.kxSig,sig,64); return; }
    if(!kx && !m.hasKx) return;
    if(m.hasKx) rememberKey(m);
    wipe(m.pair,32);
    m.hasKx=kx!=nullptr; m.hasPair=pair!=nullptr; m.lastSeq=0;
    if(!kx) return;
    bytesCopy(m.kx,kx,32); bytesCopy(m.kxSig,sig,64);
    for(unsigned i=0;i<m.pastCount;++i) if(bytesSame(m.past[i].kx,kx,32)) m.lastSeq=m.past[i].seq;
    if(pair) bytesCopy(m.pair,pair,32);
}
void keyIfMissing() {
    const Member* m=find(myUid);
    if(!m || m->hasKx || !haveKey || (keySent && now-keySentAt<KeyResend)) return;
    char kx[65],sig[129];
    toHex(kx,own,32); toHex(sig,ownSig,64);
    JsonOut o(build,sizeof build);
    o.open('{').key("type").text("chat-key").key("group").text(groupId).key("kx").text(kx).key("sig").text(sig).close('}');
    if(!queueOut(o)) return;
    keySent=true; keySentAt=now;
}
struct Parsed { char uid[37],name[65],code[33]; byte idKey[32],kx[32],sig[64]; bool hasKx; };
Parsed parsed[MaxMembers];
bool parseMembers(const Json& list,unsigned& n) {
    n=0;
    if(!list.array()) return false;
    for(Json e=list.first();e;e=list.next(e)) {
        if(n==MaxMembers || !e.object()) return false;
        Parsed& p=parsed[n];
        char uid[40],name[72],code[40]; byte raw[16];
        if(!str(e,"uid",uid,36) || !uidOf(uid,raw) || !str(e,"displayName",name,64) || !str(e,"connectCode",code,32) ||
           !hexField(e.at("idKey"),p.idKey,32)) return false;
        for(unsigned i=0;i<n;++i) if(same(parsed[i].uid,uid)) return false;
        copyText(p.uid,sizeof p.uid,uid);
        if(!chattext::clean(p.name,sizeof p.name,name,length(name),chattext::NamePoints)) copyText(p.name,sizeof p.name,"?");
        chattext::clean(p.code,sizeof p.code,code,length(code),chattext::NamePoints);
        const Json kx=e.at("kx"),sig=e.at("kxSig");
        p.hasKx=kx.string() && sig.string();
        if(p.hasKx && (!hexField(kx,p.kx,32) || !hexField(sig,p.sig,64))) return false;
        ++n;
    }
    return n!=0;
}
bool listed(const char* uid,unsigned n) {
    for(unsigned j=0;j<n;++j) if(same(parsed[j].uid,uid)) return true;
    return false;
}
void swapMembers(Member& a,Member& b) {
    byte *x=(byte*)&a,*y=(byte*)&b;
    for(unsigned i=0;i<sizeof(Member);++i) { const byte t=x[i]; x[i]=y[i]; y[i]=t; }
}
void onGroup(const Json& o) {
    const Json g=o.at("group");
    if(!g || g.null()) { leave(); return; }
    char id[MaxGroup+8],k[16],you[40];
    unsigned n=0;
    const bool fields=str(o,"group",id,MaxGroup) && id[0] && groupOk(id) && str(o,"kind",k,8) && str(o,"you",you,36) && you[0] &&
        same(you,myUid) && parseMembers(o.at("members"),n) && listed(myUid,n);
    const Group next=fields && same(k,"room") ? Group::Room : fields && same(k,"match") ? Group::Match : Group::None;
    if(next==Group::None) { ++c.badGroups; return; }
    if(!ready) return;
    const bool fresh=kind==Group::None || !same(id,groupId);
    if(!fresh && (rejoinSent || rejoinDue)) { rejoinDue=rejoinSent=false; system("Reconnected."); }
    if(fresh) {
        leave();
        kind=next; copyText(groupId,sizeof groupId,id);
        keyWanted=true;
        groupNumber=++c.groups;
    }
    // Who left goes first, to make room; the grey lines about them come after the ones about who joined.
    static char gone[MaxMembers][65];
    unsigned goneN=0,keep=0;
    for(unsigned i=0;i<memberN;++i) {
        if(!listed(member_[i].uid,n)) { if(!me(member_[i])) copyText(gone[goneN++],sizeof gone[0],member_[i].name); continue; }
        if(keep!=i) swapMembers(member_[keep],member_[i]);
        ++keep;
    }
    wipe(member_+keep,(MaxMembers-keep)*sizeof(Member));
    memberN=keep;
    // Who stays keeps what is known of them; then the list is put in mm's order (it gives the colours).
    for(unsigned j=0;j<n;++j) {
        const Parsed& p=parsed[j];
        Member* m=find(p.uid);
        if(!m) {
            m=&member_[memberN++];
            copyText(m->uid,sizeof m->uid,p.uid);
            bytesCopy(m->idKey,p.idKey,32);
            m->tokens=Burst; m->refilled=now;
            if(!fresh && !me(*m)) system(p.name," joined");
        }
        copyText(m->name,sizeof m->name,p.name); copyText(m->code,sizeof m->code,p.code);
        if(!bytesSame(m->idKey,p.idKey,32)) {
            wipe(m->pair,32);
            m->hasKx=m->hasPair=false; m->lastSeq=0; m->pastCount=0;
            bytesCopy(m->idKey,p.idKey,32);
        }
        m->check=false;
        if(!p.hasKx) setKx(*m,nullptr,nullptr,nullptr);
        else if(me(*m)) {                     // Ed25519 gives one signature only: an echo of ours is ours
            const bool ours=haveKey && bytesSame(p.kx,own,32) && bytesSame(p.sig,ownSig,64);
            setKx(*m,ours?own:nullptr,ownSig,nullptr);
        } else if(!m->hasKx || !bytesSame(p.kx,m->kx,32) || !bytesSame(p.sig,m->kxSig,64)) {
            bytesCopy(m->nextKx,p.kx,32); bytesCopy(m->nextSig,p.sig,64); m->check=true;
        }
    }
    for(unsigned j=0;j<n;++j) {
        Member* m=find(parsed[j].uid);
        if(m!=&member_[j]) swapMembers(*m,member_[j]);
    }
    for(unsigned i=0;i<goneN;++i) system(gone[i]," left");
    if(!keyWanted) keyIfMissing();
    touch();
}
bool onMessage(const Json& o,Job* j) {        // true: the worker has it
    char id[MaxGroup+8],from[40];
    const Json box=o.at("box");
    const unsigned digits=box.string()?unsigned(box.end-box.p)-2:0;
    if(!str(o,"group",id,MaxGroup) || !str(o,"from",from,36) || !box.string() || digits>2*MaxBox) { ++c.dropJson; return false; }
    Member* m=kind==Group::None || !same(id,groupId) ? nullptr : find(from);
    if(!m || me(*m) || !m->hasPair) { ++c.dropMember; return false; }
    if(!fromHex(j->box[0],box.p+1,digits)) { ++c.dropBox; return false; }
    j->boxN[0]=digits/2; j->kind=Kind::Message; j->seq=m->lastSeq;
    copyText(j->from,sizeof j->from,from); copyText(j->to[0],sizeof j->to[0],myUid);
    bytesCopy(j->idKey,m->idKey,32); bytesCopy(j->pair[0],m->pair,32);
    return true;
}
void onError(const Json& o) {
    char op[40],error[208];
    static char clean[MaxText+1];
    if(str(o,"op",op,32) && same(op,"chat-rejoin")) { if(rejoinSent) leave(); return; }
    if(kind==Group::None || !str(o,"error",error,200)) return;
    system(chattext::clean(clean,sizeof clean,error,length(error)) ? clean : "Chat error.");
}
bool handle(const char* text,unsigned n,Job* j) {
    Json o;
    if(!parseJson(text,n,o) || !o.object()) { ++c.dropJson; return false; }
    const Json type=o.at("type");
    if(type.is("chat-group")) onGroup(o);
    else if(type.is("chat-msg")) return onMessage(o,j);
    else if(type.is("chat-error")) onError(o);
    else if(type.is("chat-reported")) {
        char from[40]; byte raw[16];
        if(kind!=Group::None && str(o,"from",from,36) && uidOf(from,raw)) {
            const Member* m=find(from);
            system("Reported ",m?m->name:"that player",".");
        }
    } else ++c.dropJson;
    return false;
}
void message(Job& j) {
    if(j.got==Got::Box) { ++c.dropBox; return; }
    if(j.got==Got::Plain) { ++c.dropPlain; return; }
    if(j.got==Got::Replay) { ++c.dropReplay; return; }
    if(j.got==Got::Signature) { ++c.dropSignature; return; }
    Member* m=find(j.from);
    if(!m) return;
    m->lastSeq=j.plain.seq;
    const unsigned passed=now-m->refilled;
    m->tokens=passed>=Burst/3 || m->tokens+3*passed>Burst ? Burst : m->tokens+3*passed;
    m->refilled=now;
    if(m->tokens<2000) { ++c.dropRate; return; }
    m->tokens-=2000;
    static char clean[MaxText+1];
    const unsigned n=chattext::clean(clean,sizeof clean,j.plain.text,j.plain.n);
    if(!n) { ++c.dropText; return; }
    ++c.accepted;
    addLine(LineKind::Message,m,clean,n,&j.plain);
}
void take(Job& j) {                           // a finished job
    if(j.kind==Kind::Identity) {
        if(j.epoch==epoch || j.seed==seedKey) { bytesCopy(identity,j.own,32); toHex(identityHex,identity,32); ready=haveSeed; }
    } else if(j.epoch==epoch && kind!=Group::None) {
        if(j.kind==Kind::NewGroup) {
            bytesCopy(secret,j.secret,32); bytesCopy(own,j.own,32); bytesCopy(ownSig,j.sig,64);
            haveKey=true; keyWanted=false;
            keyIfMissing();
        } else if(j.kind==Kind::CheckKey) {
            if(Member* m=find(j.from)) {
                m->check=false;
                if(!j.ok || !j.paired) ++c.badKeys;
                if(j.ok) setKx(*m,j.kx,j.sig,j.paired?j.pair[0]:nullptr);
                else setKx(*m,nullptr,nullptr,nullptr);
                touch();
            }
        } else if(j.kind==Kind::Message) message(j);
        else if(j.kind==Kind::Say) {
            static char hex[2*MaxBox+1];
            JsonOut o(build,sizeof build);
            o.open('{').key("type").text("chat-send").key("group").text(groupId).key("boxes").open('{');
            for(unsigned i=0;i<j.readers;++i) { toHex(hex,j.box[i],j.boxN[i]); o.key(j.to[i]).text(hex); }
            o.close('}').close('}');
            if(queueOut(o)) ++c.sent;
        }
    }
    wipe(&j,sizeof j);
}
bool say(Job* j) {                            // the oldest waiting line; true: the worker has it
    j->seq=++seq;
    copyText(j->text,sizeof j->text,pending[0]);
    j->textN=length(j->text);
    --pendingN;
    for(unsigned i=0;i<pendingN;++i) copyText(pending[i],sizeof pending[i],pending[i+1]);
    copyText(j->from,sizeof j->from,myUid);
    j->readers=0;
    for(unsigned i=0;i<memberN;++i) if(member_[i].hasPair && j->readers<3) {
        copyText(j->to[j->readers],sizeof j->to[0],member_[i].uid);
        bytesCopy(j->pair[j->readers++],member_[i].pair,32);
    }
    if(!j->readers) { system("Nobody can read chat yet."); return false; }
    j->kind=Kind::Say;
    return true;
}
bool keys(Job* j) {                           // what a group needs before anything else is looked at
    if(kind==Group::None) return false;
    if(keyWanted) { j->kind=Kind::NewGroup; return true; }
    for(unsigned i=0;i<memberN;++i) if(member_[i].check) {
        const Member& m=member_[i];
        j->kind=Kind::CheckKey;
        copyText(j->from,sizeof j->from,m.uid);
        bytesCopy(j->idKey,m.idKey,32); bytesCopy(j->kx,m.nextKx,32); bytesCopy(j->sig,m.nextSig,64);
        bytesCopy(j->secret,secret,32); bytesCopy(j->own,own,32);
        return true;
    }
    return false;
}
bool work(Job* j,bool online) {               // fills the job with the next thing to do, in the order it came
    if(haveSeed && !ready) { j->kind=Kind::Identity; return true; }
    if(keys(j)) return true;
    unsigned n;
    while(const char* text=inbox.front(n)) {
        const bool busy=handle(text,n,j);
        inbox.pop();
        if(busy || keys(j)) return true;
    }
    while(online && kind!=Group::None && pendingN && outbox.used+3*(2*MaxBox+48)+256<OutboxSize) if(say(j)) return true;
    return false;
}
// Any UTF-8, NUL and controls included, as a JSON string (JsonOut::text takes clean text only).
void rawText(JsonOut& o,const char* s,unsigned n) {
    static const char digits[]="0123456789abcdef";
    o.sep(); o.put('"');
    for(unsigned i=0;i<n;++i) {
        const byte b=byte(s[i]);
        if(b=='"' || b=='\\') { o.put('\\'); o.put(char(b)); }
        else if(b<0x20 || b==0x7f) { o.raw("\\u00"); o.put(digits[b>>4]); o.put(digits[b&15]); }
        else o.put(char(b));
    }
    o.put('"');
}
unsigned rawTextSize(const Line64& l) {
    unsigned size=0;
    for(unsigned k=0;k<l.rawSize();++k) { const byte b=byte(l.raw()[k]); size+=b<0x20||b==0x7f?6:b=='"'||b=='\\'?2:1; }
    return size;
}
}
void memory(void* block) {
    char* p=(char*)block;
    inbox.used=outbox.used=lineUsed=lineN=0;
    inbox.bytes=p; inbox.cap=InboxSize;
    outbox.bytes=p+InboxSize; outbox.cap=OutboxSize;
    lineBytes=(byte*)p+InboxSize+OutboxSize;
}
void begin(const char* uid,const byte seed[32]) {
    if(!lineBytes) return;
    leave();
    ++epoch;
    inbox.used=outbox.used=0; sentN=0;
    byte raw[16];
    copyText(myUid,sizeof myUid,uid && length(uid)==36 && uidOf(uid,raw) ? uid : "");
    if(seed && haveSeed && bytesSame(seed,seedKey,32)) return;
    if(haveSeed) return;                      // an install has one key; another one needs a restart
    haveSeed=seed!=nullptr;
    if(seed) bytesCopy(seedKey,seed,32);
}
const char* chatKey() { return ready && myUid[0] ? identityHex : nullptr; }
bool receive(const Json& root,unsigned ms) {
    char type[40];
    if(!root.object() || !str(root,"type",type,32)) return false;
    static const char prefix[]="chat-";
    for(unsigned i=0;i<5;++i) if(type[i]!=prefix[i]) return false;
    now=ms; ++c.received;
    const unsigned n=unsigned(root.end-root.p);
    if(n>InboxSize/2) { ++c.dropJson; return true; }
    if(!inbox.push(root.p,n)) {
        // Full: somebody floods. A new group matters more than what was said in the old one.
        ++c.dropFull;
        if(same(type,"chat-group")) { inbox.used=0; inbox.push(root.p,n); }
    }
    return true;
}
const char* next(unsigned& n) { return outbox.front(n); }
void sent() { outbox.pop(); }
void lost() {
    inbox.used=outbox.used=0;
    if(kind==Group::None) return;
    ++epoch;                                  // what the worker still has belongs to the old connection
    if(!rejoinDue && !rejoinSent) system("Lost the connection to the server. Reconnecting...");
    rejoinDue=true; rejoinSent=keySent=false;
    keyWanted=!haveKey;
    for(unsigned i=0;i<memberN;++i) { member_[i].check=false; setKx(member_[i],nullptr,nullptr,nullptr); }
    touch();
}
void leaveMatch() {
    if(kind!=Group::Match) return;
    JsonOut o(build,sizeof build);
    o.open('{').key("type").text("chat-leave").key("group").text(groupId).close('}');
    queueOut(o);
    leave();
}
void matchUp(bool connected) { if(kind==Group::Match && connected && !matchConnected) { matchConnected=true; touch(); } }
void tick(unsigned ms,bool online) {
    now=ms;
    if(jobDone()) take(*idleJob());
    if(Job* j=idleJob()) if(work(j,online)) {
        // Set last: a message taken from the queue may have begun another group.
        j->epoch=epoch; j->seed=seedKey; j->identity=identity;
        copyText(j->group,sizeof j->group,groupId);
        submitJob();
    }
    // After what mm said: a group that is already here again needs no asking.
    if(!online || inbox.used) return;
    if(rejoinDue) {
        rejoinDue=false; rejoinSent=true; rejoinAt=ms;
        if(kind!=Group::Match) return;        // a room's group comes back with its room
        JsonOut o(build,sizeof build);
        o.open('{').key("type").text("chat-rejoin").key("group").text(groupId).key("members").open('[');
        for(unsigned i=0;i<memberN;++i) o.text(member_[i].uid);
        o.close(']').close('}');
        queueOut(o);
    } else if(rejoinSent && ms-rejoinAt>RejoinWait) leave();
}
Sent send(const char* text,unsigned ms) {
    static char line[MaxText+1];
    now=ms;
    const unsigned n=chattext::clean(line,sizeof line,text,length(text));
    if(!n) return Sent::Empty;
    if(kind==Group::None || !ready) return Sent::NoGroup;
    if(!usable()) return Sent::NoReaders;
    unsigned keep=0,recent=0;
    for(unsigned i=0;i<sentN;++i) if(ms-sentAt[i]<=60000) sentAt[keep++]=sentAt[i];
    sentN=keep;
    for(unsigned i=0;i<sentN;++i) recent+=ms-sentAt[i]<5000;
    if(recent>=5 || sentN>=30 || pendingN>=MaxPending) return Sent::TooFast;
    sentAt[sentN++]=ms;
    copyText(pending[pendingN++],sizeof pending[0],line);
    addLine(LineKind::Own,find(myUid),line,n,nullptr);
    return Sent::Sent;
}
void notice(const char* text,unsigned ms) {
    static char line[1201];
    now=ms;
    const unsigned n=chattext::clean(line,sizeof line,text,length(text),300,1200);
    if(n) addLine(LineKind::System,nullptr,line,n,nullptr);
}
bool ignored(const byte uid[16]) {
    for(unsigned i=0;i<ignoredN;++i) if(bytesSame(ignored_[i],uid,16)) return true;
    return false;
}
void setIgnored(unsigned i,bool on) {
    byte uid[16];
    if(i>=memberN || me(member_[i]) || !uidOf(member_[i].uid,uid) || on==ignored(uid)) return;
    if(on) {
        if(ignoredN==MaxIgnored) { for(unsigned k=1;k<MaxIgnored;++k) bytesCopy(ignored_[k-1],ignored_[k],16); --ignoredN; }
        bytesCopy(ignored_[ignoredN++],uid,16);
    } else {
        unsigned k=0;
        while(!bytesSame(ignored_[k],uid,16)) ++k;
        for(--ignoredN;k<ignoredN;++k) bytesCopy(ignored_[k],ignored_[k+1],16);
    }
    ignoredChanged=true;
    touch();
}
bool report(unsigned i,const char* reason,unsigned ms) {
    now=ms;
    byte uid[16];
    if(kind==Group::None || i>=memberN || me(member_[i]) || !uidOf(member_[i].uid,uid)) return false;
    // The newest that fit, written oldest first.
    static const Line64* pick[MaxLines];
    const unsigned room=MaxOut-MaxGroup-36-420-160;
    unsigned total=0,bytes=0;
    for(Line64* l=firstLine();l;l=nextLine(l)) if(l->kind==LineKind::Message && bytesSame(l->uid,uid,16) && !(l->seq>>53)) pick[total++]=l;
    unsigned from=total;
    while(from && total-from<20) {
        const unsigned size=rawTextSize(*pick[from-1])+128+60;
        if(bytes+size>room) break;
        bytes+=size; --from;
    }
    if(from==total) { system(member_[i].name," has sent nothing to report."); return false; }
    char why[208],sig[129];
    chattext::clean(why,sizeof why,reason,length(reason),100,200);
    JsonOut o(build,sizeof build);
    o.open('{').key("type").text("chat-report").key("group").text(groupId).key("from").text(member_[i].uid).key("reason").text(why)
        .key("messages").open('[');
    for(;from<total;++from) {
        const Line64& l=*pick[from];
        toHex(sig,l.sig(),64);
        o.open('{').key("seq").num((long long)l.seq).key("text");
        rawText(o,l.raw(),l.rawSize());
        o.key("sig").text(sig).close('}');
    }
    o.close(']').close('}');
    if(!queueOut(o)) return false;
    ++c.reports;
    return true;
}
bool active() { return kind==Group::Room || (kind==Group::Match && matchConnected); }
bool inRoom() { return kind==Group::Room; }
bool usable() { for(unsigned i=0;i<memberN;++i) if(member_[i].hasPair) return true; return false; }
unsigned group() { return kind==Group::None?0:groupNumber; }
unsigned serial() { return serial_; }
unsigned members() { return memberN; }
const Member& member(unsigned i) { return member_[i<MaxMembers?i:0]; }
bool isMe(unsigned i) { return i<memberN && me(member_[i]); }
bool isIgnored(unsigned i) { byte uid[16]; return i<memberN && uidOf(member_[i].uid,uid) && ignored(uid); }
bool allIgnored() {
    unsigned others=0;
    for(unsigned i=0;i<memberN;++i) if(!isMe(i)) { if(!isIgnored(i)) return false; ++others; }
    return others!=0;
}
const char* code() {
    static char room[16];
    if(kind==Group::Room) {                   // room-CODE-n
        const char* s=groupId;
        unsigned n=0;
        while(*s && *s!='-') ++s;
        if(*s) for(++s;*s && *s!='-' && n<sizeof room-1;++s) room[n++]=*s;
        if(*s!='-') n=0;
        room[n]=0;
        return room;
    }
    for(unsigned i=0;i<memberN;++i) if(!isMe(i)) return member_[i].code;
    return "";
}
Line64* firstLine() { return lineN ? (Line64*)lineBytes : nullptr; }
Line64* nextLine(Line64* l) { byte* p=(byte*)l+l->size; return p<lineBytes+lineUsed ? (Line64*)p : nullptr; }
unsigned lineCount() { return lineN; }
unsigned ignoredCount() { return ignoredN; }
const byte (*ignoredList())[16] { return ignored_; }
void setIgnoredList(const byte (*list)[16],unsigned n) {
    ignoredN=n<MaxIgnored?n:MaxIgnored;
    for(unsigned i=0;i<ignoredN;++i) bytesCopy(ignored_[i],list[i],16);
    touch();
}
bool takeIgnoredChanged() { const bool b=ignoredChanged; ignoredChanged=false; return b; }
const Counts& counts() { return c; }
} }
