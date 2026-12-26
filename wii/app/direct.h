#pragma once
// The update feed: static files on brawlonline.net, made and signed by tools/wii/release.py (docs/wii.md).
// latest-wii.yml names the newest app and game plugin; a package is their product, number, signature and bytes.
// Nothing about the console or the player is sent.
#include <bearssl.h>
#include <time.h>
extern "C" {
extern const br_x509_trust_anchor wii_roots[];
extern const unsigned wii_root_count;
}
// A package is kept as the envelope the card's receipts have. Its last 32 bytes only find a damaged card: what
// decides is the release signature (wire.h).
static const Byte channel[32]={'B','r','a','w','l',' ','O','n','l','i','n','e',' ','W','i','i',' ','e','n','v','e','l','o','p','e'};
namespace direct {
static const char host[]="brawlonline.net";
static const char folder[]="/updates/launcher/";
static br_ssl_client_context client;
static br_x509_minimal_context cert;
static br_sslio_context stream;
alignas(32) static Byte buffer[BR_SSL_BUFSIZE_BIDI];
static uint64_t start;
static int receive(void* ctx,unsigned char* p,size_t n) {
    if(ticks_to_millisecs(gettime()-start)>24000) return -1;
    int k=net_read(*(int*)ctx,p,n);
    if(k>0) start=gettime();   // 24 s without data, not in all (slow Wi-Fi)
    return k>0?k:-1;
}
static int send(void* ctx,const unsigned char* p,size_t n) {
    if(ticks_to_millisecs(gettime()-start)>24000) return -1;
    int k=net_write(*(int*)ctx,p,n);
    if(k>0) start=gettime();
    return k>0?k:-1;
}
static int stage=0;
// GET folder/name: at most `max` bytes to `out`. `item`: the progress bar's label.
static bool get(const char* name,Byte* out,unsigned max,unsigned& size,const char* item) {
    stage=1;
    char ip[16]={};
    if(if_config(ip,nullptr,nullptr,true,3)<0) return false;
    stage=2;
    auto* h=net_gethostbyname(host);
    if(!h || h->h_length!=4 || !h->h_addr_list || !h->h_addr_list[0]) return false;
    sockaddr_in dst{};
    dst.sin_len=sizeof dst; dst.sin_family=AF_INET; dst.sin_port=htons(443);
    memcpy(&dst.sin_addr.s_addr,h->h_addr_list[0],4);
    int fd=net_socket(AF_INET,SOCK_STREAM,0);
    if(fd<0) return false;
    struct End { int fd; ~End(){net_close(fd);} } end{fd};
    timeval timeout={6,0};
    net_setsockopt(fd,SOL_SOCKET,SO_RCVTIMEO,&timeout,sizeof timeout);
    net_setsockopt(fd,SOL_SOCKET,SO_SNDTIMEO,&timeout,sizeof timeout);
    stage=3;
    start=gettime();
    if(net_connect(fd,(sockaddr*)&dst,sizeof dst)) return false;
    br_ssl_client_init_full(&client,&cert,wii_roots,wii_root_count);
    time_t now=time(nullptr);
    if(now<=0) return false;
    br_x509_minimal_set_time(&cert,719528+now/86400,now%86400);
    br_ssl_engine_set_buffer(&client.eng,buffer,sizeof buffer,1);
    Byte seed[32];
    if(!entropy::seed(seed)) return false;
    br_ssl_engine_inject_entropy(&client.eng,seed,sizeof seed);
    memset(seed,0,sizeof seed);
    stage=4;
    if(!br_ssl_client_reset(&client,host,0)) return false;
    br_sslio_init(&stream,&client.eng,receive,&fd,send,&fd);
    char head[256];
    int n=snprintf(head,sizeof head,"GET %s%s HTTP/1.1\r\nHost: %s\r\nUser-Agent: brawl-online-wii/%u\r\n"
        "Accept-Encoding: identity\r\nConnection: close\r\n\r\n",folder,name,host,Build);
    if(n<=0 || n>=int(sizeof head) || br_sslio_write_all(&stream,head,n) || br_sslio_flush(&stream)) {
        stage=100+br_ssl_engine_last_error(&client.eng); return false;
    }
    stage=5;
    static char heads[4097]; unsigned used=0;
    while(used<sizeof heads-1) {
        if(br_sslio_read_all(&stream,heads+used,1)) {stage=200+br_ssl_engine_last_error(&client.eng);return false;}
        if(++used>=4 && !memcmp(heads+used-4,"\r\n\r\n",4)) break;
    }
    heads[used]=0;
    if(used>=sizeof heads-1 || strncmp(heads,"HTTP/1.1 200 ",13)) return false;
    size=~0u;
    for(const char* p=heads;(p=strstr(p,"\r\n"));) {
        p+=2;
        if(!strncasecmp(p,"content-length:",15)) size=strtoul(p+15,nullptr,10);
    }
    stage=7;
    if(!size || size>max) return false;
    unsigned last=0;
    if(item) ui::progress(0,size,last,item);
    for(unsigned pos=0;pos<size;) {
        unsigned part=size-pos;
        if(part>32768) part=32768;
        if(br_sslio_read_all(&stream,out+pos,part)) return false;
        pos+=part;
        if(item) ui::progress(pos,size,last,item);
    }
    stage=0;
    return true;
}
// "key: 12" at the start of a line of the feed.
static unsigned number(const char* text,const char* key) {
    const unsigned n=strlen(key);
    for(const char* p=text;p;p=strchr(p,'\n'),p=p?p+1:nullptr)
        if(!strncmp(p,key,n) && p[n]==':') return strtoul(p+n+1,nullptr,10);
    return 0;
}
static unsigned newest[2];                     // app, game plugin
static bool feed() {
    static char text[2049];
    unsigned n=0;
    if(!get("latest-wii.yml",(Byte*)text,sizeof text-1,n,nullptr)) return false;
    text[n]=0;
    newest[0]=number(text,"app");
    newest[1]=number(text,"game");
    if(newest[0] && newest[1]) return true;
    stage=6;
    return false;
}
// The newest app or game plugin to `reply` when it is newer than `v`, else an empty envelope. The feed is not
// signed: a wrong number in it can only lead to a package that wire::signedBuild refuses.
static bool pull(bool game,unsigned v) {
    if(!game && !feed()) return false;
    const unsigned offered=newest[game];
    unsigned n=0;
    if(offered>v) {
        char name[40];
        snprintf(name,sizeof name,game?"wii-game-%u.bwg":"wii-app-%u.bwc",offered);
        if(!get(name,reply+12,wire::Max+8,n,game?"Game update":"Brawl Online for Wii")) return false;
        stage=7;
        if(n<72 || memcmp(reply+12,game?"BWG1":"BWC1",4) || wire::load(reply+16)!=offered) return false;
        n-=8;                                  // signature and bytes already sit at reply+20
    }
    memcpy(reply,"BWR1",4);
    wire::store(reply+4,offered);
    memset(reply+8,0,8);
    wire::store(reply+16,n);
    stage=0;
    return wire::mac(channel,reply,n+20,reply+n+20);
}
}
