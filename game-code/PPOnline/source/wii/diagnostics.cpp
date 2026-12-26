#ifdef WII_PLAYER
#include <revolution/types.h>
#include <OS/OSThread.h>
#include <OS/OSContext.h>
#include <OS/OSError.h>
#include <IPC/ipcclt.h>
#include <string.h>
#include "online.h"
#ifdef WII_ROLLBACK
#include "wii/rb_stats.h"
#endif

namespace wii {
namespace {
#define REPORT_HOST "brawl-wii-updates.firescribe-share-worker.workers.dev"
alignas(32) char host[64]=REPORT_HOST;
alignas(32) char path[32]="/dev/net/ip/top";
constexpr char prefix[]="POST /v1/game-report HTTP/1.1\r\nHost: " REPORT_HOST
    "\r\nContent-Length: 80\r\nConnection: close\r\n\r\n";
// The answer is only looked at for its status ("HTTP/1.1 204"): its first 32 bytes are read (was 512).
alignas(32) unsigned char packet[320],response[32],stack[6144];
alignas(32) unsigned arg[8],dns[0x460/4],addr[8];
alignas(32) IPCIOVector vec[4];
alignas(32) OSThread thread;
struct Record {
    unsigned ticket[8],sequence,type,frame,scene,previous,ms,fault[6];
};
static_assert(sizeof(Record)==80,"Wii report");
Record event;
volatile unsigned frames,scene,previous,now;
unsigned fault[6],ready;
bool enabled,started;
unsigned complete;

bool post(int dev,int fd) {
    arg[0]=fd; arg[1]=1; arg[2]=0x08020050; arg[3]=dns[0x110/4];
    if(IOS_Ioctl(dev,4,arg,16,nullptr,0)) return false;
    memcpy(packet,prefix,sizeof(prefix)-1);
    memcpy(packet+sizeof(prefix)-1,&event,sizeof(event));
    unsigned len=sizeof(prefix)-1+sizeof(event);
    arg[0]=fd; arg[1]=arg[2]=arg[3]=arg[4]=0;
    vec[0]={packet,len}; vec[1]={arg,20};
    if(IOS_Ioctlv(dev,13,2,0,vec)!=int(len)) return false;
    arg[0]=fd; arg[1]=0;
    vec[0]={arg,8}; vec[1]={response,sizeof(response)}; vec[2]={addr,8};
    return IOS_Ioctlv(dev,12,1,2,vec)>=12 && response[9]=='2' && response[10]=='0' && response[11]=='4';
}
bool sendRecord() {
    int dev=IOS_Open(path,IPC_OPEN_NONE);
    if(dev<0) return false;
    bool ok=false;
    if(!IOS_Ioctl(dev,17,host,sizeof(host),dns,sizeof(dns)) && dns[0x340/4]) {
        arg[0]=2; arg[1]=1; arg[2]=0;
        int fd=IOS_Ioctl(dev,15,arg,12,nullptr,0);
        if(fd>=0) {
            ok=post(dev,fd);
            arg[0]=fd;
            IOS_Ioctl(dev,3,arg,4,nullptr,0);
        }
    }
    IOS_Close(dev);
    return ok;
}
// Only this thread uses IOS. A stopped scheduler or loss of power can still
// prevent a final upload, so checkpoint scene changes before a possible fault.
void* worker(void*) {
    unsigned last=0,idle=0,delay=0,heartbeat=0,seen=99;
    bool stalled=false;
    while(event.sequence<20000) {
        OSSleepTicks(6075000);
        unsigned f=frames;
        if(f!=last) { idle=0; stalled=false; last=f; }
        else ++idle;
        unsigned s=scene;
        bool crashed=__atomic_load_n(&ready,__ATOMIC_ACQUIRE);
        if(!crashed && (idle<150 || stalled)) {
            if(delay) { --delay; continue; }
            if(idle>=150 || (seen==s && ++heartbeat<600)) continue;
        }
        event.type=crashed?2:idle>=150?1:0;
        event.frame=f; event.scene=s; event.previous=previous; event.ms=now;
        if(crashed) memcpy(event.fault,fault,sizeof(fault));
        ++event.sequence;
        bool ok=sendRecord();
        OSReport("[BO-Wii] report type=%u seq=%u scene=%u ack=%u\n",event.type,event.sequence,s,unsigned(ok));
        if(crashed) {
            for(int n=0;!ok && n<2;++n) { OSSleepTicks(60750000); ok=sendRecord(); }
            __atomic_store_n(&complete,1,__ATOMIC_RELEASE);
            return nullptr;
        }
        if(event.type==1) stalled=true;
        seen=s; heartbeat=0; delay=ok?5:100;
    }
    return nullptr;
}
}

void (*originalException)(unsigned,void*,unsigned,unsigned);
void captureException(unsigned error,void* ptr,unsigned dsisr,unsigned dar) {
#ifdef WII_LOCAL
    if(ptr && error!=8) {
        OSContext* c=(OSContext*)ptr;
        OSReport("[BO-Fault] %u pc %08x lr %08x dar %08x dsisr %08x r3 %08x r4 %08x r31 %08x\n",error,c->srr0,c->lr,dar,dsisr,c->gprs[3],c->gprs[4],c->gprs[31]);
        unsigned sp=c->gprs[1];
        for(unsigned i=0;i<14 && sp>=0x80004000 && sp<0x93400000 && !(sp&3);++i) {
            const unsigned* f=(const unsigned*)sp;
            OSReport("[BO-Fault]  frame %08x ret %08x\n",sp,f[0]>=0x80004000 && f[0]<0x93400000 ? ((const unsigned*)f[0])[1] : 0);
            sp=f[0];
        }
    }
#endif
    if(ptr && (error==2 || error==3 || error==5 || error==6) &&
       !__atomic_load_n(&ready,__ATOMIC_RELAXED)) {
        OSContext* ctx=(OSContext*)ptr;
        fault[0]=error;
#ifdef WII_ROLLBACK
        if(rb::match.on) fault[0]|=0x100; // the report's error word: rollback was running
#endif
        fault[1]=ctx->srr0; fault[2]=ctx->lr;
        fault[3]=dar; fault[4]=dsisr; fault[5]=ctx->srr1;
        __atomic_store_n(&ready,1,__ATOMIC_RELEASE);
        // The default fatal path halts with interrupts off. Give the existing
        // worker a bounded opportunity to run only for unhandled faults in
        // interruptible code. Leave registered exception handlers alone.
        if(started && (ctx->srr1&0x8002)==0x8002 &&
           !((volatile unsigned*)0x804dd190)[error] &&
           !(error==6 && (ctx->srr1&0x100000) && *(volatile unsigned*)0x804dd1d0)) {
            unsigned begin,t;
            asm volatile("mftb %0":"=r"(begin));
            // Save the original register dump before interrupts can reuse
            // the current OS context. EE requires RI on the exception path.
            static OSContext saved;
            memcpy(&saved,ptr,sizeof(saved));
            ptr=&saved;
            unsigned msr;
            asm volatile("mfmsr %0":"=r"(msr));
            asm volatile("mtmsr %0; isync"::"r"(msr|0x8002):"memory");
            do {
                asm volatile("mftb %0":"=r"(t));
            } while(t-begin<60750000u*4 && !__atomic_load_n(&complete,__ATOMIC_ACQUIRE));
            asm volatile("mtmsr %0; isync"::"r"(msr):"memory");
        }
    }
    originalException(error,ptr,dsisr,dar);
}
bool reportsEnabled() {
    const unsigned* src=(const unsigned*)0x8057ffe0;
    enabled=src[0]==0x424f4531;
    if(enabled) memcpy(event.ticket,src,32);
    return enabled;
}
void diagnosticTick(unsigned ms) {
    if(!enabled) return;
    unsigned s=Online::inScene("muMenuMain")?1:Online::inScene("scSelctCharacter")?2:
        Online::inScene("scSelStage")?3:Online::inScene("scMelee")?4:
        Online::inScene("scVsResult")?5:0;
    if(s && s!=scene) { previous=scene; scene=s; }
    now=ms;
    ++frames;

    if(!started && s==1) {
        if(OSCreateThread(&thread,worker,nullptr,stack+sizeof(stack),sizeof(stack),7,0))
            { started=true; OSResumeThread(&thread); }
        else enabled=false;
    }
}
}
#endif
