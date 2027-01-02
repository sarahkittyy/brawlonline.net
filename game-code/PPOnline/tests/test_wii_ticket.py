"""Windows x64 test with Python 3.12, pyenet==1.3.17 and the pinned ENet submodule.
All UDP traffic stays on loopback. No credentials or external services required.
"""
import ctypes as c
import json
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import enet

root=Path("../..").resolve()
bin_dir=next((root/"toolchains").glob("kuribo-llvm-*/bin"))
lib=root/"dolphin/Externals/enet/enet"
temp=tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
p=Path(temp.name)
(p/"types.h").write_text("#define NULL 0\ntypedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32; "
                         "typedef signed char s8; typedef short s16; typedef int s32; typedef float f32; "
                         "typedef unsigned long long u64; typedef long long s64; typedef double f64;")
wrapper=p/"driver.cpp"
wrapper.write_text(r"""
// No CRT in the standalone Windows test DLL.
extern "C" { int _fltused = 0; }
#include "wii/menu.h"
#include "wii/play.h"
#include "wii/link.h"
#include "wii/stage_session.h"
#include "wii/rooms_api.h"
namespace wii { namespace roomsCode { const Api* api; bool refused; } }   // no room block here: Direct and Unranked
using namespace wii;
static Transport net;
static Lobby& lobby=wii::room;
static bool blue;
#define API extern "C" __declspec(dllexport)
API void setBlue() { blue=true; }
API int inspectStart(char* buf,unsigned n) {
    static StartData data;
    return readStart(buf,n,data)?int(data.count):0;
}
API int inspectHolds(char* buf,unsigned n,unsigned* out) {
    static StartData data;
    if(!readStart(buf,n,data)) return 0;
    for(unsigned i=0;i<4;++i) out[i]=data.holds[i];
    out[4]=data.holdsUntil;
    return 1;
}
API int inspectHold(char* buf,unsigned n) {
    Match m={}; m.remotePort=2; m.host=true;
    Pick parsed={}; Offer extra={};
    if(parseRoom(buf,n,m,parsed,&extra,0)!=StateMessage) return -1;
    return int(extra.status.hold)|extra.status.holdKnown<<16|extra.status.holdAfter<<17;
}
API int inspectPointer(char* buf,unsigned n,int x,int y) {
    Match m={}; m.remotePort=2; m.host=true;
    Pick parsed={};
    if(parseRoom(buf,n,m,parsed)!=StateMessage) return -1;
    auto& p=parsed.hand;
    if(!p.on) return 0;
    return p.x==x && p.y==y?1:-2;
}
// A set's stage steps as parsed: -1 for a refused message, else game, alternate, count and the stages.
API int inspectSteps(char* buf,unsigned n,unsigned char* out) {
    Match m={}; m.remotePort=2; m.host=true;
    Pick parsed={};
    static Offer extra; extra=Offer{};
    if(parseRoom(buf,n,m,parsed,&extra,0)!=StateMessage) return -1;
    const GsMessage& g=extra.steps;
    out[0]=g.game; out[1]=g.asl; out[2]=g.aslHigh; out[3]=g.actions.count;
    for(unsigned i=0;i<64;++i) out[4+i]=g.actions.stage[i];
    return g.actions.count;
}
// Ranked's ping check beside them: the round trip + 1 and the answer. And how a match ended: quality 1, any other leave 0.
API int inspectPing(char* buf,unsigned n) {
    Match m={}; m.remotePort=2; m.host=true;
    Pick parsed={};
    static Offer extra; extra=Offer{};
    return parseRoom(buf,n,m,parsed,&extra,0)!=StateMessage?-1:extra.steps.ping|extra.steps.pingAnswer<<16|extra.steps.game<<24;
}
API int inspectEnd(char* buf,unsigned n,unsigned index) {
    Match m={}; m.remotePort=2; m.host=true;
    Pick parsed={};
    static Offer extra; extra=Offer{};
    const Control c=parseRoom(buf,n,m,parsed,&extra,index);
    return c==LeaveMessage?extra.quality:c==DesyncMessage?2:-1;
}
API int freshHand(char* buf,unsigned n,unsigned index) {
    Match m={};
    m.remotePort=1; m.host=false;
    Pick parsed={};
    Offer extra={};
    Control status=parseRoom(buf,n,m,parsed,&extra,index);
    return (status==HandMessage || status==StateMessage) &&
           !parsed.ready && !extra.haveInit && !extra.configured &&
           parsed.hand.on && parsed.hand.x==101 && parsed.hand.y==100;
}
// The host's match setup, read by the player who joins: its stage and both fighters, 0 for none, -1 for a refused message.
API int inspectSetup(char* buf,unsigned n) {
    Match m={}; m.remotePort=1; m.host=false;
    Pick parsed={};
    static Offer extra; extra=Offer{};
    if(parseRoom(buf,n,m,parsed,&extra,0)!=StateMessage) return -1;
    const Setup& s=extra.setup;
    return extra.configured?int(s.stage|s.player[0].kind<<8|s.player[1].kind<<16|s.player[1].costume<<24):0;
}
API int inspectRoom(char* buf,unsigned n,unsigned index) {
    Match m={};
    m.remotePort=2;
    m.host=true;
    Pick parsed={};
    Offer extra={};
    Control status=parseRoom(buf,n,m,parsed,&extra,index);
    if(status==HandMessage)
        return parsed.hand.on && !parsed.ready && !extra.configured && !extra.haveInit ? 4 : -1;
    // A stock host's envelope after Game Set: live, with last game's lock never applied.
    if(status==StateMessage && !parsed.ready && parsed.css==255 && parsed.kind==255 && parsed.stage==65535)
        return parsed.hand.on && !extra.configured && !extra.haveInit ? 4 : 5;
    return status==StateMessage && extra.smallPieces?3:status;
}
// Synthetic hook confirmations, never compiled into the REL.
API int gate(unsigned now) {
    if(!lobby.inputsActive && !lobby.connectInputs(blue?55:99,now)) return 0;
    Barrier& b=lobby.barrier;
    bool host=lobby.match.host;
    if(!b.local.atS) b.enter(0xabcdef12,0x33445566,host);
    if(!host && lobby.peerStatus.atS) b.local.applied=true;
    if(b.countdown) b.local.atStart=true;
    return b.observe(lobby.peerStatus,host,now,10,link1v1.ready());
}
API int stage() {
    static PPOM::Session s;
    s.state=PPOM::SS_LOBBY; s.mode=PPOM::MODE_DIRECT; s.game=1; s.numPlayers=2;
    s.players[0].present=true;
    if(stageSession(lobby,s) || s.seq) return 0;
    s.players[1].present=true;
    if(!stageSession(lobby,s) || stageSession(lobby,s)) return 0;
    return s.seq==1 && s.state==PPOM::SS_MATCH_READY && s.stageKind==65 &&
           s.asl==4 && s.special.aslHigh==1 &&
           s.players[lobby.match.localPort-1].charKind==(blue?7:3) &&
           ((unsigned char*)&s.players[lobby.match.remotePort-1].pv)[59]==!blue;
}
static Play play;
static unsigned value,expected,saves[7],presented;
static bool save(void*,int slot,int) { saves[slot]=value; return true; }
static bool load(void*,int slot,int) { value=saves[slot]; return true; }
static bool simulate(void*,int,const unsigned char* own,const unsigned char* remote,bool replay) {
    value=value*1664525+own[0]+remote[0]+remote[63];
    if(!replay) ++presented;
    return true;
}
API int frame(unsigned f) {
    Link& link=link1v1;
    if(link.next>f) return 1;
    if(link.submitted==f) {
        if(!f && !play.start(link,{nullptr,save,load,simulate})) return -1;
        Link::Pad pad={};
        pad.data[0]=f; pad.data[63]=blue;
        if(!link.submit(f,pad) || !play.advance()) return -1;
        expected=expected*1664525+2*f+!blue;
    }
    if(!play.reconcile()) return -1;
    if(link.next<=f) return 0;
    if(f==119 && !play.sim.corrections) return -1;
    return value==expected && presented==f+1 ? 1:-1;
}
API int isHost() { return lobby.match.host; }
API int configure() { return lobby.configure(0xfedcba98u,65,0x104); }
API unsigned seed(unsigned i) { return lobby.agreed.configured?lobby.seeds[i]:0; }
API int configured() {
    return lobby.agreed.configured && lobby.agreed.setup.stage==65 &&
        lobby.agreed.setup.asl==0x104 && lobby.agreed.seed==0xfedcba98u;
}
static int observed;
static void receiveHint(int frame,unsigned seq,const unsigned char* pad) {
    observed=frame==0x1020304 && seq==0 && pad[2]==(blue?1:2) && !pad[0x39] ? 1 : -1;
}
API int startRoom(unsigned now) {
    if(!lobby.start(net,now)) return 0;
    observed=0;
    lobby.inputs.hint=receiveHint;
    lobby.inputs.clearGone=true;
    return !lobby.suggest(42,nullptr);
}
API int exchange() {
    unsigned char pad[64]={};
    pad[2]=blue?2:1;
    pad[0x39]=1;
    if(!lobby.inputs.sent) lobby.suggest(0x1020304,pad);
    return observed;
}
API int rematchTimer(unsigned now) {
    static Transport channel{};
    static Lobby test{};
    channel.set(Playing);
    test.net=&channel;
    test.state=BothLocked;
    test.inputsActive=test.agreed.configured=test.agreed.seeded=test.barrier.started=true;
    test.heard=now-6900;
    test.seen=true;
    test.pongs=1;
    return test.nextGame(now) && test.heard==now && !test.nextGame(now+1)
        && test.step(now+7199)==Present && test.step(now+7200)==Silent;
}
API int room(unsigned now) { return lobby.step(now); }
static PPOM::Local gameLocal;
API int pick(unsigned kind) {
    auto& local=gameLocal;
    auto& b=local.lockIn;
    ++b.seq;
    b.ready=1; b.game=1; b.cssChar=kind; b.charKind=kind; b.costume=2;
    b.stagePick=0x41; b.asl=4; local.lockAslHigh=1;
    local.lockPad=8;
    static PPOM::Mailbox idle={};
    menu.tick(idle,menu.now,&local);
    if(menu.lockSeen==b.seq) return 0;
    local.lockPad=blue?7:3;
    menu.tick(idle,menu.now,&local);
    return menu.lockSeen==b.seq && lobby.local.ready && lobby.local.kind==kind;
}
API int remoteKind() {
    return gameLocal.remoteReady && lobby.remote.stage==0x41 && lobby.remote.asl==0x104 &&
      lobby.remote.controls[59]==!blue && lobby.remote.costume==2 ? (int)lobby.remote.kind : -1;
}
API unsigned token() { return ticketResult()->localToken; }
API void clearRx() { while(net.receive()) net.release(); }
API void leave() { lobby.leave(); }
API int fragment(char* data,unsigned n) {
    return lobby.parts.add((unsigned char*)data,n);
}
API const char* joined() { return lobby.parts.text; }
API int begin(unsigned ms, unsigned local, unsigned remote, int mode, const char* uid, const char* key, const char* lan) {
    net.tx.head=net.tx.tail=net.rx.head=net.rx.tail=0;
    net.server={0x7f000001,(unsigned short)remote};
    net.port=(unsigned short)local;
    net.set(Searching);
    Identity id={uid,key,blue?"BLUE#1":"RED#1",blue?"Blue":"Red","0.1.0","dev","Project+:00000000000000000000000000000000"};
    unsigned char code[32];
    unsigned count=mode==Direct ? lookupBytes(blue?"RED#1":"BLUE#1",code,sizeof(code)) : 0;
    return beginTicket(net,ms,id,(Request)mode,lan,code,count);
}
static PPOM::Mailbox mb;
API void pointerMode(int mode) {
    gameLocal.ownCursor={};
    if(mode==1) gameLocal.ownCursor={1,7,255,0,-4200,4096};
    if(mode>=3) lobby.moveHand(true, (blue?1.f:-1.f)*(mode-12),mode-15.f);
    else lobby.moveHand(mode==2,blue?12.5f:-20.f,blue?-10.f:9.f);
}
API int pointerSeen(unsigned ms,int mode) {
    const auto& c=gameLocal.cursors[lobby.match.remotePort-1];
    if(gameLocal.cursors[lobby.match.localPort-1].state) return -1;
    if(mode==1) return c.state==1 && c.page==7 && c.turns==255 && c.x==-4096 && c.y==4096;
    if(mode>=3) return !c.state && lobby.visibleHand(ms)
        && lobby.remote.hand.x==(blue?-64:64)*(mode-12) && lobby.remote.hand.y==64*(mode-15);
    if(mode==2) return !c.state && lobby.visibleHand(ms) && !lobby.visibleHand(lobby.stateAt+1000)
        && lobby.remote.hand.x==(blue?-1280:800) && lobby.remote.hand.y==(blue?576:-640);
    return !c.state && !lobby.visibleHand(ms);
}
static Identity profile;
static const char* opponent;
static void command(unsigned ms,unsigned cmd,unsigned mode=0) {
    mb.respSeen=mb.respCount;
    auto& req=mb.req[mb.reqWrite%PPOM::REQ_SLOTS];
    req.seq=++mb.reqWrite;
    req.cmd=cmd;
    if(cmd==PPOM::CMD_FIND_OPPONENT) {
        auto& q=*(PPOM::FindOpponent*)req.payload;
        q.mode=mode;
        const char* code=opponent;
        for(int i=0;i<PPOM::CODE_LEN;++i) {
            unsigned ch=*code?*code++:0;
            if(blue && ch>='A' && ch<='Z') ch+='a'-'A';
            q.code[i]=ch && blue?ch+0xfee0:ch;
        }
    }
    menu.tick(mb,ms,&gameLocal);
}
API int inviteRoute(const char* code,int direct) {
    static PPOM::Local seat;
    seat.directNumber=99; seat.directJoin=255; seat.seq=10;
    for(auto& c:seat.directPrefix)c='Z';
    bool ok=queueInvite(seat,direct?Direct:Unranked,code);
    if(!ok) return seat.directJoin==255 && seat.seq==10 && seat.directNumber==99 &&
        seat.directPrefix[0]=='Z' ? 0 : -1;
    if(seat.directJoin!=0 || seat.seq!=11) return -1;
    for(unsigned i=0;i<4;i++) {
        char expected=direct && *code!='#'?*code++:0;
        if(seat.directPrefix[i]!=expected) return -1;
    }
    return seat.directNumber;
}
API int startup(unsigned start,int scenario) {
    Identity user={"local","test","RED#1","Red","1","dev","Project+"};
    const char* lan="127.0.0.1:43323";
    net.set(Opening);
    if(scenario==4) user.game=nullptr;
    if(scenario==5) user.connectCode="!";
    bool accepted=menu.connect(net,user,lan,start);
    if(scenario>=4) return !accepted && !menu.opening && !menu.net;
    if(!accepted || menu.connect(net,user,lan,start)) return 0;
    command(start+1,PPOM::CMD_GET_ONLINE_STATUS);
    if(mb.resp.payload[0] || menu.net) return 0;
    if(scenario==0) net.set(Searching);
    if(scenario==1) net.set(Failed);
    if(scenario==3) menu.detach();
    command(start+(scenario==2?10000:2),PPOM::CMD_GET_ONLINE_STATUS);
    bool ok=!menu.opening && (scenario==0 ?
        mb.resp.payload[0]==1 && menu.net==&net && !menu.needsClose :
        !mb.resp.payload[0] && !menu.net && !menu.account && menu.needsClose==(scenario!=3));
    menu.detach();
    return ok && !menu.account && !menu.lan && !menu.net && !menu.needsClose;
}
API int menuStart(unsigned local,unsigned remote,const char* uid,const char* key,const char* lan,
                  const char* selfCode,const char* peerCode,int unranked) {
    opponent=peerCode;
    net.tx.head=net.tx.tail=net.rx.head=net.rx.tail=0;
    net.server={0x7f000001,(unsigned short)remote};
    net.port=(unsigned short)local;
    net.set(Searching);
    command(100,PPOM::CMD_GET_ONLINE_STATUS);
    if(mb.resp.payload[0]!=0) return -1;
    profile={uid,key,selfCode,blue?"Blue":"Red","0.1.0","dev","Project+:00000000000000000000000000000000"};
    if(!menu.attach(net,profile,lan)) return -2;
    command(100,PPOM::CMD_GET_ONLINE_STATUS);
    if(mb.resp.payload[0]!=1) return -3;
    command(100,PPOM::CMD_FIND_OPPONENT,PPOM::MODE_RANKED);      // the rooms' block plays it: refused without
    if(mb.resp.payload[0]!=PPOM::MM_ERROR || net.tx.front() || menu.ticket!=Off) return -4;
    command(100,PPOM::CMD_FIND_OPPONENT,unranked?PPOM::MODE_UNRANKED:PPOM::MODE_DIRECT);
    return mb.resp.cmd==PPOM::CMD_GET_MATCH_STATE && mb.resp.payload[0]==PPOM::MM_MATCHMAKING;
}
// ticket.cpp uses the emulator arena in this test. Lobby packets must
// never overwrite the private rollback journal, even when fragmented.
namespace wii { unsigned char* journalStorage(unsigned); char* roomScratch(unsigned); }
API int separateStorage() {
    auto journal=wii::journalStorage(17284);
    auto wire=wii::roomScratch(16386);
    if(!journal || !wire || wii::journalStorage(32768) || wii::roomScratch(32768)) return 0;
    return journal+17284<=reinterpret_cast<unsigned char*>(wire);
}
API int peerMatches(const char* name,const char* code) {
    const auto& s=*(const PPOM::MatchState*)mb.resp.payload;
    if(!gameLocal.seq || gameLocal.state!=PPOM::LS_CONNECTED ||
       gameLocal.localPort+1!=lobby.match.localPort || gameLocal.disconnected) return 0;
    if(s.mmState!=PPOM::MM_CONNECTION_SUCCESS || s.role!=(lobby.match.host?1:2)) return 0;
    for(unsigned i=0;i<PPOM::NAME_LEN;++i) {
        if(s.peerName[i]!=gameLocal.peerName[i] || s.peerName[i]!=*name) return 0;
        if(*name) ++name;
    }
    for(unsigned i=0;i<PPOM::CODE_LEN;++i) {
        if(s.peerCode[i]!=*code) return 0;
        if(*code) ++code;
    }
    return 1;
}
API int menuTick(unsigned now) {
    command(now,PPOM::CMD_GET_MATCH_STATE);
    if(!menu.inRoom) return menu.needsClose?-10:-1;
    lobby.inputs.hint=receiveHint;
    lobby.inputs.clearGone=true;
    if(lobby.state==Present && mb.resp.payload[0]!=PPOM::MM_CONNECTION_SUCCESS) return -11;
    return lobby.state;
}
API int punch(unsigned ms) { return beginPeer(ms); }
API int poll(unsigned ms) { return pollTicket(ms); }
API void cancel() { cancelTicket(); }
API int readTx(char* buf) {
    Packet* q=net.tx.front();
    if(!q) {
        if(net.state()==Switching) net.set(Playing);
        return 0;
    }
    int n=q->size;
    for(int i=0;i<n;i++) buf[i]=q->bytes[i];
    net.tx.pop();
    return n;
}
API int writeRx(char* buf,unsigned n) {
    Packet* q=net.rx.reserve();
    if(!q || n>MaxUdp) return 0;
    q->source=net.state()==Playing ? net.peer : net.server;
    q->size=n;
    for(unsigned i=0;i<n;i++) q->bytes[i]=buf[i];
    net.rx.publish();
    return 1;
}
API int endpoint() {
    const Match* m=ticketResult();
    return m && m->localPort==1 && m->remotePort==2 && m->host &&
        m->opponent.same(net.peer) && net.peer.ip==0x7f000001 ? net.peer.port : 0;
}
API unsigned peerPort() {
    const Match* m=ticketResult();
    return m && m->opponent.same(net.peer) && net.peer.ip==0x7f000001 ? net.peer.port : 0;
}
API const char* matchId() { return ticketResult()?ticketResult()->id:nullptr; }
API int parse(char* buf,unsigned n) {
    Match match;
    return parseReply(buf,n,InQueue,"red",match);
}
API int peerUnit(char* buf,unsigned n,unsigned index) {
    Match m={};
    if(parseReply(buf,n,InQueue,"red",m)!=Matched || index>=25) return -1;
    return index<16?m.peerName[index]:m.peerCode[index-16];
}
""")
runtime=p/"memory.c"
runtime.write_text("""
#include <string.h>
void* memcpy(void* d,const void* s,size_t n) {
    for(size_t i=0;i<n;i++) ((char*)d)[i]=((const char*)s)[i];
    return d;
}
void* memset(void* d,int value,size_t n) {
    for(size_t i=0;i<n;i++) ((char*)d)[i]=(char)value;
    return d;
}
""")
units=[lib/(name+".c") for name in ("host","list","packet","peer","protocol")]
units.extend(Path("source/wii")/(name+".cpp") for name in ("json","rules","game_ticket","enet_context","mm","udp","response","ticket","lobby","setup","link","stage_session","inputs","menu","prediction","rollback","play"))
objs=[]
for f in [wrapper,runtime,*units]:
    obj=p/(f.stem+".obj")
    subprocess.run([bin_dir/"clang.exe","--target=x86_64-pc-windows-msvc","-U_WIN32","-DWII_TEST_MMCLIENT",
        "-DWII_TEST_ARENA","-DWII_HOST_TEST=1","-fno-rtti",
        "-O2","-fno-builtin","-fno-stack-protector","-Iinclude/wii/compat","-Iinclude","-I"+str(p),
        "-I"+str(lib/"include"),"-c",f,"-o",obj],check=True)
    objs.append(obj)
