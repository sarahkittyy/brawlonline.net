#pragma once
#include <stdio.h>
#include <string.h>
#include <strings.h>
#include <dirent.h>
#include <sys/stat.h>
#include <errno.h>
#include "wbfs_drive.h"

// Local hints only. Never choose a write destination or start a title here.
namespace media {
enum Result { Unknown, Missing, Other, US };
static const char *label(Result r) {
    return r==US?"US":r==Other?"other":r==Missing?"-":"?";
}
// The launcher in worker/launcher_delta.py uses these top-level, case-sensitive
// name hints in Auto mode. A Wii header alone does not select USB in Auto.
static bool autoEntry(const char *name) {
    return strstr(name,"Super Smash Bros. Brawl") || strstr(name,"RSBE01") ||
           strstr(name,"RSBP01") || strstr(name,"RSBJ01") || strstr(name,"RSBK01");
}
enum AutoHint { NoName, NameFound, Unreadable };
static inline AutoHint autoHint(const char *folder) {
    DIR *d=opendir(folder);
    if(!d) return errno==ENOENT?NoName:Unreadable;
    AutoHint hint=Unreadable;
    for(unsigned left=512;left;--left) {
        errno=0;
        dirent *e=readdir(d);
        if(!e) { hint=errno?Unreadable:NoName;break; }
        if(autoEntry(e->d_name)) {
            hint=NameFound;break;
        }
    }
    closedir(d);
    return hint;
}
// USB loaders name a game's folder or file after its disc ID: "Title [RMCE01]", "RMCE01_Title" or "RMCE01". One that
// names another game than a Brawl needn't be opened: a drive can hold hundreds.
static bool otherGame(const char *name) {
    auto id=[](const char *p) {
        for(int i=0;i<6;i++) if(!(p[i]>='A' && p[i]<='Z') && !(p[i]>='0' && p[i]<='9')) return false;
        return strncmp(p,"RSB",3)!=0;
    };
    const char *dot=strrchr(name,'.');
    size_t n=strlen(name);
    if(dot && (!strcasecmp(dot,".wbfs") || !strcasecmp(dot,".iso"))) n=dot-name;
    if(n>=8 && name[n-8]=='[' && name[n-1]==']') return id(name+n-7);
    return (n==6 || (n>6 && name[6]=='_')) && id(name);
}
static char imageId[7]={};      // the disc ID of the last image() that is a Wii game
static Result image(const char *path, bool wbfs) {
    imageId[0]=0;
    FILE *fp=fopen(path,"rb");
    if(!fp) return Unknown;
    unsigned char h[32]={};
    bool ok=fread(h,1,sizeof h,fp)==sizeof h;
    if(ok && wbfs) {
        ok=!memcmp(h,"WBFS",4) && h[8]>=9 && h[8]<=16 &&
           h[9]>=15 && h[9]<=26 && h[12]!=0;
        if(ok) {
            // Single-game file: disc info starts after the HD header.
            // The slot marker is not a WBFS block address.
            long offset=1L<<h[8];
            ok=!fseek(fp,offset,SEEK_SET) &&
               fread(h,1,sizeof h,fp)==sizeof h;
        }
    }
    fclose(fp);
    if(!ok) return Unknown;
    // /games also holds Nintendont ISOs. Ignore only a real GameCube header.
    if(memcmp(h+24,"\x5d\x1c\x9e\xa3",4)) {
        if(!wbfs && !memcmp(h+28,"\xc2\x33\x9f\x3d",4)) return Missing;
        return Unknown;
    }
    memcpy(imageId,h,6);
    return !memcmp(h,"RSBE01",6)?US:Other;
}
static bool complete(const char *file) {
    char path[512];
    size_t len=strlen(file);
    if(len<6 || len>=sizeof path || strcasecmp(file+len-5,".wbfs")) return false;
    memcpy(path,file,len+1);
    FILE* f=fopen(file,"rb");
    if(!f) return false;
    unsigned char h[32];
    bool ok=fread(h,1,32,f)==32 && !memcmp(h,"WBFS",4) && h[8]>=9 && h[8]<=16 &&
            h[9]>=15 && h[9]<=26 && h[12]!=0;
    fclose(f);
    if(!ok) return false;
    unsigned long long sectors=0;
    for(unsigned i=4;i<8;i++) sectors=sectors*256+h[i];
    unsigned long long required=sectors<<h[8],total=0;
    unsigned long long first=0,last=0;
    bool gap=false;
    for(unsigned i=0;i<10;i++) {
        if(i) path[len-1]='0'+i;
        struct stat st;
        if(stat(path,&st)) {
            if(!i || errno!=ENOENT) return false;
            gap=true;
            continue;
        }
        if(gap) return false;
        unsigned long long size=sizeof(st.st_size)>4 ? (unsigned long long)st.st_size : (unsigned)st.st_size;
        if(!S_ISREG(st.st_mode) || !size || size%512 || (i && (last!=first || size>first))) return false;
        if(!i) first=size;
        total+=size;
        last=size;
    }
    return total==required && total>=(1ull<<h[9]);
}
// Brawl Mod Loader's frag.c advances the last character for both WBFS
// and ISO. Unlike a WBFS, a raw disc has no virtual-to-physical map.
static bool rawComplete(const char* file) {
    char path[512];
    size_t len=strlen(file);
    if(len<5 || len>=sizeof path || strcasecmp(file+len-4,".iso")) return false;
    memcpy(path,file,len+1);
    unsigned long long total=0;
    bool gap=false;
    for(int i=0;i<10;i++) {
        if(i) path[len-1]='0'+i;
        struct stat st;
        if(stat(path,&st)) {
            if(!i || errno!=ENOENT) return false;
            gap=true;
            continue;
        }
        if(gap || !S_ISREG(st.st_mode)) return false;
        unsigned long long size=sizeof(st.st_size)>4 ? (unsigned long long)st.st_size : (unsigned)st.st_size;
        if(!size || size%512 || size>8511160320ull-total) return false;
        total+=size;
    }
    return total==8511160320ull;
}
// Whether Project+'s loader finds the image by itself: it is told "RSBE01" and looks in wbfs alone, for a file or a folder
// with the disc ID in its name. Of anything else it says nothing: the screen goes black and it ends (bug #1287).
static bool layout(const char *path,bool wbfs=true) {
    if(!strncasecmp(path,"card:/wbfs/",11)) path+=11;
    else if(!strncasecmp(path,"usb:/wbfs/",10)) path+=10;
    else if(!strncasecmp(path,"sd:/wbfs/",9)) path+=9;
    else return false;
    const char *name=path,*slash=strchr(name,'/');
    const char *canonical=wbfs?"RSBE01.wbfs":"RSBE01.iso";
    const char *suffix=wbfs?"[RSBE01].wbfs":"[RSBE01].iso";
    if(!slash) return !strcasecmp(name,canonical) ||
        (strlen(name)>strlen(suffix) && !strcasecmp(name+strlen(name)-strlen(suffix),suffix));
    size_t n=slash-name;
    if(strcasecmp(slash+1,canonical)) return false;
    return (n==6 && !strncasecmp(name,"RSBE01",6)) ||
           (n>=8 && !strncasecmp(name,"RSBE01_",7)) ||
           (n>=8 && !strncasecmp(slash-8,"[RSBE01]",8));
}
// What to call it instead. `path`: the whole image.
static const char *rename(const char *path,bool wbfs,bool sd) {
    static char text[96];
    char part[512];
    struct stat st;
    snprintf(part,sizeof part,"%s",path);
    if(part[0]) part[strlen(part)-1]='1';
    const char *second=stat(part,&st)?"":wbfs?" + .wbf1":" + .is1";
    snprintf(text,sizeof text,"Rename Brawl to wbfs/RSBE01/RSBE01.%s%s on the %s.",wbfs?"wbfs":"iso",second,sd?"SD card":"USB drive");
    return text;
}
enum SdState { None, WrongPath, Iso, Incomplete, Ready, Multiple };
static SdState sdState=None;
struct Scan {
    unsigned copies=0, sizesOk=0;
    char selected[512]={};
    bool selectedWbfs=false;
    bool stillReadable() const {
        return copies==1 && sizesOk==1 && selected[0] && image(selected,selectedWbfs)==US &&
               (selectedWbfs?complete(selected):rawComplete(selected));
    }
    bool partial=false, limited=false, unavailable=false;
    bool table=false;            // from a WBFS partition's table of games, no file
    bool beside=false;           // and Brawl is a file beside that partition, where the loader doesn't look
    bool every=false;            // also what is named after another game
    unsigned others=0,read=0;    // entries passed over for their name; all entries, against a broken folder without an end
    // The launcher selects USB on any name match. Track the relation to a
    // valid US image separately so an unrelated entry never verifies a game.
    bool anyName=false, autoName=false;
    bool region=false;           // a Brawl of another region is there
    bool badBrawl=false;         // a file named as Brawl that is no Wii disc image, or doesn't open
    char found[160]={};          // the first US Brawl, whole or not
    char unread[160]={};         // the first such file of any name, a Brawl before others
    char lost[160]={};           // the first folder or listed entry the drive gave no answer about (bug #1298)
    void noAnswer(const char *path) {
        partial=true;
        if(!lost[0]) snprintf(lost,sizeof lost,"%s",path);
    }
    void cannotRead(const char *path) {
        const bool brawl=autoEntry(path);
        if(!unread[0] || (brawl && !badBrawl)) snprintf(unread,sizeof unread,"%s",path);
        badBrawl|=brawl;
    }
    // Why there is none to play, for a drive that was read.
    const char *none(bool sd) const {
        if(badBrawl) return sd?"Brawl on the SD card can't be read. Copy it again.":
                               "Brawl on the USB drive can't be read. Copy it again.";
        if(region) return sd?"Brawl on the SD card is not the US version.":
                             "Brawl on the USB drive is not the US version.";
        if(lost[0]) return sd?"Part of the SD card can't be read. Try another card.":
                              "Part of the USB drive can't be read. Try another USB drive.";
        if(table) return beside?"Brawl has to be on the USB drive's WBFS partition.":"No Brawl on the USB drive (WBFS).";
        return sd?"No Brawl in the SD card's wbfs folder.":"No Brawl in the USB drive's wbfs folder.";
    }
    // For a problem report.
    void about(char *out,unsigned size,Result result) const {
        snprintf(out,size,"%s; %u copies, %u complete, %u entries, %u passed over%s%s%s%s%s%s%s",summary(result),copies,sizesOk,
                 read,others,region?", other region":"",found[0]?", at ":"",found,unread[0]?", can't read ":"",unread,
                 lost[0]?", no answer about ":"",lost);
    }
    const char *summary(Result result) const {
        if(unavailable) return "Not connected or unreadable";
        if(table) return copies?"Brawl on a WBFS partition":none(false);
        if(limited) return "Scan limit reached";
        if(partial) return copies?"Partial scan. Check drive.":"Read error or invalid header";
        if(copies>1) return "Multiple US images. Check selection.";
        if(copies) return sizesOk?"US header and part sizes OK":"US header. Check split parts.";
        return result==Other?"Other disc ID. Need RSBE01":"No Brawl image found";
    }
};
static Result scan(const char *base,int &budget,Scan &info,int depth=0,bool named=false) {
    DIR *dir=opendir(base);
    if(!dir) {
        if(depth) info.noAnswer(base);
        else info.partial=info.unavailable=true;      // no drive, as a rule
        return Unknown;
    }
    const char *leaf=strrchr(base,'/');
    bool checkNames=depth==1 && leaf && !strcasecmp(leaf+1,"wbfs");
    Result result=Missing;
    for(;;) {
        errno=0;
        dirent *e=readdir(dir);
        if(!e) { if(errno) info.noAnswer(base); break; }
        if(++info.read>32768) { info.partial=info.limited=true; break; }
        const char *name=e->d_name;
        if(!strcmp(name,".") || !strcmp(name,"..")) continue;
        const char *ext=strrchr(name,'.');
        bool wbfs=ext && !strcasecmp(ext,".wbfs");
        bool candidate=wbfs || (ext && !strcasecmp(ext,".iso"));
        bool folder=depth==1 || (!depth && (!strcasecmp(name,"wbfs") || !strcasecmp(name,"games")));
        if(!folder && !candidate) continue;
        if(!info.every && depth && otherGame(name)) { ++info.others; continue; }
        // Each of the rest is looked up on the drive, which takes its time.
        if(budget<=0) { info.partial=info.limited=true; break; }
        --budget;
        char path[512];
        const char *sep=*base && base[strlen(base)-1]=='/'?"":"/";
        int n=snprintf(path,sizeof path,"%s%s%s",base,sep,name);
        struct stat st;
        if(n<0 || n>=(int)sizeof path) { info.partial=true; continue; }
        if(stat(path,&st)) { info.noAnswer(path); continue; }
        Result next=Missing;
        if(checkNames) {
            named=autoEntry(name);
            if(named) info.anyName=true;
        }
        if(folder && S_ISDIR(st.st_mode)) next=scan(path,budget,info,depth+1,named);
        else if(candidate && S_ISREG(st.st_mode)) {
            next=image(path,wbfs);
            // A Mac leaves a small "._" file beside each it copies.
            if(next==Unknown && !strncmp(name,"._",2)) next=Missing;
            if(next==Unknown) info.cannotRead(path);
            if(next==Other && autoEntry(imageId)) info.region=true;
        }
        if(next==US) {
            result=US;
            if(S_ISREG(st.st_mode)) {
                bool sized=wbfs?complete(path):rawComplete(path);
                ++info.copies;
                if(!info.found[0]) snprintf(info.found,sizeof info.found,"%.159s",path);
                if(sized) {
                    ++info.sizesOk;
                    memcpy(info.selected,path,n+1);
                    info.selectedWbfs=wbfs;
                }
                if(named) info.autoName=true;
                if(strncasecmp(path,"sd:/",4) && strncasecmp(path,"card:/",6)) continue;
                SdState s=!layout(path,wbfs)?WrongPath:sized?Ready:wbfs?Incomplete:Iso;
                if(s==Ready && sdState==Ready) sdState=Multiple;
                else if(s>sdState) sdState=s;
            }
        }
        if(next==Unknown) info.partial=true;
        if(result!=US && (next==Unknown || (next==Other && result==Missing))) result=next;
    }
    closedir(dir);
    return info.partial && result!=US?Unknown:result;
}
// The drive's Brawl. Without one, what is named after other games is opened too: a name can be wrong.
static Result find(const char *base,Scan &info) {
    int budget=2048;
    info=Scan{};
    const Result result=scan(base,budget,info);
    if(info.copies || !info.others) return result;
    info=Scan{};
    info.every=true;
    budget=512;
    return scan(base,budget,info);
}
// A USB drive with a WBFS partition: whatever the files say, the loader plays from that alone.
static Result fromTable(const wbfsdrive::Found &f,Scan &info) {
    const bool files=info.copies;
    info=Scan{};
    info.table=true;
    info.beside=files && !f.us;
    info.copies=info.sizesOk=f.us;
    info.region=f.region;
    info.badBrawl=f.broken;
    return f.us?US:f.broken?Unknown:f.region?Other:Missing;
}
}
