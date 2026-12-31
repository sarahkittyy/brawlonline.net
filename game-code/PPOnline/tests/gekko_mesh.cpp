// Matches of 2 to 4 players: some are the PC client's own GekkoNet, set up as GameplaySession.cpp CreateGekko does, the others the
// Wii's mesh (source/wii/mesh.cpp). One process, a simulated clock and network. See test_wii_gekko_mesh.py.
#include "gekkonet.h"
#include "wii/mesh.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <queue>
#include <random>
#include <vector>
using namespace wii;
long long virtualMs=1000000;
namespace {
#ifndef MESH_FRAMES
#define MESH_FRAMES 900
#endif
enum { Frames=MESH_FRAMES };
typedef std::vector<unsigned char> Bytes;
struct Fly { long long at; unsigned order; int from,to; Bytes b; bool operator<(const Fly& o) const { return at!=o.at?at>o.at:order>o.order; } };
std::priority_queue<Fly> wire; std::mt19937 rng; unsigned order,rtt,jitter,loss; bool off[4];
unsigned rnd(unsigned n) { return n?rng()%n:0; }
Link::Pad padOf(int port,unsigned f) { Link::Pad p={}; std::mt19937 r(port*7919+f/((f>>5&3)+1)*31+5); for(int i=0;i<56;++i) if(r()%4==0) p.data[i]=(unsigned char)r(); p.data[63]=port==2; return p; }
const Link::Pad& marker() { static Link::Pad m={}; memcpy(m.data+0x39,"GON",3); return m; }
unsigned mix(unsigned h,const Link::Pad& p) { for(unsigned char b:p.data) h=(h^b)*16777619u; return h; }
struct Seat {
    bool pc,here; int port; Bytes in[4]; std::vector<Link::Pad> used[4]; std::vector<unsigned> after; int frame,handles; int portOf[4],handleOf[4];
    unsigned compared,wrong,rollbacks; int goneAt[4]; bool started;
    GekkoSession* g; std::vector<std::pair<int,Bytes>> inbox;          // PC
    Mesh m; Transport t; unsigned ahead; std::map<unsigned,unsigned> sums;   // Wii
} seat[4];
Seat* cur; unsigned ports; char names[4][2]={{'p','1'},{'p','2'},{'p','3'},{'p','4'}};
void sendTo(int from,int to,const unsigned char* b,unsigned n) {          // b: with the leading G
    if(off[from] || off[to] || rnd(100)<loss) return;
    // GekkoNet answers every sync response with another: between two PCs one repeated packet would double for ever. Never from or to a Wii.
    const bool sync=seat[from].pc && seat[to].pc && b[1]==5;
    for(int copies=sync || rnd(40)?1:2;copies--;) wire.push({virtualMs+rtt/2+rnd(jitter),order++,from,to,Bytes(b,b+n)});
}
// ---- the PC
void pcSend(GekkoNetAddress* a,const char* b,int n) { const int to=((char*)a->data)[1]-'1'; Bytes x(n+1); x[0]='G'; memcpy(&x[1],b,n); sendTo(cur->port,to,x.data(),n+1); }
GekkoNetResult** pcReceive(int* n) {
    static std::vector<GekkoNetResult> r; static std::vector<GekkoNetResult*> p; static std::vector<std::pair<int,Bytes>> hold;
    hold=std::move(cur->inbox); cur->inbox.clear(); r.resize(hold.size()); p.resize(hold.size());
    for(size_t i=0;i<hold.size();++i) { r[i]={{names[hold[i].first],2},(unsigned)hold[i].second.size()-1,hold[i].second.data()+1}; p[i]=&r[i]; }
    *n=(int)hold.size(); return p.data();
}
GekkoNetAdapter adapter{pcSend,pcReceive,[](void*){}};
void pcBegin(Seat& s) {
    GekkoConfig c{}; c.num_players=(unsigned char)s.handles; c.input_prediction_window=7; c.input_size=64; c.state_size=4; c.desync_detection=true;
    gekko_create(&s.g,GekkoGameSession); gekko_start(s.g,&c); gekko_net_adapter_set(s.g,&adapter);
    for(int h=0;h<s.handles;++h) { GekkoNetAddress a{names[s.portOf[h]],2}; const int got=gekko_add_actor(s.g,s.portOf[h]==s.port?GekkoLocalPlayer:GekkoRemotePlayer,s.portOf[h]==s.port?nullptr:&a); if(got!=h) { printf("handle %d is %d\n",h,got); exit(2); } }
    gekko_set_local_delay(s.g,s.handleOf[s.port],2); gekko_set_disconnect_timeout(s.g,7000);
    if(s.handles>=3) gekko_set_disconnected_input(s.g,marker().data);
}
const char* fault=""; int faultFrame;
void events(Seat& s) { int n=0; auto e=gekko_session_events(s.g,&n); for(int i=0;i<n;++i) { if(e[i]->type==GekkoSessionStarted) s.started=true; if(e[i]->type==GekkoDesyncDetected) { fault="the PC found a desync"; faultFrame=e[i]->data.desynced.frame; } if(e[i]->type==GekkoPlayerDisconnected && off[s.portOf[e[i]->data.disconnected.handle]]==false) fault="the PC dropped someone who is there"; } }
void pcFrame(Seat& s,bool play) {
    if(play && s.frame<Frames+40) { const int f=gekko_local_input_frame(s.g,s.handleOf[s.port]); Link::Pad p=padOf(s.port,f<0?0:f); gekko_add_local_input(s.g,s.handleOf[s.port],p.data); }
    int n=0; auto e=gekko_update_session(s.g,&n); events(s);
    for(int i=0;i<n;++i) {
        auto& v=*e[i];
        if(v.type==GekkoSaveEvent) { const int f=v.data.save.frame; const unsigned h=f<0?0:s.after[f]; if(v.data.save.state_len) *v.data.save.state_len=4; if(v.data.save.checksum) *v.data.save.checksum=h; memcpy(v.data.save.state,&h,4); }
        else if(v.type==GekkoLoadEvent) { ++s.rollbacks; s.frame=v.data.load.frame+1; }
        else if(v.type==GekkoAdvanceEvent) {
            const int f=v.data.adv.frame; if(f!=s.frame) { fault="PC frame order"; faultFrame=f; }
            unsigned h=f?s.after[f-1]:0x811c9dc5u; for(int k=0;k<s.handles;++k) { Link::Pad p; memcpy(p.data,v.data.adv.inputs+64*k,64); const int port=s.portOf[k]; if((int)s.used[port].size()<=f) s.used[port].resize(f+1); s.used[port][f]=p; h=mix(h,p); }
            if((int)s.after.size()<=f) s.after.resize(f+1); s.after[f]=h; s.frame=f+1;
        }
    }
}
// ---- the Wii
void wiiBegin(Seat& s) { Endpoint at[4]; for(unsigned p=0;p<4;++p) at[p]={100+p,(unsigned short)(5000+p)}; s.t=Transport{}; s.t.phase=Playing; s.m.begin(ports,s.port,at,55+16*(order%9),(unsigned)virtualMs); }
void wiiStep(Seat& s) {
    const unsigned now=(unsigned)virtualMs;
    for(auto& x:s.inbox) s.m.accept(x.first,x.second.data(),(unsigned)x.second.size(),s.t,now);
    s.inbox.clear(); s.m.pump(s.t,now);
    while(auto q=s.t.tx.front()) { const int to=(int)q->source.ip-100; if(to<0 || to>3) fault="Wii sends nowhere"; else sendTo(s.port,to,q->bytes,q->size); q->source={0,0}; s.t.tx.pop(); }
    if(s.m.failed) { fault="the Wii's inputs failed"; faultFrame=s.frame; }
    s.started=s.started || s.m.ready();
    for(unsigned p=0;p<4;++p) if((ports>>p&1) && (int)p!=s.port) for(auto& h:s.m.peer[p].link->health) if(h.tag && s.sums.count(h.frame)) { h.tag=0; ++s.compared; if(s.sums[h.frame]!=h.sum) { ++s.wrong; fault="the Wii found a desync"; faultFrame=h.frame; } }
}
bool wiiFrame(Seat& s) {                                                 // waits: no frame without everyone's input
    while(s.ahead<=(unsigned)s.frame+2 && s.m.room(s.ahead)) { if(!s.m.submit(s.ahead,padOf(s.port,s.ahead))) break; ++s.ahead; }
    Link::Pad p[4]; unsigned gone=0;
    if(!s.m.consume(s.frame,p,gone,(unsigned)virtualMs)) return false;
    unsigned h=s.frame?s.after[s.frame-1]:0x811c9dc5u;
    for(int k=0;k<s.handles;++k) { const int port=s.portOf[k]; const bool g=gone>>port&1; if(g && s.goneAt[port]<0) s.goneAt[port]=s.frame; const Link::Pad& x=g?marker():p[port]; s.used[port].push_back(x); h=mix(h,x); }
    s.after.push_back(h); s.sums[s.frame]=h; s.sums.erase(s.frame-64);
    for(unsigned q=0;q<4;++q) if((ports>>q&1) && (int)q!=s.port && !s.m.peer[q].left) { Link& l=*s.m.peer[q].link; l.healthFrame=s.frame; l.healthSum=h; l.healthPending=true; }
    ++s.frame; return true;
}
// How far a seat's frames are final. A PC knows a frame's inputs before it has played the frame again with them: ten more frames.
int reached(Seat& s) { if(!s.pc) return s.frame; const int known=gekko_confirmed_frame(s.g)+1; return (known<s.frame?known:s.frame)-10; }
int play(unsigned seed,unsigned mask,unsigned pcs,int leaver,unsigned leaveAt,bool tells,unsigned r,unsigned j,unsigned l) {
    rng.seed(seed); order=seed; virtualMs=1000000+seed*1000; rtt=r;      // the same seed is the same match, alone or after others
    jitter=j; loss=l; ports=mask; fault=""; faultFrame=-1; wire={};
    for(int p=0;p<4;++p) { Seat& s=seat[p]; s.~Seat(); new(&s) Seat(); off[p]=false; s.port=p; s.here=mask>>p&1; s.pc=pcs>>p&1; for(int& g:s.goneAt) g=-1; for(int q=0;q<4;++q) if(mask>>q&1) { s.handleOf[q]=s.handles; s.portOf[s.handles++]=q; } }
    for(Seat& s:seat) if(s.here) { cur=&s; if(s.pc) pcBegin(s); else wiiBegin(s); }
    const long long begin=virtualMs; long long told[4]={-1,-1,-1,-1}; unsigned phase[4]; for(unsigned& p:phase) p=rnd(17); bool go=false;
    for(;virtualMs<begin+200000;++virtualMs) {
        while(!wire.empty() && wire.top().at<=virtualMs) { const Fly& f=wire.top(); if(!off[f.to]) seat[f.to].inbox.push_back({f.from,f.b}); wire.pop(); }
        bool all=true,ready=true;
        for(Seat& s:seat) if(s.here && !off[s.port]) {
            cur=&s;
            if(s.port==leaver && s.frame>=(int)leaveAt) { off[s.port]=true; for(int p=0;p<4;++p) told[p]=virtualMs+(tells?rtt/2+rnd(60):6800+rnd(500)); continue; }
            if(told[s.port]>=0 && virtualMs>=told[s.port]) { told[s.port]=-1; if(s.pc) gekko_disconnect_actor(s.g,s.handleOf[leaver]); else s.m.leave(leaver,(unsigned)virtualMs); }
            if(s.pc) { gekko_network_poll(s.g); if(!s.started) pcFrame(s,false); } else wiiStep(s);
            ready=ready && s.started;
            if(go && (virtualMs+phase[s.port])%17==0) { if(s.pc) pcFrame(s,true); else if(s.frame<Frames+40) wiiFrame(s); }
            if(reached(s)<Frames) all=false;
        }
        if(*fault) break;
        if(!go) { go=ready; continue; }
        if(all) break;
    }
    if(!*fault) for(Seat& s:seat) if(s.here && !off[s.port]) { if(reached(s)<Frames) { fault="stuck"; faultFrame=s.frame; } if(!s.pc && s.compared<Frames/2) { fault="too few checksums from the others"; faultFrame=s.compared; } }
    const Seat* a=nullptr;
    if(!*fault) for(const Seat& s:seat) if(s.here && !off[s.port]) { if(!a) { a=&s; continue; } for(int f=0;f<Frames && !*fault;++f) { for(int p=0;p<4;++p) if((mask>>p&1) && memcmp(a->used[p][f].data,s.used[p][f].data,64)) { fault="different pads"; faultFrame=f; } if(a->after[f]!=s.after[f] && !*fault) { fault="different states"; faultFrame=f; } } }
    if(!*fault && leaver>=0) { int from=-1; for(int f=0;f<Frames;++f) if(!memcmp(a->used[leaver][f].data,marker().data,64)) { from=f; break; } if(from<(int)leaveAt-12) { fault="never gone, or too early"; faultFrame=from; } for(const Seat& s:seat) if(s.here && !off[s.port] && !s.pc && s.goneAt[leaver]!=from) { fault="gone from another frame"; faultFrame=s.goneAt[leaver]; } for(int f=from;f<Frames && from>=0 && !*fault;++f) if(memcmp(a->used[leaver][f].data,marker().data,64)) { fault="came back"; faultFrame=f; } }
    for(Seat& s:seat) if(s.g) { cur=&s; gekko_destroy(&s.g); }
    virtualMs+=10000; return *fault?1:0;
}
}
int main(int argc,char** argv) {
    const unsigned rounds=argc>1?atoi(argv[1]):1,share=argc>2?atoi(argv[2]):0,shares=argc>3?atoi(argv[3]):1; unsigned seed=0,n=0,left=0,compared=0,rollbacks=0;
    struct Shape { unsigned ports,pcs; }; const Shape shapes[]={{7,6},{7,3},{7,2},{15,14},{15,7},{15,5},{15,8},{13,12},{11,3},{5,4},{10,2}};
    for(unsigned round=0;round<rounds;++round) for(const Shape& x:shapes) for(unsigned net=0;net<3;++net) for(int leaver=-1;leaver<4;++leaver) {
        unsigned count=0; for(unsigned p=0;p<4;++p) count+=x.ports>>p&1;
        if(leaver>=0 && (count<3 || !(x.ports>>leaver&1))) continue;
        ++seed; if(seed%shares!=share) continue;
        const unsigned r[]={20,80,160},j[]={3,15,40},l[]={0,2,5}; const bool tells=seed%3!=0; const unsigned at=200+seed*37%300;
        if(play(seed,x.ports,x.pcs,leaver,at,tells,r[net],j[net],l[net])) { fflush(stdout); printf("FAIL seed %u ports %x PCs %x leaver %d at %u tells %d rtt %u loss %u: %s, frame %d\n",seed,x.ports,x.pcs,leaver,at,tells,r[net],l[net],fault,faultFrame); return 1; }
        ++n; left+=leaver>=0; for(Seat& s:seat) { compared+=s.compared; rollbacks+=s.rollbacks; }
    }
    printf("PASS %u matches of 2 to 4 players between the Wii's mesh and the PC client's GekkoNet, %d frames each: the same pads and state, %u checksums from the others equal, %u rollbacks on the PCs\n",n,(int)Frames,compared,rollbacks);
    printf("PASS %u of them with a player who leaves (said or only silent): gone from the same frame on Wii and PC\n",left);
}