dll=p/"test.dll"
subprocess.run([bin_dir/"lld.exe","-flavor","link","/dll","/noentry","/nodefaultlib",
                "/out:"+str(dll),*objs],check=True)
client=c.CDLL(str(dll))
assert client.inviteRoute(None,0)==1
assert client.inviteRoute(b"AB#1",0)==0
for prefix in ("AB","ABC","ABCD"):
    for number in (1,9,10,99,100,999,1000,9999):
        code=f"{prefix}#{number}".encode()
        assert client.inviteRoute(code,1)==(number if len(code)<=8 else 0)
for code in (None,b"",b"X#2",b"ABCDE#2",b"AB#",b"AB#0",b"AB#01",b"AB#10000",b"ab#1",b"AB#1!"):
    assert client.inviteRoute(code,1)==0
print("PASS 36 Direct invite and Unranked queue cases")
for start in (0, 1, 0xfffffff0, 0xffffffff):
    for scenario in range(6):
        assert client.startup(start,scenario)==1, (start,scenario)
print("PASS 24 socket startup, cancellation, timeout, invalid profile and clock-wrap cases")
loop="127.0.0.1"
address=enet.Address(loop.encode(),0)
host=enet.Host(address,4,3,0,0)
port=host.address.port
print("Local ENet server",port)
players=[
    dict(uid="blue",port=2,isLocalPlayer=False,ipAddress="203.0.113.2:42002",
         ipAddressLan="127.0.0.1:43002",chatMessages=["z"*110]*16),
    dict(uid="red",port=1,isLocalPlayer=True,ipAddress="203.0.113.2:42001")]
