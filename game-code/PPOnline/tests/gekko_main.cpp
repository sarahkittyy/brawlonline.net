#include "gekkonet.h"
#include "wii/link.h"
#include <cassert>
#include <cstdio>
#include <cstring>
#include <chrono>
#include <thread>
#include <cstdlib>
using namespace wii;
static Transport net;
static Link& wi=link1v1;
static char remote[]="p1";
static int compressed,plain;
static unsigned scenario,duplicates,drops,lastDrop,syncDrops,withheld;
static unsigned mix(unsigned v) {
    v^=v>>16; v*=0x7feb352d; v^=v>>15; v*=0x846ca68b; return v^(v>>16);
}
static void pcSend(GekkoNetAddress*,const char* bytes,int n) {
    assert(n>0 && n<=1199);
    unsigned char buf[1200]={'G'};
    memcpy(buf+1,bytes,n);
    if(buf[1]==1) (buf[13]?compressed:plain)++;
    if(buf[1]==1 && (scenario&1) && (mix(wi.received+scenario)%7)==0) {
        assert(wi.accept(buf,n+1,net));
        ++duplicates;
    }
    if(!wi.accept(buf,n+1,net)) {
        fprintf(stderr,"packet rejected type=%d len=%d\n",buf[1],n);
        abort();
    }
}
static GekkoNetResult** pcReceive(int* count) {
    static GekkoNetResult data[4],*ptr[4];
    static unsigned char buffers[4][1200];
    *count=0;
    while(auto q=net.tx.front()) {
        // Lose the Wii's last handshake responses. Local readiness
        // cannot suppress retries until the desktop has also started.
        if(q->bytes[1]==5 && wi.ready() && withheld) {
            --withheld;
            ++syncDrops;
            net.tx.pop();
            continue;
        }
        if((scenario&2) && q->bytes[1]==1 && lastDrop!=wi.submitted &&
           mix(scenario+wi.submitted)%9==0) {
            lastDrop=wi.submitted;
            ++drops;
            net.tx.pop();
            continue;
        }
        int i=(*count)++;
        assert(i<4 && q->bytes[0]=='G');
        memcpy(buffers[i],q->bytes+1,q->size-1);
        data[i]={{remote,2},q->size-1,buffers[i]};
        ptr[i]=data+i;
        net.tx.pop();
    }
    return ptr;
}
static Link::Pad sample(unsigned f,unsigned side) {
    Link::Pad p={};
    unsigned seed=mix((scenario+1)*10007+f*31+side);
    unsigned len=(f%2?64:1+((scenario>>2)%15));
    for(unsigned i=0;i<len;++i)
        p.data[i]=scenario?(unsigned char)mix(seed+i):(unsigned char)(f*11+i*7+side);
    if(scenario && (scenario&64)) p.data[63]=(unsigned char)((scenario>>3)%4);
    if(scenario && (scenario&128) && f%11==0) memset(p.data,0,64);
    return p;
}
static void checkBackpressure() {
    Link trial={};
    assert(trial.begin(12,0));
    unsigned char response[]={'G',5,12,0,2,9,0};
    for(int i=0;i<4;++i) assert(trial.accept(response,sizeof response,net));
    unsigned char ack[]={'G',3,12,0,1,0,0,0,0,0};
    unsigned char remotePad[]={'G',1,12,0,0,0,0,0,0,1,0,2,0,1,2,0,0,0,64,7};
    auto frame=[](unsigned char* packet,unsigned id) {
        for(int i=0;i<4;++i) packet[5+i]=(unsigned char)(id>>(8*i));
    };
    for(unsigned i=0;i<4096;++i) {
        while(trial.submitted-trial.acked<Link::Window) {
            unsigned f=trial.submitted;
            Link::Pad pad={},own={},other={};
            pad.data[0]=f;
            assert(trial.submit(f,pad));
            frame(remotePad,f);
            assert(trial.accept(remotePad,sizeof remotePad,net));
            assert(trial.consume(f,own,other));
            assert(own.data[0]==pad.data[0] && other.data[0]==7);
        }
        unsigned oldest=trial.acked,next=trial.submitted;
        assert(!trial.submit(next,{}));
        assert(trial.submitted==next && trial.own[oldest%Link::Window].tag==oldest+1);
        frame(ack,next);
        assert(!trial.accept(ack,sizeof ack,net) && trial.acked==oldest);
        unsigned release=1+i%Link::Window;
        frame(ack,oldest+release-1);
        assert(trial.accept(ack,sizeof ack,net) && trial.acked==oldest+release);
        frame(ack,oldest);
        assert(trial.accept(ack,sizeof ack,net) && trial.acked==oldest+release);
    }
    assert(trial.begin(12,0));
    for(int i=0;i<4;++i) assert(trial.accept(response,sizeof response,net));
    for(unsigned i=0;i<100000;++i) {
        frame(ack,i+1);
        if(!i) assert(!trial.accept(ack,sizeof ack,net));
        trial.queuedEarly(i+1);
        assert(trial.accept(ack,sizeof ack,net) && trial.acked==i);
        frame(ack,i+2);
        assert(!trial.accept(ack,sizeof ack,net));
        Link::Pad local={},peerPad={};
        assert(trial.submit(i,{}));
        frame(remotePad,i);
        assert(trial.accept(remotePad,sizeof remotePad,net));
        assert(trial.consume(i,local,peerPad));
        assert(trial.submitted==i+1 && trial.acked==i);
    }
    assert(trial.earlyAcks==100000 && trial.begin(12,0));
    assert(!trial.earlyLimit && !trial.earlyAcks);
    puts("PASS 100000 early cumulative ACKs, no future retirement, reset");
    puts("PASS 4096 full resend windows, delayed ACK, stale and future ACK");
}
static void checkPackets() {
    Link trial={};
    assert(trial.begin(12,0));
    unsigned char response[]={'G',5,12,0,2,9,0};
    for(int i=0;i<4;++i) assert(trial.accept(response,sizeof response,net));
    assert(trial.ready());
    net.set(Playing);
    trial.pump(net,0xfffffff0);
    assert(net.tx.front() && net.tx.front()->bytes[1]==5);
    net.tx.pop();
    trial.pump(net,183);
    assert(!net.tx.front());
    trial.pump(net,184);
    assert(net.tx.front() && net.tx.front()->bytes[1]==5 && net.tx.front()->bytes[2]==9);
    net.tx.pop();
    unsigned char packet[]={'G',1,12,0,0,1,0,0,0,1,0,2,0,1,2,0,0,0,64,7};
    for(unsigned n=0;n<sizeof packet;++n) assert(!trial.accept(packet,n,net));
    for(unsigned channel=0;channel<256;++channel) {
        if(channel=='G') continue;
        packet[0]=channel;
        assert(!trial.accept(packet,sizeof packet,net));
    }
    packet[0]='G';
    for(unsigned variant=1;variant<256;++variant) {
        packet[4]=variant;
        assert(!trial.accept(packet,sizeof packet,net));
    }
    packet[4]=0;
    for(unsigned count=17;count<256;++count) {
        packet[9]=count;
        assert(!trial.accept(packet,sizeof packet,net));
    }
    packet[9]=1;
    assert(!trial.received && !trial.ackPending && !trial.conflict);
    packet[18]=65;
    assert(!trial.accept(packet,sizeof packet,net));
    packet[18]=64;
    assert(trial.accept(packet,sizeof packet,net) && !trial.received && !trial.ackPending);
    assert(trial.accept(packet,sizeof packet,net) && !trial.conflict);
    packet[5]=0;
    assert(trial.accept(packet,sizeof packet,net) && trial.received==2 && trial.ackPending);
    trial.pump(net,400);
    assert(net.tx.front() && net.tx.front()->bytes[1]==3);
    net.tx.pop();
    trial.pump(net,600);
    assert(!net.tx.front());
    packet[19]=8;
    assert(!trial.accept(packet,sizeof packet,net) && trial.conflict && !trial.ready());
}
static void run() {
    net.tx.head=net.tx.tail=net.rx.head=net.rx.tail=0;
    lastDrop=~0u;
    withheld=scenario%4;
    compressed=plain=0;
    net.set(Playing);
    assert(wi.begin(12345+scenario,0));
    GekkoSession* pc=nullptr;
    assert(gekko_create(&pc,GekkoGameSession));
    GekkoConfig cfg={};
    cfg.num_players=2; cfg.input_prediction_window=8; cfg.input_size=64; cfg.state_size=4;
    gekko_start(pc,&cfg);
    GekkoNetAdapter adapter{pcSend,pcReceive,[](void*){}};
    gekko_net_adapter_set(pc,&adapter);
    GekkoNetAddress addr{remote,2};
    int me=gekko_add_actor(pc,GekkoLocalPlayer,nullptr);
    gekko_add_actor(pc,GekkoRemotePlayer,&addr);
    bool started=false;
    int frames=0;
    for(unsigned tick=0;tick<2000 && frames<240;++tick) {
        wi.pump(net,tick*10);
        gekko_network_poll(pc);
        int n=0;
        if(!started) gekko_update_session(pc,&n);
        auto events=gekko_session_events(pc,&n);
        for(int i=0;i<n;++i) if(events[i]->type==GekkoSessionStarted) started=true;
        if(!started || !wi.ready()) {
            std::this_thread::sleep_for(std::chrono::milliseconds(1));
            continue;
        }
        auto local=sample(frames,0),other=sample(frames,1);
        if(!scenario) {
            // The pad thread gets every frame to the real GekkoLib peer
            // before the game thread catches up. No synthetic ACK here.
            unsigned before=wi.earlyAcks;
            assert(wi.submitted==(unsigned)frames);
            assert(net.queueEarly(wi.peer,frames,other.data));
            wi.queuedEarly(frames);
            assert(net.send(net.earlyBytes,sizeof net.earlyBytes));
            net.earlyReady=0;
            gekko_add_local_input(pc,me,local.data);
            for(int step=0;step<8 && (wi.earlyAcks==before || wi.received<=(unsigned)frames);++step)
                gekko_network_poll(pc);
            assert(wi.earlyAcks>before && wi.acked==(unsigned)frames);
            assert(wi.submit(frames,other));
        } else if(wi.submitted==(unsigned)frames) {
            assert(wi.submit(frames,other));
            gekko_add_local_input(pc,me,local.data);
        }
        wi.pump(net,tick*10+9);
        gekko_network_poll(pc);
        if(wi.received<=(unsigned)frames || (scenario && wi.acked<=(unsigned)frames)) continue;
        auto batch=gekko_update_session(pc,&n);
        for(int i=0;i<n;++i) {
            auto& ev=*batch[i];
            if(ev.type==GekkoSaveEvent) {
                *ev.data.save.state_len=4;
                *ev.data.save.checksum=0;
                memset(ev.data.save.state,0,4);
            } else if(ev.type==GekkoAdvanceEvent) {
                auto& a=ev.data.adv;
                assert(a.frame==frames && a.input_len==128);
                Link::Pad x,y;
                assert(wi.consume(frames,x,y));
                assert(!memcmp(a.inputs,y.data,64) && !memcmp(a.inputs+64,x.data,64));
                assert(!memcmp(x.data,other.data,64) && !memcmp(y.data,local.data,64));
                ++frames;
            }
        }
    }
    if(!scenario || frames!=240) printf("PC started=%d sync=%u submitted=%u received=%u acked=%u frames=%d compressed=%d plain=%d\n",
           started,wi.syncs,wi.submitted,wi.received,wi.acked,frames,compressed,plain);
    fflush(stdout);
    if(!scenario) {
        assert(wi.earlyAcks>=240);
        printf("PASS real GekkoLib acknowledged %u early inputs before game-thread submit\n",wi.earlyAcks);
    }
    assert(frames==240 && plain && (scenario || compressed));
    gekko_destroy(&pc);
}
int main(int argc,char** argv) {
    checkBackpressure();
    checkPackets();
    unsigned total=argc>1?(unsigned)atoi(argv[1]):1;
    assert(total && total<=256);
    for(scenario=0;scenario<total;++scenario) {
        run();
        if((scenario+1)%32==0) {
            printf("PASS %u GekkoLib sessions, %u frames, %u drops, %u duplicates\n",
                   scenario+1,(scenario+1)*240,drops,duplicates);
            printf("Dropped %u sync responses\n",syncDrops);
            assert(syncDrops>0);
            fflush(stdout);
        }
    }
}
