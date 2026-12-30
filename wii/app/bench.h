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
// In the update check's thread (updates.h), which has the connection to itself.
static void report() {
    static int rounds=0;
    if(rounds>1) return;
    static char text[1200];
    snprintf(text,sizeof text,"%s",trace::text);
    send("start.txt",text);                      // twice: the second time with the first check's own times
    if(rounds++) return;
    // Each update leaves the app before it as a backup. The last one is enough.
    for(unsigned back=2;back<12;++back) { char old[24]; snprintf(old,sizeof old,"check-%u.bak",Build-back); remove(old); }
    FILE* f=fopen("sd:/Project+/pf/plugins/bo-net.txt","rb");
    if(!f) return;
    text[fread(text,1,sizeof text-1,f)]=0;
    fclose(f);
    send("bo-net.txt",text);
}
static void starting() { send("starting","{}"); }
static const bool hooked=(updates::after=report,true);
}
#endif