match=dict(type="get-ticket-resp",matchId="local-1",isHost=True,players=players,
           stages=[1,2,3],rules={"teams":False,"names":["blue","red"]})
ack=dict(type="create-ticket-resp")
def data(obj):
    return json.dumps(obj,separators=(",",":")).encode()
def parse(obj):
    raw=data(obj) if isinstance(obj,dict) else obj
    return client.parse(raw,len(raw))
assert parse(match)==5
for ascii_only in (True,False):
    for name,expected in [("Ren\u00e9\u30a2","Ren\u00e9\u30a2"),("A\U0001f4a5B","A?B"),
                          ('a"b\\c','a"b\\c'),("A\nB","A?B"),("a"*30,"a"*15),("","")]:
        for reverse in (False,True):
            pair=[dict(players[0],displayName=name,connectCode="BLUE#123"),
                  dict(players[1],displayName="local",connectCode="RED#1")]
            raw=json.dumps(dict(match,players=pair[::-1] if reverse else pair),
                           ensure_ascii=ascii_only,separators=(",",":")).encode()
            got=[client.peerUnit(raw,len(raw),i) for i in range(25)]
            assert got==list(map(ord,expected.ljust(16,"\0")+"BLUE#123\0")),got
print("PASS 24 peer labels across seat order, raw UTF-8 and JSON escapes")
for bad in [dict(match,players=players[:1]),dict(match,players=players*2),
            dict(match,players=[dict(players[0],isLocalPlayer=True),players[1]]),
            dict(match,players=[players[0],dict(players[1],uid="alien")]),
            dict(match,players=[dict(players[0],port=1),players[1]]),
            dict(match,players=[dict(players[0],ipAddress="256.0.0.1:65536"),players[1]]),
            data(match)[:-1],data(match)+b'!',b'{"type":"get-ticket-resp","type":"a"}']:
    assert parse(bad)==10, bad
