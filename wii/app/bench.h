#pragma once
// A build for the staging server (build.sh BENCH, tools/wii/bench.py): while the home screen is up it looks for a newer
// app or plugin every few seconds, starts the game when the PC asks for it, and sends what the last start and the last
// matches left on the card. Never in a release.
#ifdef BENCH
namespace bench {
static u64 last=0;
static bool started=false;
static bool due() {
    if(ticks_to_millisecs(gettime()-last)<8000) return false;
    last=gettime();
    return true;
}
static bool first() { const bool was=started; started=true; last=gettime(); return !was; }
static void send(const char* name,const char* text) {
    char where[40];
    snprintf(where,sizeof where,"/bench/%s",name);
    signin::call("POST",where,nullptr,text);
}
// The app's folder as this start found it: what lies there, the numbers in it and the space the card says it has.
static void folder(char* text,unsigned size) {
    struct statvfs v{};
    const int space=statvfs("sd:/",&v);
    Byte is[4]={};
    const bool marked=readExact("installed.bin",is,4);
    unsigned at=snprintf(text,size,"build %u, folder current %d, installed.bin %d %u\nspace %d: %u free of %u units of %u\n",
        Build,folderCurrent(),marked,unsigned(wire::load(is)),space,unsigned(v.f_bavail),unsigned(v.f_blocks),unsigned(v.f_frsize));
    if(DIR* d=opendir(".")) {
        while(const dirent* e=readdir(d)) {
            struct stat st{};
            errno=0;
            const int rc=stat(e->d_name,&st);
            if(at+100<size) at+=snprintf(text+at,size-at,"%.40s %d %d %o %u %u\n",e->d_name,rc,rc?errno:0,unsigned(st.st_mode),unsigned(st.st_size),unsigned(st.st_mtime));
        }
        closedir(d);
    }
}
// In the update check's thread (updates.h), which has the connection to itself.
static void report() {
    static int rounds=0;
    static char text[1800];
    // Why an update is not on the card, when it is a new reason.
    static const char* told=nullptr;
    if(updateIssue && updateIssue!=told) { told=updateIssue; send("update.txt",updateIssue); }
    if(rounds>1) return;
    snprintf(text,sizeof text,"%s",trace::text);
    send("start.txt",text);                      // twice: the second time with the first check's own times
    if(rounds++) return;
    folder(text,sizeof text);
    send("card.txt",text);
    static char file[16*1024];
    static const char* const files[][2]={{"sd:/Project+/pf/plugins/bo-net.txt","bo-net.txt"},{"logs/game-1.txt","game.txt"}};   // report.h, keep
    for(auto& name:files) {
        FILE* f=fopen(name[0],"rb");
        if(!f) continue;
        file[fread(file,1,sizeof file-1,f)]=0;
        fclose(f);
        send(name[1],file);
    }
}
static void starting() { send("starting","{}"); }
static const bool hooked=(updates::after=report,true);
}
#endif
