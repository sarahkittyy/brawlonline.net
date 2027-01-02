#pragma once
// A bug report's zip, in memory, its files stored as they are, and the log's lines for its text (report.h; test:
// tools/wii/test_bug_report.py).
#include <stdint.h>
#include <stdio.h>
#include <string.h>
namespace report {
struct Zip {
    unsigned char* out; unsigned cap;
    unsigned n=0,files=0;
    struct Entry { char name[64]; uint32_t crc,size,at; } entry[16];
    Zip(unsigned char* to,unsigned room):out(to),cap(room) {}
    static uint32_t crc32(const unsigned char* p,unsigned n) {
        static uint32_t table[256];
        if(!table[1]) for(uint32_t i=0;i<256;++i) { uint32_t v=i; for(int j=0;j<8;++j) v=v>>1^(v&1?0xedb88320u:0); table[i]=v; }
        uint32_t c=~0u;
        while(n--) c=c>>8^table[(c^*p++)&255];
        return ~c;
    }
    void put(uint32_t v,int bytes) { while(bytes--) { out[n++]=(unsigned char)v; v>>=8; } }
    // What both of a file's heads say of it, from "version needed" on.
    void head(const Entry& e) {
        put(10,2); put(0,2); put(0,2);           // as they are, no flags
        put(0,2); put(0x5c21,2);                 // 2026-01-01: the files say themselves when they are from
        put(e.crc,4); put(e.size,4); put(e.size,4);
        put(strlen(e.name),2); put(0,2);
    }
    static unsigned tail(unsigned files) { return files*(46+64)+22; }
    // Where the next file's bytes may be read to, and how many fit: then add() them under a name.
    unsigned char* space(unsigned& room) {
        const unsigned before=n+30+64,after=tail(files+1);
        room=files<sizeof entry/sizeof *entry && before+after<cap?cap-before-after:0;
        return out+before;
    }
    bool add(const char* name,const unsigned char* data,unsigned size) {
        unsigned room; space(room);
        if(size>room || !*name || strlen(name)>=sizeof entry[0].name) return false;
        Entry& e=entry[files++];
        snprintf(e.name,sizeof e.name,"%s",name);
        e.crc=crc32(data,size); e.size=size; e.at=n;
        memmove(out+n+30+strlen(name),data,size);
        put(0x04034b50,4); head(e);
        memcpy(out+n,e.name,strlen(e.name)); n+=strlen(e.name)+size;
        return true;
    }
    unsigned finish() {
        const unsigned from=n;
        for(unsigned i=0;i<files;++i) {
            put(0x02014b50,4); put(10,2); head(entry[i]);
            put(0,2); put(0,2); put(0,2); put(0,4); put(entry[i].at,4);
            memcpy(out+n,entry[i].name,strlen(entry[i].name)); n+=strlen(entry[i].name);
        }
        const unsigned size=n-from;
        put(0x06054b50,4); put(0,2); put(0,2); put(files,2); put(files,2); put(size,4); put(from,4); put(0,2);
        return n;
    }
};
// What a report's text takes along of the game's log, in case the zip never arrives: the log's first line (version, date),
// then the crash, or where the game stood still; without either its last fight, or its end. False: nothing to say.
inline bool excerpt(const char* log,char* out,unsigned cap) {
    static const char* const marks[]={"CRASH ","STANDS STILL","fight on stage "};
    const char* from=nullptr;
    for(const char* what:marks) {
        for(const char* at=log;(at=strstr(at,what));++at) from=at;
        if(from) break;
    }
    const unsigned size=strlen(log);
    if(!from) from=log+(size>400?size-400:0);
    while(from>log && from[-1]!='\n') --from;
    unsigned n=0;
    const auto add=[&](const char* s,const char* end) { for(;s<end && n+1<cap;++s) if(*s!='\r') out[n++]=*s; };
    if(from>log) { const char* const end=strchr(log,'\n'); add(log,end+1); }
    add(from,log+size);
    while(n && out[n-1]=='\n') --n;
    out[n]=0;
    return n!=0;
}
}