def exercise(mode,replies,expected,drop=False):
    with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as sock:
        sock.bind((loop,0))
        sock.setblocking(False)
        local=sock.getsockname()[1]
        start=time.monotonic()
        state=client.begin(100,local,port,mode,b"red",b"fake",f"127.0.0.1:{local}".encode())
        assert state==1,state
        sent=False
        buf=c.create_string_buffer(1472)
        while time.monotonic()-start<4:
            now=100+int(1000*(time.monotonic()-start))
            state=client.poll(now)
            while True:
                size=client.readTx(buf)
                if not size: break
                if drop: drop=False
                else: sock.sendto(buf.raw[:size],(loop,port))
            event=host.service(1)
            if event.type==enet.EVENT_TYPE_RECEIVE:
                assert event.channelID==0 and event.peer.address.port==local
                req=json.loads(event.packet.data)
                assert req["type"]=="create-ticket" and req["netcode"]==2
                assert req["platform"]=="wii" and req["engine"]=="wii-native"
                assert req["search"]==dict(mode=mode,connectCode=list("\uff22\uff2c\uff35\uff25\uff03\uff11".encode("shift_jis")) if mode==2 else [])
                assert not sent
                sent=True
                for r in replies:
                    event.peer.send(0,enet.Packet(data(r),enet.PACKET_FLAG_RELIABLE))
                host.flush()
            for _ in range(4):
                try: payload,src=sock.recvfrom(1600)
                except BlockingIOError: break
                assert src==(loop,port)
                assert client.writeRx(payload,len(payload))
            if state>=5: break
            if expected==7 and sent and not replies:
                state=client.poll(now+5001)
                break
        assert sent and state==expected,(sent,state,expected)
        assert client.endpoint()==(43002 if expected==5 else 0)
        client.cancel()
