#pragma once
#include "load_method.h"
#include <cerrno>
namespace bootchoice {
using namespace loadmethod;
static const char *title(Mode m) {
    return m==USB?"Load Method: USB":m==Disc?"Load Method: Disc":"Load Method: Auto";
}
static Mode next(Mode m,bool right) {
    if(m==USB) return right?Disc:Auto;
    if(m==Disc) return right?Auto:USB;
    return right?USB:Disc;
}
// Store an override next to the active Homebrew app. Never rewrite Project+ XML.
static const char pref[]="bo-mode.cfg",old[]="bo-mode.bak",tmp[]="bo-mode.tmp";
static Mode readMode(const char *path) {
    FILE *f=fopen(path,"rb");
    if(!f) return Unknown;
    int c=fgetc(f);
    bool valid=fgetc(f)==EOF && feof(f) && !ferror(f);
    fclose(f);
    if(!valid) return Unknown;
    return c=='U'?USB:c=='D'?Disc:c=='A'?Auto:Unknown;
}
static Mode current() {
    Mode m=readMode(pref);
    if(m==Unknown) m=readMode(old);
    if(m==Unknown) m=loadmethod::scan();
    return m==Unknown?Auto:m;
}
static bool save(Mode m) {
    if(m!=Auto && m!=USB && m!=Disc) return false;
    if(readMode(pref)==m) return true;
    const Byte c=m==USB?'U':m==Disc?'D':'A';
    if(!writeExact(tmp,&c,1) || readMode(tmp)!=m) return false;
    bool backup=readMode(pref)!=Unknown;
    if(backup) {
        if(remove(old)!=0 && errno!=ENOENT) return false;
        if(rename(pref,old)!=0) return false;
    } else if(remove(pref)!=0 && errno!=ENOENT) return false;
    if(rename(tmp,pref)!=0 || readMode(pref)!=m) {
        if(backup && readMode(pref)==Unknown) rename(old,pref);
        return false;
    }
    remove(old);
    return true;
}
static bool usbOrigin(const char *arg) {
    if(!arg) return false;
#ifdef BO_MEDIA_LAB
#ifdef BO_PREVIEW
    if(!strcasecmp(arg,"usb:/apps/bo-preview/boot.dol") ||
       !strcasecmp(arg,"usb1:/apps/bo-preview/boot.dol")) return true;
#endif
    if(!strcasecmp(arg,"usb:/apps/bo-verify/boot.dol") ||
       !strcasecmp(arg,"usb1:/apps/bo-verify/boot.dol")) return true;
#endif
    return !strcasecmp(arg,"usb:/apps/brawl-wii-check/boot.dol") ||
           !strcasecmp(arg,"usb1:/apps/brawl-wii-check/boot.dol");
}
}
