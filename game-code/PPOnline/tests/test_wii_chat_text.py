"""Chat's text cleaner and quick chat (chat_text.cpp, chat_quick.cpp) against the PC client's ChatText.cpp and QuickChat.cpp (read with
`git show`): the same bytes, pads, times and answers into both, every output compared. ASan and UBSan. Needs WSL's g++."""
import re,subprocess,sys,tempfile
from pathlib import Path
sys.argv=[sys.argv[0]]+sys.argv[1:]; here=Path(__file__).resolve().parent; root=here.parent
src=(here/"test_wii_chat_core.py").read_text(encoding="utf8"); ns={"__file__":str(here/"test_wii_chat_core.py")}
exec(src[:src.index('KEEP=os.environ')],ns); show,w,SHIMS=ns["show"],ns["w"],ns["SHIMS"]      # the same shims
T=r'''
#include "test_world.h"
#include "BrawlOnline/Online/QuickChat.h"
#include "InputCommon/GCPadStatus.h"
#include "wii/chat_quick.h"
#include <cstring>
#include <random>
namespace QC=Online::QuickChat; namespace CT=Online::ChatText; namespace Q=wii::quick; namespace X=wii::chattext; using std::string;
long long fake_ms=0; std::map<string,string> test_files; static std::mt19937_64 rng; static long checks,step; static unsigned R(unsigned n) { return unsigned(rng()%n); }
#define EQ(a,b) do { ++checks; auto x_=(a); auto y_=(b); if(!(x_==y_)) { std::ostringstream s_; s_<<"pc <"<<x_<<"> wii <"<<y_<<">"; printf("FAIL %d %s step %ld %s\n",__LINE__,#a,step,s_.str().substr(0,400).c_str()); exit(1); } } while(0)
static std::vector<string> a,b; static int answer;
static QC::Result pcSend(const string& t) { a.push_back(t); return (QC::Result)answer; }
static wii::chat::Sent wiiSend(const char* t,unsigned) { b.push_back(t); static const wii::chat::Sent m[]={wii::chat::Sent::Empty,wii::chat::Sent::Sent,wii::chat::Sent::NoGroup,wii::chat::Sent::NoReaders,wii::chat::Sent::TooFast}; return m[answer]; }
namespace Online::Chat { SendResult Send(const string&) { return SendResult::NoGroup; } }
namespace wii { namespace chat { Sent send(const char*,unsigned) { return Sent::NoGroup; } } }
static string cps() { static const unsigned e[]={0x20,0x41,0x7f,0x80,0x9f,0xa0,0xad,0x300,0x301,0x302,0x34f,0x61c,0x115f,0x200b,0x200f,0x2028,0x202f,0x2060,0x3000,0x3042,0x3099,0x3164,0xd7ff,0xe000,0xf8ff,0xfdd0,0xfe0f,0xfe20,0xfeff,0xfffd,0xfffe,0xffff,0x1d173,0x1f600,0x1fffe,0xe0001,0xeffff,0xf0000,0x10fffd};
    string s; for(unsigned n=R(R(6)?14:140);n--;) { unsigned c=R(3)?e[R(39)]+R(3)-1:R(2)?'a'+R(26):R(0x110000); if((c>=0xd800&&c<0xe000)||c>0x10ffff) c='x'; if(c<0x80) s+=(char)c; else if(c<0x800) { s+=(char)(0xc0|c>>6); s+=(char)(0x80|(c&63)); } else if(c<0x10000) { s+=(char)(0xe0|c>>12); s+=(char)(0x80|(c>>6&63)); s+=(char)(0x80|(c&63)); } else { s+=(char)(0xf0|c>>18); s+=(char)(0x80|(c>>12&63)); s+=(char)(0x80|(c>>6&63)); s+=(char)(0x80|(c&63)); } }
    if(!R(4)) for(unsigned k=1+R(3);k--&&s.size();) { const unsigned i=R(s.size()); if(R(2)) s[i]=(char)rng(); else s.resize(i); } return s; }
static void same(const QC::View& v,const Q::View& q) { EQ(v.state==QC::View::State::Open,q.open); if(q.open) { EQ((unsigned)v.group,q.group); EQ((unsigned)v.since_ms,q.since); EQ((unsigned)v.last_press_ms,q.lastPress); } EQ(a.size(),b.size()); if(a.size()) EQ(a.back(),b.back()); if(a.size()>50) { a.clear(); b.clear(); } }
int main(int argc,char** argv) {
    const int n=atoi(argv[1]); rng.seed(atoi(argv[2]));
    for(step=0;step<n;++step) { const string s=cps(); const unsigned p=R(4)?100:1+R(120),by=R(4)?300:1+R(320); auto c=CT::Clean(s,p,by); char o[340]; const unsigned k=X::clean(o,sizeof o,s.data(),s.size(),p,by); EQ(c.value_or(""),string(o)); EQ(c.value_or("").size(),(size_t)k);
        if(c) { EQ((unsigned)CT::CountCodePoints(*c),X::points(o,k)); EQ((unsigned)CT::WordRuboutStart(*c,p),X::wordRubout(o,k,p)); EQ((unsigned)CT::Truncate(*c,p/2,by/2).size(),X::truncate(o,k,p/2,by/2)); } }
    const long cleaned=step; QC::ResetForTesting(pcSend); Q::sendWith(wiiSend); QC::Messages m; for(int i=0;i<16;++i) m[i]=Q::message(i); QC::SetMessages(m); unsigned long long now=1000; bool css=false,vis=false; unsigned held[4]={}; long opened=0,sent=0;
    for(step=0;step<n;++step) {
        now+=R(60)?R(40):R(4000); const unsigned e=R(40);
        if(e==0) { css=R(5)!=0; QC::SetOnCss(css); Q::onCss(css); }
        if(e==1) { picojson::array l; for(int i=R(9)?16:15+R(3);i--;) l.emplace_back(R(3)?string(R(2)?"":"t"+std::to_string(R(99))):cps().substr(0,60)); if(!R(12)) l[0]=picojson::value(3.0); picojson::object o; o["version"]=picojson::value(R(9)?1.0:2.0); o["messages"]=picojson::value(l); string j=picojson::value(o).serialize(); if(!R(9)) j.resize(R(j.size()));
            bool text=true; for(auto& x:l) if(x.is<string>()) { size_t at=0; while(at<x.get<string>().size()) if(!CT::DecodeUtf8(x.get<string>(),&at)) { text=false; break; } }
            if(text) { auto pc=QC::Parse(j); const bool ok=Q::setMessages(j.data(),j.size()); EQ(pc.has_value(),ok); if(pc) QC::SetMessages(*pc); auto g=QC::GetMessages(); for(int i=0;i<16;++i) EQ(g[i],string(Q::message(i))); } }
        if(e==2) vis=R(4)!=0; if(e>3 || vis) { QC::SetChatShown(vis,now); Q::shown(vis,(unsigned)now); }
        answer=R(3)?1:R(5);
        for(int c=-1;c<5;++c) { if(c>=0&&c<4&&!R(3)) { static const unsigned bits[]={1,2,4,8,0x200,0x100}; held[c]=R(3)?0:bits[R(6)]|(R(5)?0:bits[R(6)]); } u16 x=c>=0&&c<4?(u16)held[c]:0x21f,y=x; QC::FilterPad(c,&x,now); Q::filterPad(c,&y,(unsigned)now); EQ(x,y); }
        EQ(QC::Usable(now),Q::usable((unsigned)now)); QC::Result r=QC::Result::None; wii::chat::Sent q=(wii::chat::Sent)99; const size_t before=a.size(); const auto v=QC::Tick(now,&r); const auto& z=Q::tick((unsigned)now,&q); opened+=z.open; const bool called=a.size()!=before; sent+=called; same(v,z); EQ(called,(int)q!=99); if(called) { EQ(r==QC::Result::Sent,q==wii::chat::Sent::Sent); EQ(r==QC::Result::TooFast,q==wii::chat::Sent::TooFast); EQ(r==QC::Result::NoReaders,q==wii::chat::Sent::NoReaders); }
    }
    printf("run %s: %ld texts, %d frames, menu open in %ld, %ld messages sent or refused, %ld checks\n",argv[2],cleaned,n,opened,sent,checks);
}
'''
with tempfile.TemporaryDirectory() as tmp:
    d=Path(tmp); S={**SHIMS,"InputCommon/GCPadStatus.h":"enum { PAD_BUTTON_LEFT=1,PAD_BUTTON_RIGHT=2,PAD_BUTTON_DOWN=4,PAD_BUTTON_UP=8,PAD_BUTTON_B=0x200 };\n"}
    for p,t in S.items(): (d/p).parent.mkdir(parents=True,exist_ok=True); (d/p).write_text("#pragma once\n"+t,newline="\n")
    (d/"picojson.h").write_bytes(show("dolphin/Externals/picojson/picojson.h")); (d/"t.cpp").write_text(T,newline="\n")
    for n in ("Chat","ChatCrypto","ChatText","QuickChat"): (d/f"BrawlOnline/Online/{n}.h").write_bytes(show(f"core/include/BrawlOnline/Online/{n}.h"))
    for n in ("ChatText","QuickChat"): (d/f"{n}.cpp").write_bytes(show(f"core/src/Online/{n}.cpp"))
    F="-O1 -g -w -fsanitize=address,undefined -fno-sanitize-recover=all"; s=w(root)+"/source/wii"; count=int(sys.argv[1]) if len(sys.argv)>1 else 60000
    cc="".join(f"g++ -std=c++20 {F} -I. -I{w(root)}/include -c {f} -o {o}.o & p=\"$p $!\"\n" for f,o in (("ChatText.cpp","a"),("QuickChat.cpp","b"),("t.cpp","t"),(s+"/chat_text.cpp","c"),(s+"/chat_quick.cpp","d"),(s+"/json.cpp","e")))
    (d/"run.sh").write_text(f"cd {w(d)}\np=\"\"\nok() {{ for q in $p; do wait $q || exit 1; done; p=\"\"; }}\n{cc}ok\ng++ {F} *.o -o t || exit 1\nfor s in 1 2 3 4; do ./t {count} $s & p=\"$p $!\"; done; ok\n",newline="\n")
    r=subprocess.run(["wsl","--","bash",w(d)+"/run.sh"],capture_output=True,text=True,encoding="utf8",errors="replace"); done=[l for l in r.stdout.splitlines() if l.startswith("run ")]
    if r.returncode or len(done)!=4: print(r.stdout[-1500:],"\n".join(l[:300] for l in r.stderr.splitlines() if re.search("error|ERROR|#[0-4] ",l))[:2500]); sys.exit(f"FAILED: {len(done)} of 4 runs finished")
    print("\n".join(done))