exercise(2,[ack,match],5,True)
exercise(1,[dict(ack,error="denied")],9)
exercise(2,[match],10)
exercise(1,[ack,dict(type="get-ticket-resp",error="declined")],9)
exercise(2,[],7)
exercise(1,[ack,match],5)
def after_another(gone):
    """Searches from one port, `gone` of them given up before the server's answer was there: the server goes on answering those,
    and the next search must wait for its own answer."""
    server=enet.Host(enet.Address(loop.encode(),0),8,3,0,0)
    port=server.address.port
    with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as sock:
        sock.bind((loop,0))
        sock.settimeout(1)
        local=sock.getsockname()[1]
        buf=c.create_string_buffer(1472)
        late=[]
        def ask(now):
            assert client.begin(now,local,port,1,b"red",b"fake",b"x")==1
            client.poll(now)
            size=client.readTx(buf)
            assert size
            sock.sendto(buf.raw[:size],(loop,port))
            for _ in range(20): server.service(1)
        for i in range(gone):
            ask(500+i*700)
            late.append(sock.recvfrom(1600)[0])
            client.cancel()
        ask(9000)
        own=sock.recvfrom(1600)[0]
        assert own not in late
        for payload in late*2:
            assert client.writeRx(payload,len(payload))
            assert client.poll(9010)==1 and not client.readTx(buf)  # neither given up nor confirmed
        for payload in (own,*late): assert client.writeRx(payload,len(payload))
        assert client.poll(9020)==2 and client.readTx(buf)          # connected: the search goes out
        assert client.poll(9030)==2
        client.cancel()
for gone in (1,2,3): after_another(gone)
print("PASS 3 searches after others that were given up before the server's answer")
assert client.begin(0xffffff00,42001,port,2,b"red",b"fake",b"")==1
assert client.poll(10000)==7
client.cancel()
assert client.poll(10001)==6
print("PASS Direct, Unranked, loss, fragmentation, LAN, rejection, malformed replies, timeouts, cancel")
# Run only with an isolated, local staging instance and disposable users.
def staging_pair(red,blue,mm_port,mode):
    client.matchId.restype=c.c_char_p
    with tempfile.TemporaryDirectory() as d, socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as sock:
        user=Path(d)/"blue.json"
        user.write_text(json.dumps(blue),encoding="utf8")
        sock.bind((loop,0))
        local=sock.getsockname()[1]
        sock.setblocking(False)
        assert red["connectCode"]=="RED#1" and blue["connectCode"]=="BLUE#1"
        assert client.begin(100,local,mm_port,mode,red["uid"].encode(),red["playKey"].encode(),
                            f"127.0.0.1:{local}".encode())==1
        args=[root/"server/target/debug/mmclient.exe","search","--server",f"{loop}:{mm_port}",
              "--punch","--user-json",user,"--lan-ip",loop,"--timeout-secs","12","--mode",
              "direct" if mode==2 else "unranked"]
        if mode==2: args+=["--code","RED#1"]
        buf=c.create_string_buffer(1472)
        start=time.monotonic()
        with subprocess.Popen(args,stdout=subprocess.PIPE,stderr=subprocess.PIPE) as proc:
            phases=[]
            destination=mm_port
            while time.monotonic()-start<13:
                now=100+int(1000*(time.monotonic()-start))
                state=client.poll(now)
                if state==5:
                    destination=client.peerPort()
                    state=client.punch(now)
                if not phases or state!=phases[-1]: phases.append(state)
                while True:
                    size=client.readTx(buf)
                    if not size: break
                    sock.sendto(buf.raw[:size],(loop,destination))
                for _ in range(4):
                    try: payload,src=sock.recvfrom(1600)
                    except BlockingIOError: break
                    except ConnectionResetError:
                        # mmclient closes 300 ms into the core's 500 ms settle.
                        if state==14 and proc.poll()==0: break
                        raise
                    if src!=(loop,destination): continue
                    assert client.writeRx(payload,len(payload))
                if state>=5 and state not in (13,14): break
                time.sleep(0.002)
            out,err=proc.communicate(timeout=15)
            print("staging",mode,"states",phases,"mmclient exit",proc.returncode,flush=True)
            if out and proc.returncode: print(json.loads(out).get("error"))
            assert proc.returncode==0 and state==15
            other=json.loads(out)
            assert other["p2p"]["connected"]
            ticket=other["ticketResponse"]
            assert ticket["matchId"]==client.matchId().decode()
            assert client.peerPort()==other["localPort"]
            assert any(p["uid"]==red["uid"] and p["ipAddress"]==f"{loop}:{local}" for p in ticket["players"])
            print("PASS same match ID, both UDP endpoints and ENet P2P",flush=True)
            client.cancel()
            return ticket["matchId"]

