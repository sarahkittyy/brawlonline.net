// Writes files to the Wii's SD card from the PC, without taking the card out: tools/wii/bench.py put (docs/wii.md, "The
// test bench"). The Homebrew Channel is sent this program with the files in it. It is how a console goes from the bench's
// build to a player's and back: neither app takes the other's packages, they are signed with different keys.
// Everything is written beside the old files and read back before the first of them is replaced. Then it listens on a port
// for the PC, says what it did, and goes back to the Homebrew Channel.
#include <errno.h>
#include <fat.h>
#include <gccore.h>
#include <initializer_list>
#include <network.h>
#include <ogc/machine/processor.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#include <wiiuse/wpad.h>

// "BOPK", count, then for each: path length, size, path, bytes (big-endian, nothing between them).
extern "C" const unsigned char pack[],packEnd[];
constexpr unsigned short Port=18444;
constexpr unsigned Bench=1000;                   // bench.py FIRST: the numbers of its builds are above it
#define APP "sd:/apps/brawl-wii-check/"
#define PLUGINS "sd:/Project+/pf/plugins/"
static const char player[]=PLUGINS "bo-player.bin",kept[]=APP "player.bin";

static char told[4096];
static unsigned toldLength=0;
__attribute__((format(printf,1,2))) static void say(const char* f,...) {
    va_list a;
    va_start(a,f);
    const int n=vsnprintf(told+toldLength,sizeof told-toldLength,f,a);
    va_end(a);
    if(n<=0) return;
    printf("%s",told+toldLength);
    toldLength+=toldLength+n<sizeof told?n:sizeof told-1-toldLength;
}
static unsigned word(const unsigned char* p) { return p[0]<<24|p[1]<<16|p[2]<<8|p[3]; }
static bool there(const char* path) { struct stat st; return !stat(path,&st); }
static bool holds(const char* path,const unsigned char* data,unsigned n) {
    FILE* f=fopen(path,"rb");
    if(!f) return false;
    alignas(32) static unsigned char chunk[32768];
    setvbuf(f,nullptr,_IONBF,0);
    unsigned at=0;
    bool ok=true;
    while(ok) {
        const unsigned got=fread(chunk,1,sizeof chunk,f);
        if(!got) break;
        ok=got<=n-at && !memcmp(chunk,data+at,got);
        at+=got;
    }
    ok=ok && at==n && !ferror(f);
    fclose(f);
    return ok;
}
static bool put(const char* path,const unsigned char* data,unsigned n) {
    FILE* f=fopen(path,"wb");
    if(!f) return false;
    const bool ok=fwrite(data,1,n,f)==n && !fflush(f) && !fsync(fileno(f));
    return !fclose(f) && ok;
}
struct File { char path[128],fresh[132]; const unsigned char* data; unsigned size; };
static File files[32];
static unsigned count=0;
static bool unpack() {
    const unsigned char* p=pack;
    if(packEnd-p<8 || memcmp(p,"BOPK",4)) return false;
    const unsigned n=word(p+4);
    p+=8;
    if(n>32) return false;
    for(;count<n;++count) {
        if(packEnd-p<8) return false;
        const unsigned length=word(p),size=word(p+4);
        p+=8;
        File& f=files[count];
        if(length>100 || unsigned(packEnd-p)<length || size>unsigned(packEnd-p)-length) return false;
        snprintf(f.path,sizeof f.path,"sd:/%.*s",int(length),(const char*)p);
        snprintf(f.fresh,sizeof f.fresh,"%s.put",f.path);
        f.data=p+length;
        f.size=size;
        p+=length+size;
    }
    return p==packEnd;
}
static bool work() {
    if(!unpack()) { say("The files in this program are not whole.\n"); return false; }
    if(!there(APP) || !there(PLUGINS)) { say("No Brawl Online folder on the SD card.\n"); return false; }
    // Which build is there, and which comes.
    unsigned char is[4]={};
    if(FILE* f=fopen(APP "installed.bin","rb")) { if(fread(is,1,4,f)!=4) memset(is,0,4); fclose(f); }
    unsigned next=0;
    bool account=false;
    for(unsigned i=0;i<count;++i) {
        if(!strcmp(files[i].path,APP "installed.bin") && files[i].size==4) next=word(files[i].data);
        account|=!strcmp(files[i].path,player);
    }
    if(!next) { say("No app number in the files.\n"); return false; }
    const bool wasBench=word(is)>Bench,isBench=next>Bench;
    say("app %u -> %u\n",word(is),next);
    for(unsigned i=0;i<count;++i) {
        File& f=files[i];
        if(put(f.fresh,f.data,f.size) && holds(f.fresh,f.data,f.size)) continue;
        say("Cannot write %s\n",f.fresh);
        for(unsigned j=0;j<=i;++j) remove(files[j].fresh);
        return false;
    }
    // The account belongs to a server: a player's waits here while the bench has the console.
    if(wasBench && !isBench) {
        remove(player);
        say("account: %s\n",!there(kept)?"sign in":rename(kept,player)?"cannot put it back":"put back");
    } else if(!wasBench && isBench && there(player)) {
        if(!there(kept) && rename(player,kept)) { say("Cannot keep the account\n"); return false; }
        say("account: kept\n");
        if(!account) remove(player);
    }
    bool ok=true;
    for(unsigned i=0;i<count;++i) {
        File& f=files[i];
        remove(f.path);
        const bool good=!rename(f.fresh,f.path);
        if(!good) say("Cannot replace %s (%d)\n",f.path,errno);
        ok&=good;
    }
    // What the app before this one kept: half an update, the plugin before, and what it knew of these files.
    for(const char* name:{"game.new","game.tmp","prior.bin","prior.bwg","bad.bin","tried.bin","checked.bin","previous.dol"}) {
        char path[80];
        snprintf(path,sizeof path,APP "%s",name);
        remove(path);
    }
    // Read again from the card, not from what the driver remembers.
    fatUnmount("sd");
    if(!fatInitDefault()) { say("The SD card does not come back.\n"); return false; }
    for(unsigned i=0;i<count;++i) {
        const bool good=holds(files[i].path,files[i].data,files[i].size);
        say("%s %s %u\n",good?"ok ":"BAD",files[i].path+4,files[i].size);
        ok&=good;
    }
    say("signed in: %s\n",there(player)?"yes":"no");
    return ok;
}
static void screen() {
    VIDEO_Init();
    WPAD_Init();
    PAD_Init();
    GXRModeObj* mode=VIDEO_GetPreferredMode(nullptr);
    void* fb=MEM_K0_TO_K1(SYS_AllocateFramebuffer(mode));
    console_init(fb,20,20,mode->fbWidth,mode->xfbHeight,mode->fbWidth*VI_DISPLAY_PIX_SZ);
    VIDEO_Configure(mode);
    VIDEO_SetNextFramebuffer(fb);
    VIDEO_SetBlack(false);
    VIDEO_Flush();
    VIDEO_WaitVSync();
    printf("\n\n");
}
// The PC asks for `told`, for a minute.
static void answer() {
    for(int tries=0;net_init()<0;) if(++tries==10) return;
    const int fd=net_socket(AF_INET,SOCK_STREAM,0);
    sockaddr_in at{};
    at.sin_len=sizeof at; at.sin_family=AF_INET; at.sin_port=htons(Port);
    unsigned on=1;
    if(fd<0 || net_bind(fd,(sockaddr*)&at,sizeof at)<0 || net_listen(fd,1)<0 || net_ioctl(fd,FIONBIO,&on)<0) return;
    for(int t=0;t<600;++t) {
        sockaddr_in from{};
        socklen_t n=sizeof from;
        const int c=net_accept(fd,(sockaddr*)&from,&n);
        if(c>=0) {
            for(unsigned done=0;done<toldLength;) {
                const int sent=net_write(c,told+done,toldLength-done);
                if(sent>0) done+=sent;
                else if(sent!=-EAGAIN) break;
            }
            usleep(500*1000);
            net_close(c);
            break;
        }
        usleep(100*1000);
    }
    net_close(fd);
}
int main() {
    screen();
    if(!fatInitDefault()) say("No SD card.\n");
    else say("%s\n",work()?"done":"FAILED");
    fatUnmount("sd");
    answer();
    return 0;                                    // the Homebrew Channel
}
