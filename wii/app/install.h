#pragma once
// The app's own file, replaced on the card (main.cpp, apply). Nothing an earlier try left behind may stop the next one:
// the names here are only this app's, so what lies there under them is replaced. boot.dol stays whole throughout: the
// new one is written beside it, read back and checked before the two change places.
#include <dirent.h>
namespace install {
static const char *const kept="previous.dol";    // the app before this one
static bool missing(const char* path) {
    struct stat st;
    errno=0;
    return stat(path,&st)!=0 && errno==ENOENT;
}
// check-<number>.tmp: a download that was being installed. check-<number>.bak: until 2026-12-30 every update left the
// app before it under such a name, 1.9 MB each, and one there already stopped the next update for good.
static bool leftover(const char* name) {
    if(strncmp(name,"check-",6)) return false;
    const unsigned digits=strspn(name+6,"0123456789");
    return digits && (!strcmp(name+6+digits,".tmp") || !strcmp(name+6+digits,".bak"));
}
static void tidy() {
    for(int rounds=0;rounds<8;++rounds) {        // not removed while the folder is being read
        static char names[16][32];
        unsigned n=0;
        DIR* d=opendir(".");
        if(!d) return;
        while(n<16) {
            const dirent* e=readdir(d);
            if(!e) break;
            if(leftover(e->d_name) && strlen(e->d_name)<sizeof names[0]) strcpy(names[n++],e->d_name);
        }
        closedir(d);
        unsigned gone=0;
        for(unsigned i=0;i<n;++i) gone+=!remove(names[i]);
        if(n<16 || !gone) return;
    }
}
// boot.dol := data. Null, or why not: then the app that was there still is. `good`: the file is the signed one.
template<class Good,class Space>
static const char* app(const Byte* data,unsigned n,unsigned number,Good good,Space space) {
    Byte marker[4];
    if(readExact("installed.bin",marker,4) && wire::load(marker)>number) return "A newer app is on the card.";
    char stage[40];
    snprintf(stage,sizeof stage,"check-%u.tmp",number);
    tidy();
    // The free space a card claims can be wrong, so writing decides.
    if(!writeExact(stage,data,n)) {
        remove(stage);
        if(space(n)) remove(kept);
        if(!writeExact(stage,data,n)) {
            remove(stage);
            const char* issue=space(n);
            return issue?issue:"Cannot write to the card. Check its lock.";
        }
    }
    if(!good(stage)) { remove(stage); return "The card did not keep the update."; }
    const bool had=!missing("boot.dol");
    if(had) {
        if(!missing(kept)) remove(kept);
        if(rename("boot.dol",kept)) { remove(stage); return "Cannot replace boot.dol on the card."; }
    }
    const char* issue=rename(stage,"boot.dol")?"Cannot replace boot.dol on the card.":
        good("boot.dol")?nullptr:"The card did not keep the update.";
    if(issue) {
        if(had) { if(!missing("boot.dol")) remove("boot.dol"); rename(kept,"boot.dol"); }
        remove(stage);
        return issue;
    }
    // Only says which app this is. The app is in place whether it can be written or not.
    Byte is[4];
    wire::store(is,number);
    writeExact("installed.bin",is,4);
    return nullptr;
}
}
// Which updates may still be tried without being asked for. An update that cannot be installed is otherwise downloaded
// and refused again for as long as the feed has it. Options > Updates forgets this.
namespace tried {
constexpr unsigned Downloads=3,Installs=2;       // a run; ever (tried.bin, written before the try: it may not come back)
static struct { uint32_t magic,number[2],count[2]; } book;
static uint32_t here[2],times[2];
constexpr uint32_t Magic=0x424f5431;             // "BOT1"
static void load() {
    if(!readExact("tried.bin",(Byte*)&book,sizeof book) || book.magic!=Magic) { memset(&book,0,sizeof book); book.magic=Magic; }
}
static bool allowed(bool game,uint32_t number) {
    return (here[game]!=number || times[game]<Downloads) && (book.number[game]!=number || book.count[game]<Installs);
}
static void download(bool game,uint32_t number,unsigned n=1) {
    if(here[game]!=number) { here[game]=number; times[game]=0; }
    times[game]+=n;
}
static void installing(bool game,uint32_t number) {
    download(game,number,Downloads);             // once a run
    if(book.number[game]!=number) { book.number[game]=number; book.count[game]=0; }
    ++book.count[game];
    writeExact("tried.bin",(const Byte*)&book,sizeof book);
}
// Number `is` is on the card and runs: tries up to it count no more, should the card get an older one again.
static void done(bool game,uint32_t is) {
    if(!book.number[game] || book.number[game]>is) return;
    book.number[game]=book.count[game]=0;
    writeExact("tried.bin",(const Byte*)&book,sizeof book);
}
static void forget() {
    memset(here,0,sizeof here); memset(times,0,sizeof times);
    if(!book.number[0] && !book.number[1]) return;
    memset(&book,0,sizeof book); book.magic=Magic;
    remove("tried.bin");
}
}