def fragments():
    client.joined.restype=c.c_void_p
    for width in (541,1193):
        text=bytes(range(256))*63
        pieces=[text[i:i+width] for i in range(0,len(text),width)]
        for i in reversed(range(len(pieces))):
            pkt=b"F"+bytes([11,12,13,14,i,len(pieces)])+pieces[i]
            assert client.fragment(pkt,len(pkt))==(len(text) if i==0 else 0)
            if i: assert client.fragment(pkt,len(pkt))==0
        assert c.string_at(client.joined(),len(text))==text
    for pkt in (b"F",b"F1234\x01\x00a",b"F1234\x1f\x1fabc",b"F1234\0\x1f"+b"x"*1193):
        assert not client.fragment(pkt,len(pkt))
    print("PASS 548 / 1200 byte fragments, duplicates, reverse order, bounds")

fragments()

def check_room():
    for now in (12000,0xfffffff0,0,5):
        assert client.rematchTimer(now)
    print("PASS separate rematch timeout across clock wrap")
    pick=dict(css=3,kind=3,ready=True,costume=2,stage=65,asl=4,aslh=1,game=1,team=255,pv="00"*60)
    message=dict(t="st",v=1,host=False,slot=1,game="RSBE01",match=0,lock=pick)
    def check(obj,index=0):
        raw=data(obj)
        return client.inspectRoom(raw,len(raw),index)
    assert check(message)==1
    for step in range(8193):
        x=step-4096
        y=(step*37)%8193-4096
        raw=data(dict(message,wii_css=[1,x,y,0]))
        assert client.inspectPointer(raw,len(raw),x,y)==1
    for value in (None,[],[1,0],[2,0,0,0],[1,-4097,0,0],[1,0,4097,0],
                  [1,1,0,1],[1,False,0,0],[1,0,0,0,1],{"x":1}):
        raw=data(dict(message,wii_css=value))
        assert client.inspectPointer(raw,len(raw),0,0)==0
    print("PASS 8193 hand positions and 10 unsupported pointer messages with valid picks")
    for index in range(1,255):
        current=dict(message,match=index,lock=dict(pick,game=index+1))
        assert check(current,index)==1
        assert not check(current,index-1)
        assert not check(dict(current,match=index-1),index)
        assert check(dict(current,lock=dict(pick,game=index)),index)==5
        moving=dict(current,lock=dict(pick,game=index),sc=[7,101,100,0])
        assert check(moving,index)==4
        prior=dict(moving,host=True,slot=0,init_match=index-1,init="00"*32)
        raw=data(prior)
        assert client.freshHand(raw,len(raw),index)==1
        for bad in (dict(prior,slot=1),dict(prior,match=index-1),dict(prior,sc=[0,101,100,0])):
            raw=data(bad)
            assert not client.freshHand(raw,len(raw),index)
        assert not check(dict(moving,match=index-1),index)
        assert not check(dict(current,init_match=index-1),index)
    print("PASS rematch indices 1..254 reject stale matches, locks and init blocks")
    # A PC found in Ranked still says ready for its search, game 0: there, and not ready for game 1.
    assert check(dict(message,lock=dict(pick,game=1)))==1 and check(dict(message,lock=dict(pick,game=0)))==5
    assert check(dict(message,sp=0))==1
    assert check(dict(message,sp=1))==3
    for value in ("1",True,-1,4294967296):
        assert not check(dict(message,sp=value))
    assert check(dict(t="leave",slot=1,v=1))==2
    def end(message,index=0): raw=data(message); return client.inspectEnd(raw,len(raw),index)
    leave=dict(t="leave",slot=1,v=1)
    assert end(leave)==0 and end(dict(leave,why="match quality low",abort="quality"))==1 and end(dict(leave,abort="other"))==0
    assert end(dict(leave,slot=0,abort="quality"))==-1 and end(dict(leave,abort=1))==-1
    desync=dict(t="desync",v=1,m=3,f=900)
    assert end(desync,3)==2 and end(desync,2)==-1 and end(dict(t="desync",v=1,f=9),0)==-1 and end(dict(desync,m=256),0)==-1
    def pinged(x): raw=data(dict(message,x=x)); return client.inspectPing(raw,len(raw))
    gs=dict(g=1,a=[])
    assert pinged(dict(gs=gs))==1<<24 and pinged(dict(gs=gs,pg=dict(r=0,a=0)))==1<<24|1 and pinged(dict(pg=dict(r=9999,a=2),gs=gs))==1<<24|2<<16|10000
    for bad in (dict(r=10000,a=0),dict(r=-1,a=0),dict(r=5,a=3),dict(r="5"),[5,1]): assert pinged(dict(gs=gs,pg=bad))==0
    for change in (dict(slot=0),dict(host=True),dict(match=1),dict(game="XXXX"),dict(v=2)):
        assert not check(dict(message,**change))
    for change in (dict(kind=44),dict(stage=38),dict(costume=192),dict(pv="ff"),
                   dict(pv="zz"*60),dict(game=2),dict(team=3),dict(team=254),dict(team=256),dict(team="1"),dict(ready="true")):
        assert not check(dict(message,lock=dict(pick,**change)))
    # A room's peer names its colour also in a 1v1.
    for team in (0,1,2,255):
        assert check(dict(message,lock=dict(pick,team=team)))==1
    assert check(dict(message,lock=dict(pick,px="00")))==1
    print("PASS lobby role, slot, game, controller data, stage, costume, character bounds")
    # The host's setup. What a PC adds for other PCs (special picks, the players' skins) is left out; what changes the
    # match (teams, a desynced game played again) is refused. Skins refused ended every match such a host hosted (#1276).
    def setup(**more):
        raw=data(dict(message,host=True,slot=0,seed=7,match_setup=dict(
            game=1,stage=46,asl=0,players=[[22,8,"00"*60],[35,14,"00"*60]],**more)))
        return client.inspectSetup(raw,len(raw))
    good=46|22<<8|35<<16|14<<24
    skin="55c1087076ef"*2
    assert setup()==good and setup(px={"0":"01"})==good
    assert setup(sk={"0":skin})==good and setup(sk={"0":skin,"1":skin},px={"1":"01"})==good and setup(later=[1,{"a":None}])==good
    for bad in (dict(teams=True),dict(teams=True,teamColors=True),dict(rs={"f":600}),dict(rs=None)): assert setup(**bad)==-1,bad
    print("PASS a host's match setup with skins in it, and teams and restores refused")
    def held(**k): raw=data(dict(message,**k)); return client.inspectHold(raw,len(raw))
    assert held()==0 and held(hold=0)==1<<16 and held(hold=0x100,hold_after=True)==0x30100
    assert held(hold=65535)==0x13f7f and held(hold=0x2000|0x100)==0x12100      # only HOLD_MASK; a Wii controller's type stays
    assert held(hold=65536)==0 and held(hold=-1)==0 and held(hold="1")==0 and held(hold=None,hold_after=1)==0
    print("PASS a player's held buttons and controller type, broken ones count as not said")
    import ctypes,random
    out=(ctypes.c_ubyte*68)()
    def steps(x):
        raw=data(dict(message,x=x)); n=client.inspectSteps(raw,len(raw),out)
        return None if n<0 else (out[0],out[1]|out[2]<<8,list(out[4:4+n]))
    none=(0,0,[])
    assert steps(dict(gs=dict(g=2,a=[1,45,33],l=4,lh=1)))==(2,0x104,[1,45,33])
    assert steps(dict(gs=dict(a=[],g=1),pg=dict(r=12,a=0)))==(1,0,[]) and steps({})==none
    assert steps(dict(gs=dict(g=255,a=list(range(1,65)))))==(255,0,list(range(1,65)))
    # A broken one counts as nothing said; the rest of the message still holds.
    for bad in (5,"x",[1],dict(gs=1),dict(gs=dict(g=0,a=[])),dict(gs=dict(g=256,a=[])),dict(gs=dict(g=1)),dict(gs=dict(a=[1])),
                dict(gs=dict(g=1,a=list(range(1,66)))),dict(gs=dict(g=1,a=[0])),dict(gs=dict(g=1,a=[256])),dict(gs=dict(g=1,a=[-1])),
                dict(gs=dict(g=1,a=["1"])),dict(gs=dict(g=1,a=[1.5])),dict(gs=dict(g=1,a=1)),dict(gs=dict(g=1,a=[[1]])),dict(gs=dict(g=1,a=[1],l=256)),
                dict(gs=dict(g=1,a=[1],lh=-1))):
        assert steps(bad)==none,bad
    raw=bytes(data(dict(message,x=dict(gs=dict(g=2,a=[1,45,33],l=4)))))
    for n in range(len(raw)): assert client.inspectSteps(raw[:n],n,out)<0,n
    rng=random.Random(64); start=raw.index(b'"x"'); taken=0
    for _ in range(60000):
        m=bytearray(raw)
        for _ in range(rng.randint(1,6)): m[rng.randrange(start,len(m)) if rng.random()<.8 else rng.randrange(len(m))]=rng.choice(b'{}[]",:0123456789glah-.eE\\ tn') if rng.random()<.8 else rng.randrange(256)
        for i in range(68): out[i]=0
        n=client.inspectSteps(bytes(m),len(m),out)
        if n>=0: taken+=1; assert n<=64 and all(out[4:4+n]) and (out[0] or not n),bytes(m)
    print("PASS a set's stage steps: 18 broken ones ignored, every truncation refused, 60000 mutated messages bounded (%d taken)"%taken)

