#pragma once
#include "boot_choice.h"
namespace sources {
enum Device { Auto, USB, SD, Disc };
struct Pair { Device image=Auto, pack=Auto; };
static const char *name(Device v) {
    return v==USB?"USB":v==SD?"SD":v==Disc?"Disc":"Auto";
}
static Device turn(Device v,bool right,bool pack) {
    const int count=pack?3:4;
    return Device((int(v)+(right?1:count-1))%count);
}
static Device pick(Device choice,unsigned usb,unsigned sd) {
    // An explicit choice cannot silently become a different medium.
    if(choice!=Auto) return choice;
    return usb?USB:sd?SD:Disc;
}
static const char pref[]="bo-play.cfg",tmp[]="bo-play.tmp",old[]="bo-play.bak";
static bool readPair(const char* path,Pair& value) {
    FILE *f=fopen(path,"rb");
    if(!f) return false;
    int a=fgetc(f),b=fgetc(f);
    bool ok=fgetc(f)==EOF && feof(f) && !ferror(f);
    fclose(f);
    if(!ok || a<'0'||a>'3'||b<'0'||b>'2') return false;
    value={Device(a-'0'),Device(b-'0')};
    return true;
}
static Pair current() {
    Pair value;
    if(readPair(pref,value)||readPair(old,value)) return value;
    auto prev=bootchoice::current();
    value.image=prev==loadmethod::USB?USB:prev==loadmethod::Disc?Disc:Auto;
    return value;
}
static bool save(Pair value) {
    if(unsigned(value.image)>Disc || unsigned(value.pack)>SD) return false;
    const Byte data[]={Byte('0'+value.image),Byte('0'+value.pack)};
    Pair check;
    auto same=[&](const char* p){
        return readPair(p,check) && check.image==value.image && check.pack==value.pack;
    };
    if(same(pref)) return true;
    if(!writeExact(tmp,data,2) || !same(tmp)) return false;
    bool backup=readPair(pref,check);
    if(backup) {
        if(remove(old)!=0 && errno!=ENOENT) return false;
        if(rename(pref,old)!=0) return false;
    } else if(remove(pref)!=0 && errno!=ENOENT) return false;
    if(rename(tmp,pref)!=0 || !same(pref)) {
        if(backup && !readPair(pref,check)) rename(old,pref);
        return false;
    }
    remove(old);
    return true;
}
}
