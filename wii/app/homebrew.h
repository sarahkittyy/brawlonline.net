#pragma once
// Called only from the checker directory, after a verified swap or on startup.
// Homebrew metadata is cosmetic. Failure must never roll back a working DOL.
namespace homebrew {
#include "check_icon.h"
static Byte scratch[sizeof banner];
static bool missing(const char* path) {
    struct stat st;
    return stat(path,&st)!=0 && errno==ENOENT;
}
static bool same(const char* path,const Byte* bytes,unsigned n) {
    return n<=sizeof scratch && readExact(path,scratch,n) && !memcmp(bytes,scratch,n);
}
static bool replace(const char* path,const char* tmp,const char* saved,
                    const Byte* bytes,unsigned n,bool keep) {
    if(same(path,bytes,n)) return true;
    struct stat st;
    bool prior=!missing(path);
    if(prior && (stat(path,&st) || !S_ISREG(st.st_mode) || !missing(saved))) return false;
    if(missing(tmp)) {
        int flags=O_WRONLY|O_CREAT|O_EXCL;
#ifdef O_BINARY
        flags|=O_BINARY;
#endif
        int fd=open(tmp,flags,0600);
        if(fd<0) return false;
        bool ok=write(fd,bytes,n)==int(n) && fsync(fd)==0;
        if(close(fd) || !ok) {remove(tmp);return false;}
    }
    if(!same(tmp,bytes,n)) return false;
    if(prior && (!missing(saved) || rename(path,saved))) return false;
    if(!missing(path) || rename(tmp,path)) {
        if(prior && missing(path)) rename(saved,path);
        return false;
    }
    if(!same(path,bytes,n)) {
        if(prior && missing(tmp) && !rename(path,tmp)) rename(saved,path);
        return false;
    }
    if(prior && !keep) remove(saved);
    return true;
}
static bool sync(unsigned build) {
    if(!build) return false;
    // A power loss between the two renames can leave the previous XML here.
    if(missing("meta.xml") && !missing("bo-meta.prev")) {
        struct stat st;
        if(stat("bo-meta.prev",&st) || !S_ISREG(st.st_mode) ||
           rename("bo-meta.prev","meta.xml")) return false;
    }
    static char text[4096];
    const char *name="<name>Brawl Online for Wii</name>";
    // The Homebrew Channel's list shows the short one, the app's own page there the long one.
    const char *about="<short_description>Rollback for P+!</short_description>";
    const char *more="<long_description>Rollback for P+!</long_description>";
    if(missing("meta.xml")) {
        snprintf(text,sizeof text,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<app version=\"1\">%s"
            "<coder>Brawl Online by sarahkittyy / Wii port by Hero88go and Seimy</coder>"
            "<version>%u</version>%s%s<ahb_access/></app>\n",
            name,build,about,more);
    } else {
        FILE* f=fopen("meta.xml","rb");
        if(!f) return false;
        size_t len=fread(text,1,sizeof text,f);
        bool ok=len<sizeof text && feof(f) && !ferror(f);
        fclose(f);
        if(!ok || memchr(text,0,len)) return false;
        text[len]=0;
        // Check 23 renamed the app. Accept the old name and write the new one.
        auto swap=[](char* text,const char* from,const char* to) {
            char* at=strstr(text,from);
            if(!at) return;
            size_t a=strlen(from),b=strlen(to);
            if(strlen(text)-a+b>=4000) return;
            memmove(at+b,at+a,strlen(at+a)+1);
            memcpy(at,to,b);
        };
        swap(text,"<name>Brawl Online Wii Check</name>",name);
        swap(text,"<name>Brawl Online Wii</name>",name);
        swap(text,"<short_description>Project+ checks and updates</short_description>",about);
        swap(text,"<short_description>Play and update Brawl Online</short_description>",about);
        // It named the game files' version, which an update of the game left behind.
        if(char* at=strstr(text,"<long_description>Project+ online. Game files from ")) {
            static char old[256];
            const char* close="</long_description>";
            char* end=strstr(at,close);
            size_t n=end ? end-at+strlen(close) : 0;
            if(n && n<sizeof old) {
                memcpy(old,at,n);
                old[n]=0;
                swap(text,old,more);
            }
        }
        // v27: Homebrew Channel must start the app with hardware access (AHBPROT off), as it
        // does the Project+ launcher (its meta.xml has <ahb_access/>). Project+'s loader.dol
        // (USB Loader GX) needs it to reload into the cIOS that streams Brawl from USB; without
        // it a real Wii booted Brawl without USB access: "An error has occurred" disc screen.
        if(!strstr(text,"<ahb_access") && strstr(text,"</app>"))
            swap(text,"</app>","<ahb_access/></app>");
        char* begin=strstr(text,"<version>");
        if(!begin || !strstr(text,name) || !strstr(text,"</app>")) return false;
        begin+=9;
        char* end=strstr(begin,"</version>");
        if(!end || end==begin || strspn(begin,"0123456789")!=size_t(end-begin) ||
           strstr(end,"<version>")) return false;
        char digits[16];
        int count=snprintf(digits,sizeof digits,"%u",build);
        if(count<=0 || size_t(begin-text)+count+strlen(end)>=sizeof text) return false;
        memmove(begin+count,end,strlen(end)+1);
        memcpy(begin,digits,count);
    }
    if(!replace("meta.xml","bo-meta.tmp","bo-meta.prev",(const Byte*)text,strlen(text),false))
        return false;
    return replace("icon.png","bo-icon.tmp","bo-icon.bak",banner,sizeof banner-1,true);
}
}