check_room()

def check_start():
    def check(value):
        raw=json.dumps(value).encode()
        return client.inspectStart(raw,len(raw))
    sync=dict(game_frame="0000000000000001000000003f800000000000000000002e",
              app=150,rng=[0,42,4294967295],serial=65536,start_pos=[1,2,0,3])
    tasks=[["scheduler","input"]]+[[]]*70
    msg=dict(sync=sync,tasks=tasks,ports=3,holds=[0,0,0,0])
    assert check(msg)==2
    for key in msg:
        assert not check({k:v for k,v in msg.items() if k!=key})
    for bad in (tasks[:-1],tasks+[[]],[["x"*49]]+[[]]*70,[[1]]+[[]]*70,
                [["a"]*769]+[[]]*70,[["a"*48]*200]+[[]]*70):
        assert not check(dict(msg,tasks=bad))
    for bad in (dict(rng=[1,2]),dict(serial=-1),dict(app=4294967296),dict(start_pos=[0]*5),
                dict(game_frame="0"*48),dict(game_frame=sync["game_frame"].replace("3f80","7fc0"))):
        assert not check(dict(msg,sync={**sync,**bad}))
    for i in range(256):
        assert bool(check(dict(msg,ports=i)))==(i==3)
    assert not check(dict(msg,holds=[0,0,1,0]))
    import ctypes as _c
    out=(_c.c_uint*5)()
    def holds(**k): raw=json.dumps(dict(msg,**k)).encode(); return list(out) if client.inspectHolds(raw,len(raw),out) else None
    assert holds()==[0]*5 and holds(holds=[0x100,0x2040,0,0],holds_until=140)==[0x100,0x2040,0,0,140]
    assert holds(holds=[65535,0,0,0])==[0x3f7f,0,0,0,0] and holds(holds_until=65535)[4]==180
    for bad in (dict(holds=[65536,0,0,0]),dict(holds=[1,2,3]),dict(holds=[0,0,0,1]),dict(holds_until=65536),dict(holds_until=-1),dict(holds_until="140")): assert holds(**bad) is None,bad
    print("PASS the host's held buttons: mask, controller type, last frame, bounds")
    print("PASS bounded desktop sync, list, frame and port checks")

