#pragma once
// What the game loads beside our plugin. Project+ loads every .rel in pf/plugins that its search finds, and that
// search passes over files without the archive flag: Windows leaves the flag off what it unpacks from a zip that
// doesn't ask for it, as ours was until 2027.
namespace plugins {
static void findable(const char* path) {
    const int flags=FAT_getAttr(path);
    if(flags>=0 && !(flags&ATTR_ARCHIVE)) FAT_setAttr(path,unsigned(flags)|ATTR_ARCHIVE);
}
static bool isRel(const char* name) {
    const unsigned n=strlen(name);
    return n>4 && name[0]!='.' && !strcasecmp(name+n-4,".rel");   // (macOS keeps notes of its own as "._<name>")
}
// Project+ 3.2.1's own three, and ours.
static bool belongs(const char* name) {
    static const char* const known[]={"PPOnline.rel","AsyncRSP.rel","lavaInjectLoader.rel","lavaNeutralSpawns.rel"};
    for(auto k:known) if(!strcasecmp(name,k)) return true;
    return false;
}
// The first that doesn't belong there. False: there is none.
static bool other(const char* folder,char* name,unsigned size) {
    DIR* d=opendir(folder);
    if(!d) return false;
    bool found=false;
    while(const dirent* e=readdir(d)) {
        if(!isRel(e->d_name) || belongs(e->d_name) || strlen(e->d_name)>=size) continue;
        char path[340]; struct stat st;
        snprintf(path,sizeof path,"%s/%s",folder,e->d_name);
        if(stat(path,&st) || !S_ISREG(st.st_mode)) continue;
        strcpy(name,e->d_name);
        found=true;
        break;
    }
    closedir(d);
    return found;
}
// Moves every other one to the folder "Old", where the game doesn't look, as the launcher's Make SD card does
// (wii_card, card.rs). Project+ 3.2.0 had a Physics.rel that 3.2.1 took out: 3.2.1 unpacked over it leaves it there, the
// game lands some air dodges a frame sooner than the opponent's, and the match ends as a desync (bug #1259).
// False: one is still there, its name in `name`.
static bool clear(const char* drive,char* name,unsigned size) {
    char folder[64],old[72],to[360],from[340];
    snprintf(folder,sizeof folder,"%s:/Project+/pf/plugins",drive);
    snprintf(old,sizeof old,"%s/Old",folder);
    bool moved=false;
    // (Looked for anew after each: a folder isn't changed while it is read.)
    for(int i=0;i<32 && other(folder,name,size);++i) {
        mkdir(old,0777);
        const int stem=int(strlen(name))-4;
        snprintf(to,sizeof to,"%s/%s",old,name);
        for(int n=2;n<100 && exists(to);++n) snprintf(to,sizeof to,"%s/%.*s (%d).rel",old,stem,name,n);   // an earlier one stays
        snprintf(from,sizeof from,"%s/%s",folder,name);
        if(exists(to) || rename(from,to)) return false;
        moved=true;
    }
    if(other(folder,name,size)) return false;
    if(moved) {
        static const char why[]="Moved to make room for BrawlOnline's In-Game plugin\r\n";
        snprintf(to,sizeof to,"%s/README.txt",old);
        writeExact(to,(const Byte*)why,sizeof why-1);
    }
    return true;
}
}
