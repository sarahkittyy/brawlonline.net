// The console's chat (source/wii/chat_core.cpp) against the PC client's own Chat.cpp, on a fake clock.
//   twin: both are the same player (one identity, one group secret). Every event goes to both, and after each
//         one the lines, members, results and everything sent must be equal.
//   pair: they are two players in one room or match behind a small mm, with slow crypto and dropped connections.
//   junk: random, cut and changed bytes into the console's side alone; it must keep working.
#include "test_world.h"
#include "wii/chat_core.h"
#include <cstring>
#include <map>
#include <random>
namespace PC=Online::Chat; namespace CC=Online::ChatCrypto; namespace W=wii::chat;
using std::string; using O=picojson::object; using V=picojson::value;
static std::mt19937_64 rng; static long checks,steps; static string where,lastIn;
static unsigned R(unsigned n) { return unsigned(rng()%n); }
static void dump() { const W::Counts& c=W::counts(); printf("  wii: kind room=%d active=%d members=%u lines=%u key=%s received %u json %u member %u box %u plain %u replay %u sig %u text %u rate %u badkeys %u badgroups %u full %u groups %u\n",W::inRoom(),W::active(),W::members(),W::lineCount(),W::chatKey()?"yes":"no",c.received,c.dropJson,c.dropMember,c.dropBox,c.dropPlain,c.dropReplay,c.dropSignature,c.dropText,c.dropRate,c.badKeys,c.badGroups,c.dropFull,c.groups); for(unsigned i=0;i<W::members();++i) printf("  %s kx %d pair %d\n",W::member(i).name,W::member(i).hasKx,W::member(i).hasPair); for(auto* l=W::firstLine();l;l=W::nextLine(l)) printf("  line %s: %s\n",l->name(),l->text()); }
#define CHECK(x) do { ++checks; if(!(x)) { dump(); printf("FAIL %d: %s [%s] step %ld\n",__LINE__,#x,where.c_str(),steps); exit(1); } } while(0)
#define EQ(a,b) do { ++checks; auto x_=(a); auto y_=(b); if(!(x_==y_)) { dump(); const auto v_=PC::GetView(0); for(auto& m_:v_->members) printf("  pc %s kx %d me %d\n",m_.name.c_str(),m_.has_key,m_.is_me); printf("  last %s\n",lastIn.c_str()); std::ostringstream s_; s_<<"pc <"<<x_<<"> wii <"<<y_<<">"; printf("FAIL %d: %s [%s] step %ld %s\n",__LINE__,#a,where.c_str(),steps,s_.str().substr(0,900).c_str()); exit(1); } } while(0)
// --- what the shims ask for
long long fake_ms=1000000; string test_uid; bool test_connected; std::map<string,string> test_files;
static CC::Key32 twinSecret; static bool haveTwin,twinMode;
namespace Common::Random { void Generate(void* p,size_t n) { if(n==32 && haveTwin) { memcpy(p,twinSecret.data(),32); return; } for(size_t i=0;i<n;++i) ((unsigned char*)p)[i]=(unsigned char)rng(); } }
// --- the worker: at once, or some calls later
static W::Job job; static bool out; static unsigned wait_,slow; static wii::chatcrypto::Random pool={};
namespace wii { namespace chat {
Job* idleJob() { return out?nullptr:&job; }
void submitJob() { out=true; wait_=slow?R(slow):0; }
bool jobDone() { if(!out) return false; if(wait_) { --wait_; return false; } run(job,pool); if(twinMode && job.kind==Kind::NewGroup) { memcpy(twinSecret.data(),job.secret,32); haveTwin=true; } out=false; return true; }
void stir(unsigned,unsigned) {}
} }
static string uid(unsigned n) { char s[40]; snprintf(s,40,"%08x-1111-4111-8111-%012x",n*0x11111111u,n); return s; }
struct Peer { string id,name,code; CC::Key32 seed{}; std::unique_ptr<CC::Identity> key; CC::GroupKey kx{}; std::map<string,CC::GroupKey> old; bool has=false,forged=false; u64 seq=0; CC::Key32 kxShown{}; };
static Peer mkPeer(unsigned n,const string& name) { Peer p; p.id=uid(n); p.name=name; p.code=name.substr(0,4)+"#"+std::to_string(n); for(auto& b:p.seed) b=(u8)rng(); p.key=std::make_unique<CC::Identity>(p.seed); return p; }
static void newKx(Peer& p) { CC::Key32 s; for(auto& b:s) b=(u8)rng(); p.kx=CC::GroupKeyFromSecret(s); p.seq=0; }
static V S(const string& s) { return V(s); }
static string ser(const O& o) { return V(o).serialize(); }
static void toWii(const string& s) { wii::Json r; if(wii::parseJson(s.data(),s.size(),r)) W::receive(r,(unsigned)fake_ms); }
static std::vector<string> wiiOut() { std::vector<string> v; unsigned n; while(const char* t=W::next(n)) { v.emplace_back(t,n); W::sent(); } return v; }
static void quiet(bool online) { for(int i=0;i<400;++i) W::tick((unsigned)fake_ms,online); CHECK(!out); }
static string randomText(int kind) {
    static const char* bits[]={"hello","ggs"," ","  ","\xe3\x81\xad\xe3\x81\x93","\xef\xbd\x97","\xf0\x9f\x98\x80","e\xcc\x81\xcc\x82\xcc\x83\xcc\x84","\xe2\x80\x8b","\xe2\x80\xae","\t","\n","\"","\\","\x01","\xc2\xa0","\xe3\x80\x80","<b>%s%n</b>","\xee\x80\x80","z"};
    string t; const unsigned n=kind==3?60+R(60):R(8); for(unsigned i=0;i<n;++i) t+=bits[R(20)];
    if(kind==1) { t+="\xff"; t+=bits[R(20)]; } if(kind==2) t=string(1+R(300),char('a'+R(26))); if(kind==4) t+=string(1,'\0')+"x"; if(t.size()>300) t.resize(300); return t;
}
// ------------------------------------------------------------------ twin
static Peer me; static std::vector<Peer> others; static string group; static bool isRoom=true; static std::vector<int> order; static bool online=true;
static CC::Sig64 mySig; static CC::Key32 myKx; static bool iHaveKx,published;   // mm shows our key; we sent one since we entered
static O memberOf(const Peer& p,bool mine) {
    O o; o["uid"]=S(p.id); o["displayName"]=S(p.name); o["connectCode"]=S(p.code); o["idKey"]=S(CC::ToHex(p.key->PublicKey()));
    if(mine ? iHaveKx : p.has) { const CC::Key32 kx=mine?myKx:p.kxShown; CC::Sig64 sig=mine?mySig:p.key->Sign(CC::KxSigMessage(group,kx)); if(!mine && p.forged) sig[R(64)]^=1; o["kx"]=S(CC::ToHex(kx)); o["kxSig"]=S(CC::ToHex(sig)); }
    else { o["kx"]=V(); o["kxSig"]=V(); } return o;
}
static string groupJson() { O o; o["type"]=S("chat-group"); o["group"]=S(group); o["kind"]=S(isRoom?"room":"match"); o["you"]=S(me.id); picojson::array a; for(int i:order) a.emplace_back(i<0?memberOf(me,true):memberOf(others[i],false)); o["members"]=V(a); return ser(o); }
static std::map<string,std::vector<std::pair<u64,string>>> heard;   // what each other player reads
static bool readWith(const Peer& p,const CC::GroupKey& own,const string& hex,u64& seq,string& text) {
    auto key=CC::PairKey(own,myKx,group); auto box=CC::FromHex(hex,512); if(!key||!box) return false; auto pl=CC::Open(*key,CC::AssociatedData(group,me.id,p.id),*box); if(!pl) return false;
    auto d=CC::DecodePlaintext(*pl); if(!d || !CC::Verify(me.key->PublicKey(),d->signature,CC::MessageSigMessage(group,me.id,d->seq,d->text))) return false; seq=d->seq; text=d->text; return true;
}
// With the key mm showed last, or an earlier one (a changed chat-group was refused, so the old one still counts).
static bool readBox(const Peer& p,const string& hex,u64& seq,string& text) { if(readWith(p,p.kx,hex,seq,text)) return true; for(auto& [h,k]:p.old) if(readWith(p,k,hex,seq,text)) return true; return false; }
static void compareOut() {
    auto a=online?PC::TakeOutbox():std::vector<string>{},b=online?wiiOut():std::vector<string>{};
    // The link empties the console's 8 KB outbox every frame; a burst of long lines waits for that, in order.
    if(online) for(;;) { quiet(true); auto more=wiiOut(); if(more.empty()) break; b.insert(b.end(),more.begin(),more.end()); }
    EQ(a.size(),b.size());
    for(size_t i=0;i<a.size();++i) {
        V x,y; CHECK(picojson::parse(x,a[i]).empty()); CHECK(picojson::parse(y,b[i]).empty()); CHECK(b[i].size()<=W::MaxOut);
        O ox=x.get<O>(),oy=y.get<O>(); const string type=ox["type"].to_str(); EQ(type,oy["type"].to_str());
        if(type=="chat-send") { O bx=ox["boxes"].get<O>(),by=oy["boxes"].get<O>(); EQ(bx.size(),by.size()); EQ(ox["group"].to_str(),oy["group"].to_str());
            for(auto& [to,v]:bx) { CHECK(by.count(to)); for(auto& p:others) if(p.id==to) { u64 s1,s2; string t1,t2; CHECK(readBox(p,v.to_str(),s1,t1)); CHECK(readBox(p,by[to].to_str(),s2,t2)); EQ(s1,s2); EQ(t1,t2); } } }
        else if(type=="chat-report") {        // the console's packet is smaller: the newest of the same messages
            auto& mx=ox["messages"].get<picojson::array>(); auto& my=oy["messages"].get<picojson::array>(); CHECK(!my.empty() && my.size()<=mx.size()); EQ(ox["from"].to_str(),oy["from"].to_str()); EQ(ox["reason"].to_str(),oy["reason"].to_str());
            if(a[i].size()<3200) EQ(mx.size(),my.size());
            for(size_t k=0;k<my.size();++k) EQ(mx[mx.size()-my.size()+k].serialize(),my[k].serialize());
        } else EQ(x.serialize(),y.serialize());
        if(type=="chat-key") { myKx=*CC::FromHexFixed<32>(oy["kx"].to_str()); mySig=*CC::FromHexFixed<64>(oy["sig"].to_str()); published=true; if(R(8)) iHaveKx=true; }
    }
}
static void compare() {
    auto v=PC::GetView(0); CHECK(v.has_value());
    EQ(v->active,W::active()); EQ(v->room,W::inRoom()); EQ(v->members.size(),(size_t)W::members()); EQ(v->group_number!=0,W::group()!=0); if(v->group_number) EQ(v->code,string(W::code()));
    for(unsigned i=0;i<W::members();++i) { auto& m=v->members[i]; const W::Member& w=W::member(i); EQ(m.uid,string(w.uid)); EQ(m.name,string(w.name)); EQ(m.code,string(w.code)); EQ(m.is_me,W::isMe(i)); EQ(m.has_key,w.hasKx); EQ(m.hidden,W::isIgnored(i)); }
    std::vector<W::Line64*> l; for(auto* p=W::firstLine();p;p=W::nextLine(p)) l.push_back(p); EQ(l.size(),(size_t)W::lineCount());
    size_t used=0; for(auto* p:l) { used+=p->size; CHECK((size_t)p%8==0); } CHECK(used<=W::LineBytes); CHECK(l.size()<=v->lines.size()); if(l.size()<v->lines.size()) CHECK(used+900>W::LineBytes);
    for(size_t i=0;i<l.size();++i) { auto& a=v->lines[v->lines.size()-l.size()+i]; auto& b=*l[i]; EQ((int)a.kind,(int)b.kind); EQ(a.text,string(b.text())); EQ(a.text.size(),(size_t)b.textN); if(a.kind!=PC::Line::Kind::System) { EQ(a.name,string(b.name())); EQ(a.color,(int)b.color); } }
}
static void both(const string& s) {           // one message from mm, finished on both sides
    V v; wii::Json j; const bool pc=picojson::parse(v,s).empty(),w=wii::parseJson(s.data(),s.size(),j); if(pc!=w) return;
    lastIn=s; toWii(s); quiet(online); PC::OnServerMessage(s);
}
static void say(Peer& p,const string& text,int trick) {
    auto key=CC::PairKey(p.kx,myKx,group); if(!key) return;
    u64 seq=trick==1&&p.seq?1+rng()%p.seq:++p.seq; if(trick==9) { p.seq+=rng()>>20; seq=p.seq; }
    auto sig=p.key->Sign(CC::MessageSigMessage(group,p.id,seq,text)); if(trick==2) sig[R(64)]^=1<<R(8);
    auto plain=CC::EncodePlaintext(seq,sig,text); if(trick==3) plain[0]=2; if(trick==4) plain.resize(1+R(73));
    string to=trick==5?p.id:me.id,from=trick==6&&others.size()>1?others[(&p-&others[0]+1)%others.size()].id:trick==7?me.id:p.id;
    CC::Nonce24 n; for(auto& b:n) b=(u8)rng(); auto box=CC::Seal(*key,n,CC::AssociatedData(group,p.id,to),plain); if(trick==8) box[R(box.size())]^=1<<R(8);
    string hex=CC::ToHex(box); if(trick==10) hex.resize(R(hex.size())); if(trick==11) hex[R(hex.size())]='g'; if(trick==12) hex+=string(1100,'0'); if(trick==13) for(char& c:hex) c=(char)toupper(c);
    O o; o["type"]=S("chat-msg"); o["group"]=S(trick==14?group+"x":group); o["from"]=S(from); o["box"]=S(hex); const string s=ser(o); both(s); if(R(6)==0) both(s);
}
static void newGroup() { static int n; isRoom=R(2); group=isRoom?"room-"+string("KFQB")+"-"+std::to_string(++n):"mode.direct-2026-12-20T14:42:55.233Z-"+std::to_string(++n); iHaveKx=published=false; order={-1}; for(size_t i=0;i<others.size();++i) if(R(3)) order.push_back((int)i); std::shuffle(order.begin(),order.end(),rng); for(auto& p:others) { newKx(p); p.kxShown=p.kx.public_key; p.has=R(4)!=0; p.forged=false; } }
static void twin(int rounds,int seed) {
    rng.seed(seed); test_files.clear(); me=mkPeer(1,"alice"); others.clear(); const char* names[]={"bob","carol ","d\xe3\x81\xad\xe3\x81\x93","\xe2\x80\x8b"}; for(int i=0;i<4;++i) others.push_back(mkPeer(i+2,names[i]));
    others.resize(3); twinMode=true; test_uid=me.id; test_files["/on/chat-identity.key"]=CC::ToHex(me.seed)+"\n"; haveTwin=false; slow=3;
    PC::ResetForTesting(me.id); W::begin(me.id.c_str(),me.seed.data()); const string hex=PC::IdentityPublicKeyHex(); quiet(true); CHECK(W::chatKey()); EQ(hex,string(W::chatKey()));
    for(steps=0;steps<rounds;++steps) {
        fake_ms+=125*(3+R(6)); if(!R(150)) fake_ms+=R(2)?20000:130000;
        const unsigned e=R(100); Peer& p=others[R(others.size())];
        if(!group.size() || e<3) { where="group"; newGroup(); test_connected=false; both(groupJson()); }
        else if(e<30) { where="regroup"; const unsigned k=R(10);
            if(k==0) { order={-1}; for(size_t i=0;i<others.size();++i) if(R(3)) order.push_back((int)i); }
            else if(k==1) { p.old[CC::ToHex(p.kx.public_key)]=p.kx; newKx(p); p.kxShown=p.kx.public_key; p.has=true; }
            else if(k==2 && p.old.size()) { const auto put=p.old.begin()->second; p.old[CC::ToHex(p.kx.public_key)]=p.kx; p.kx=put; p.kxShown=p.kx.public_key; p.seq=R(4); p.has=true; }
            else if(k==3) p.has=!p.has; else if(k==4) p.forged=!p.forged;
            else if(k==5) { p.kxShown={}; p.kxShown[0]=R(2); } else if(k==6) { for(auto& b:p.seed) b=(u8)rng(); p.key=std::make_unique<CC::Identity>(p.seed); } else if(k==7) { p.name=randomText(0); for(char& c:p.name) if((u8)c<32) c='_'; p.name=string(Online::ChatText::Truncate(p.name,99,64)); }
            else if(k==8) iHaveKx=published&&R(2); else std::shuffle(order.begin(),order.end(),rng);
            if(k!=5 && p.kxShown==CC::Key32{}) p.kxShown=p.kx.public_key;
            string s=groupJson(); if(!R(8)) { const char* bad[]={"\"kind\"","\"you\"","\"members\"","\"idKey\"","\"displayName\"","\"uid\":\"0"}; const string b=bad[R(6)]; const size_t at=s.find(b); if(at!=string::npos) s[at+2]^=1; }
            both(s); }
        else if(e<62) { where="message"; if(!p.has && R(4)) { p.has=true; p.forged=false; p.kxShown=p.kx.public_key; if(std::find(order.begin(),order.end(),int(&p-&others[0]))==order.end()) order.push_back(int(&p-&others[0])); both(groupJson()); } const int k=R(30),trick=k<15?k:0; if(p.kxShown==p.kx.public_key) for(unsigned i=R(12)?1+R(2):9+R(5);i--;) say(p,randomText(R(12)?R(2)*2:1+R(4)),trick); }
        else if(e<76) { where="send"; for(unsigned i=R(5)?1:6;i--;) { const string t=randomText(R(5)?0:1+R(3)); const string z=t.c_str(); EQ((int)PC::Send(z),(int)W::send(z.c_str(),(unsigned)fake_ms)); } }
        else if(e<80) { where="error"; O o; o["type"]=S(R(6)?"chat-error":"chat-what"); static const char* ops[]={"chat-send","chat-rejoin","chat-key","invalid"}; o["op"]=S(ops[R(4)]); if(R(9)) o["error"]=S(R(5)?"You're sending messages too fast.":string(190+R(30),'e')); else o["error"]=V(3.0); both(ser(o)); }
        else if(e<83) { where="reported"; O o; o["type"]=S("chat-reported"); o["from"]=S(R(4)?p.id:R(2)?uid(77):"x"); both(ser(o)); }
        else if(e<87) { where="lost"; PC::OnConnectionLost(); W::lost(); iHaveKx=false; for(auto& q:others) q.has=false; online=false; }
        else if(e<90) { where="back"; online=true; for(auto& q:others) q.has=R(8)!=0; both(groupJson()); }
        else if(e<93) { where="ignore"; if(W::members()) { const unsigned i=R(W::members()); const bool h=R(2); if(!W::isMe(i)) { PC::SetHidden(W::member(i).uid,h); W::setIgnored(i,h); } } }
        else if(e<96) { where="report"; if(W::members()) { const unsigned i=R(W::members()); const string id=W::member(i).uid; const string why=R(2)?"":"spam \"x\""; EQ(PC::Report(id,why),W::report(i,why.c_str(),(unsigned)fake_ms)); } }
        else if(e<97) { where="notice"; const string t=randomText(R(2)*2); PC::AddNotice(t.c_str()); W::notice(t.c_str(),(unsigned)fake_ms); }
        else if(e<98) { where="leave"; if(online) { PC::LeaveMatchGroup(); W::leaveMatch(); } }
        else if(e<99) { where="none"; O o; o["type"]=S("chat-group"); o["group"]=V(); both(ser(o)); }
        else { where="connected"; test_connected=true; }
        if(!online && !R(3)) { online=true; for(auto& q:others) q.has=R(8)!=0; }
        if(test_connected && online) W::matchUp(true);   // the PC looks only while it is online
        fake_ms+=375; quiet(online); compareOut(); quiet(online); compare();
        // Sends made above are only encrypted on the next visit: both sides must agree on it too.
        compareOut(); quiet(online); compareOut(); compare();
        if(!W::group()) iHaveKx=published=false;   // mm knows no key of someone who enters
    }
    const W::Counts& c=W::counts(); printf("twin %d: %d steps, %ld checks; accepted %u sent %u groups %u reports %u; dropped member %u box %u plain %u replay %u signature %u text %u rate %u keys %u groups %u json %u full %u\n",seed,rounds,checks,c.accepted,c.sent,c.groups,c.reports,c.dropMember,c.dropBox,c.dropPlain,c.dropReplay,c.dropSignature,c.dropText,c.dropRate,c.badKeys,c.badGroups,c.dropJson,c.dropFull);
}
// ------------------------------------------------------------------ pair
struct Seat { string id,name,key,kx,sig; bool in=false; }; static Seat seat[2]; static std::deque<std::pair<int,string>> wire; static int reportsOk,reportsBad;
static void broadcast() { for(int r=0;r<2;++r) if(seat[r].in) { O o; o["type"]=S("chat-group"); o["group"]=S(group); o["kind"]=S(isRoom?"room":"match"); o["you"]=S(seat[r].id); picojson::array a; for(auto& s:seat) if(s.in) { O m; m["uid"]=S(s.id); m["displayName"]=S(s.name); m["connectCode"]=S("AB#1"); m["idKey"]=S(s.key); m["kx"]=s.kx.empty()?V():S(s.kx); m["kxSig"]=s.kx.empty()?V():S(s.sig); a.emplace_back(m); } o["members"]=V(a); wire.push_back({r,ser(o)}); } }
static void mm(int r,const string& s) {
    V v; CHECK(picojson::parse(v,s).empty()); O o=v.get<O>(); const string t=o["type"].to_str(); CHECK(s.size()<=8192);
    if(t=="chat-rejoin") { auto& m=o["members"].get<picojson::array>(); EQ(m.size(),(size_t)2); EQ(m[0].to_str(),seat[0].id); EQ(o["group"].to_str(),group); seat[r].in=true; seat[r].kx.clear(); broadcast(); return; }
    if(!seat[r].in || o["group"].to_str()!=group) return;
    if(t=="chat-key") { seat[r].kx=o["kx"].to_str(); seat[r].sig=o["sig"].to_str(); broadcast(); }
    else if(t=="chat-send") for(auto& [to,b]:o["boxes"].get<O>()) { CHECK(to==seat[!r].id); if(!seat[!r].in || seat[!r].kx.empty()) continue; CHECK(b.to_str().size()>=228 && b.to_str().size()<=1024); O m; m["type"]=S("chat-msg"); m["group"]=S(group); m["from"]=S(seat[r].id); m["box"]=b; wire.push_back({!r,ser(m)}); }
    else if(t=="chat-report") { auto key=CC::FromHexFixed<32>(seat[!r].key); for(auto& m:o["messages"].get<picojson::array>()) { O x=m.get<O>(); auto sig=CC::FromHexFixed<64>(x["sig"].to_str()); const bool ok=sig&&CC::Verify(*key,*sig,CC::MessageSigMessage(group,seat[!r].id,(u64)x["seq"].get<double>(),x["text"].to_str())); ok?++reportsOk:++reportsBad; } O a; a["type"]=S("chat-reported"); a["from"]=S(seat[!r].id); wire.push_back({r,ser(a)}); }
}
static void pair(int rounds,int seed) {
    rng.seed(seed); test_files.clear(); test_uid=uid(8); haveTwin=false; slow=6; test_connected=false; CC::Key32 s; for(auto& b:s) b=(u8)rng();
    { CC::Key32 k; for(auto& b:k) b=(u8)rng(); test_files["/on/chat-identity.key"]=CC::ToHex(k)+"\n"; } PC::ResetForTesting(test_uid); const string pcKey=PC::IdentityPublicKeyHex(); const string wiiUid=uid(9); long said=0,read=0,drops=0;
    W::begin(wiiUid.c_str(),s.data()); quiet(true); seat[0]={test_uid,"pc \xe3\x81\xad",pcKey,"","",false}; seat[1]={wiiUid,"wii",W::chatKey(),"","",false};
    std::vector<string> fromPc,fromWii; bool up[2]={true,true}; string last;
    auto pump=[&](int n) { while(n--) { fake_ms+=16; for(int r=0;r<2;++r) if(up[r]) { if(r==0) for(auto& m:PC::TakeOutbox()) mm(0,m); else { W::tick((unsigned)fake_ms,true); for(auto& m:wiiOut()) mm(1,m); } }
        if(!up[1]) W::tick((unsigned)fake_ms,false);
        while(!wire.empty()) { auto [r,m]=wire.front(); wire.pop_front(); if(!up[r]) continue; if(r==0) PC::OnServerMessage(m); else toWii(m); } } };
    auto texts=[&](int r) { std::vector<string> v; if(r==0) { const auto view=PC::GetView(0); for(auto& l:view->lines) if(l.kind==PC::Line::Kind::Message) v.push_back(l.text); } else for(auto* l=W::firstLine();l;l=W::nextLine(l)) if(l->kind==W::LineKind::Message) v.push_back(l->text()); return v; };
    for(steps=0;steps<rounds;++steps) {
        where="pair"; isRoom=R(2); group=(isRoom?"room-ABCD-":"mode.unranked-")+std::to_string(steps); for(auto& q:seat) { q.in=true; q.kx.clear(); } fromPc.clear(); fromWii.clear();
        test_connected=true; broadcast(); pump(30); W::matchUp(true); pump(20); CHECK(W::usable() && W::active()); CHECK(PC::GetView(0)->active);
        for(int k=0;k<12;++k) {
            if(R(7)==0) {                     // a connection drops; mm, the room or chat-rejoin bring it back
                const int r=R(2); ++drops; up[r]=false; seat[r].in=false; seat[r].kx.clear(); wire.clear(); if(r==0) PC::OnConnectionLost(); else W::lost(); CHECK(!r || !W::usable()); if(r) CHECK(W::send("x",(unsigned)fake_ms)==W::Sent::NoReaders); broadcast(); pump(R(100)); up[r]=true; if(isRoom) { seat[r].in=true; broadcast(); } pump(60);
                CHECK(W::usable()); fromPc=texts(1); fromWii=texts(0); fake_ms+=1000; continue;
            }
            fake_ms+=1400; string t=randomText(R(4)?0:2),clean=Online::ChatText::Clean(t.c_str()).value_or(""); const bool pcSays=R(2);
            if(pcSays) { const bool ok=PC::Send(t.c_str())==PC::SendResult::Sent; EQ(ok,!clean.empty()); if(ok) { fromPc.push_back(clean); ++said; } } else { const bool ok=W::send(t.c_str(),(unsigned)fake_ms)==W::Sent::Sent; EQ(!clean.empty(),ok); if(ok) { fromWii.push_back(clean); ++said; } }
            pump(40); auto a=texts(1),b=texts(0); CHECK(a==fromPc); CHECK(b==fromWii); ++read;
        }
        if(fromPc.size()) { CHECK(W::report(0,"",(unsigned)fake_ms)); pump(10); } if(fromWii.size()) { CHECK(PC::Report(seat[1].id,"")); pump(10); } CHECK(reportsBad==0);
        if(isRoom) { O o; o["type"]=S("chat-group"); o["group"]=V(); PC::OnServerMessage(ser(o)); toWii(ser(o)); } else { PC::LeaveMatchGroup(); W::leaveMatch(); } for(auto& q:seat) q.in=false; pump(30); CHECK(!W::active() && W::lineCount()==0);
    }
    printf("pair %d: %d groups, %ld lines said and read by the other client, %ld dropped connections, %d reported messages verified, %ld checks\n",seed,rounds,said,drops,reportsOk,checks);
}
static void junk(int rounds,int seed) {
    rng.seed(seed); me=mkPeer(1,"alice"); others.clear(); for(int i=0;i<3;++i) others.push_back(mkPeer(i+2,"bob")); slow=4; W::begin(me.id.c_str(),me.seed.data()); quiet(true); online=true;
    for(steps=0;steps<rounds;++steps) {
        fake_ms+=R(200); where="junk"; if(steps%50==0) { newGroup(); for(auto& p:others) p.has=true; toWii(groupJson()); for(int i=0;i<20;++i) W::tick((unsigned)fake_ms,true); for(auto& m:wiiOut()) { V v; picojson::parse(v,m); O o=v.get<O>(); if(o["type"].to_str()=="chat-key") { myKx=*CC::FromHexFixed<32>(o["kx"].to_str()); mySig=*CC::FromHexFixed<64>(o["sig"].to_str()); } } }
        O m; m["type"]=S("chat-msg"); m["group"]=S(group); m["from"]=S(others[R(3)].id); m["box"]=S(CC::ToHex(std::vector<u8>(R(600),(u8)R(256)))); string s=R(2)?groupJson():ser(m);
        const unsigned k=R(5); if(k==0) s.resize(R(s.size())); else if(k==1) for(unsigned i=1+R(6);i--;) s[R(s.size())]=(char)rng(); else if(k==2) s=s.substr(0,R(s.size()))+s.substr(R(s.size())); else if(k==3) s.insert(R(s.size()),string(R(9000),"[{\"0\\u"[R(6)])); else { s.resize(R(400)); for(char& c:s) c=(char)rng(); }
        toWii(s); if(R(3)) W::tick((unsigned)fake_ms,R(9)!=0); if(!R(20)) W::send(s.c_str(),(unsigned)fake_ms); if(!R(40)) W::lost(); if(!R(60)) W::report(R(5),s.substr(0,50).c_str(),(unsigned)fake_ms); if(!R(40)) W::setIgnored(R(5),R(2)); if(!R(90)) W::leaveMatch(); if(R(2)) wiiOut();
        for(auto* l=W::firstLine();l;l=W::nextLine(l)) { CHECK(l->size>=sizeof(W::Line64) && strlen(l->text())==l->textN); }
    }
    while(out) W::tick((unsigned)fake_ms,true); wiiOut(); newGroup(); others[0].has=true; order={-1,0}; toWii(groupJson()); quiet(true); wiiOut(); CHECK(W::usable());
    printf("junk %d: %d messages, still working, %ld checks\n",seed,rounds,checks);
}
int main(int argc,char** argv) { W::memory(aligned_alloc(32,W::MemoryBytes));   // on the heap, so ASan sees every step outside
    const string mode=argv[1]; const int n=atoi(argv[2]),seed=atoi(argv[3]); mode=="twin"?twin(n,seed):mode=="pair"?pair(n,seed):junk(n,seed); }