check_start()

def two_peers(red,blue,mm_port,unranked=False):
    import shutil
    # A fresh pair of native modules resets all static game and transport state.
    clients=[]
    for side in ("red","blue"):
        instance=p/(side+str(time.monotonic_ns())+".dll")
        shutil.copyfile(dll,instance)
        clients.append(c.CDLL(str(instance)))
    clients[1].setBlue()
    with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as a, socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as b:
        sockets=[a,b]
        buf=c.create_string_buffer(1472)
        identities=[]
        for cl,sock,user in zip(clients,sockets,[red,blue]):
            cl.matchId.restype=c.c_char_p
            cl.token.restype=c.c_uint
            sock.bind((loop,0))
            sock.setblocking(False)
            port=sock.getsockname()[1]
            identities.append((user["uid"].encode(),user["playKey"].encode(),f"127.0.0.1:{port}".encode()))
            peer=blue if user is red else red
            identities[-1]+=(user["connectCode"].encode(),peer["connectCode"].encode())
            assert cl.menuStart(port,mm_port,*identities[-1],int(unranked))==1
        dest=[mm_port,mm_port]
        room=[None,None]
        start=time.monotonic()
        selected=leaving=False
        hand_wire=[False,False]
        cursor_modes=[1,2,*range(3,23),0]
        lost=[False,False]
        dropped=[False,False]
        frame=0
        staged=False
        messages=[0,0]
        while time.monotonic()-start<14:
            now=100+int((time.monotonic()-start)*1000)
            for i,(cl,sock) in enumerate(zip(clients,sockets)):
                current=cl.menuTick(now)
                assert -1<=current<4, current
                if current>=0:
                    room[i]=current
                if cl.peerPort():
                    dest[i]=cl.peerPort()
                    assert dest[i]==sockets[1-i].getsockname()[1]
                while True:
                    size=cl.readTx(buf)
                    if not size: break
                    wire=buf.raw[:size]
                    if wire[:2]==bytes([71,1]) and not dropped[i]:
                        dropped[i]=True
                        continue
                    if room[i] is not None and wire.startswith(b'C{'):
                        obj=json.loads(wire[1:])
                        if obj["t"]=="st":
                            messages[i]+=1
                            assert obj["match"]==0 and obj["v"]==1
                            assert len(obj["lock"]["pv"])==120
                            assert "wii_css" not in obj
                            if "sc" in obj:
                                page,x,y,turns=obj["sc"]
                                assert page==7 and turns in (0,255)
                                if not turns:
                                    assert abs(x)<=4096 and abs(y)<=4096
                                    hand_wire[i]=True
                            if not lost[i]:
                                lost[i]=True
                                continue
                    sock.sendto(wire,(loop,dest[i]))
                for _ in range(4):
                    try: payload,src=sock.recvfrom(1600)
                    except BlockingIOError: break
                    if src==(loop,dest[i]): assert cl.writeRx(payload,len(payload))
            if room==[1,1] and not selected:
                for cl,peer in zip(clients,(blue,red)):
                    assert cl.peerMatches(peer["displayName"].encode(),peer["connectCode"].encode())
                assert all(cl.separateStorage() for cl in clients)
                if cursor_modes:
                    mode=cursor_modes[0]
                    for cl in clients: cl.pointerMode(mode)
                    if all(cl.pointerSeen(now,mode)==1 for cl in clients): cursor_modes.pop(0)
                    continue
                assert all(hand_wire)
                assert clients[0].matchId()==clients[1].matchId()
                assert not clients[0].pick(0x2c)
                assert clients[0].pick(3) and clients[1].pick(7)
                selected=True
            if room==[2,2] and not leaving:
                assert [cl.remoteKind() for cl in clients]==[7,3]
                assert all(x>=3 for x in messages)
                host=clients[0] if clients[0].isHost() else clients[1]
                if not host.configured(): assert host.configure()
                if not all(cl.configured() for cl in clients): continue
                assert all(clients[0].seed(i)==clients[1].seed(i) for i in range(3))
                if not all([cl.gate(now) for cl in clients]): continue
                hints=[cl.exchange() for cl in clients]
                assert -1 not in hints
                if hints!=[1,1]: continue
                if not staged:
                    assert all(cl.stage() for cl in clients)
                    staged=True
                progress=[cl.frame(frame) for cl in clients]
                assert -1 not in progress, (frame,progress)
                if all(progress): frame+=1
                if frame<120: continue
                assert all(dropped)
                clients[0].leave()
                leaving=True
            if leaving and room==[3,3]: break
            time.sleep(.002)
        assert selected and leaving and room==[3,3], (selected,leaving,room)
        assert clients[1].room(now+8000)==3  # leave stays terminal
        clients[1].clearRx()  # discard duplicate leave packets for isolated timeout check
        assert clients[1].startRoom(now) and clients[1].room(now+7200)==4
        for cl in clients: cl.cancel()
        print("PASS two clients:", "Unranked" if unranked else "Direct", "simultaneous ENet, raw UDP, ping/pong, lost state, stage and 21 CSS positions, clear, picks, fragmented setup, RNG, synthetic barriers, two-way suggestions, PPOM, 120 frames with packet loss, leave")
