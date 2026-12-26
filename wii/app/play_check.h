#pragma once
// Local evidence only. A matching hash does not test IOS, USB handoff or Play.
namespace playcheck {
enum Action { None, RestoreLoader, RestoreOriginal };
static constexpr char archived[]="guarded321.bak";
static constexpr char spare[]="sd:/apps/brawl-sd-test/boot.dol";
static constexpr char staging[]="loader321.tmp";
struct Result {
    Action action=None;
    const char *issue=nullptr;
    const char *boot="Not checked";
    const char *loader="Not checked";
    bool loaderOk=false;
};
static Result inspect() {
    Result r;
    bool original=matches(guard::app,guard::original);
    bool guarded=!original && matches(guard::app,guard::fixed);
    if(original) r.boot="boot.dol: original 3.2.1";
    else if(guarded) r.boot="boot.dol: Update protected";
    else r.issue=r.boot=guard::absent(guard::app)?"boot.dol missing":"boot.dol changed or unreadable";
    r.loaderOk=matches(sdlaunch::source,sdlaunch::loaderHash);
    if(r.loaderOk) r.loader="loader.dol matches 3.2.1";
    else {
        bool missing=guard::absent(sdlaunch::source);
        r.loader=missing?"loader.dol missing":"loader.dol changed or unreadable";
        if(!r.issue) {
            r.issue=r.loader;
            if(missing && matches(spare,sdlaunch::loaderHash) &&
               (guard::absent(staging) || matches(staging,sdlaunch::loaderHash)))
                r.action=RestoreLoader;
        }
    }
    if(guarded && r.loaderOk && matches(guard::backup,guard::original) &&
       guard::absent(archived)) r.action=RestoreOriginal;
    return r;
}
static bool copyLoader() {
    if(guard::absent(staging)) {
        struct stat st;
        if(stat(spare,&st) || st.st_size<=0 || st.st_size>8388608 ||
           spaceIssue(unsigned(st.st_size),2)) return false;
        FILE *in=fopen(spare,"rb");
        if(!in) return false;
        int fd=open(staging,O_CREAT|O_EXCL|O_WRONLY,0600);
        FILE *out=fd<0?nullptr:fdopen(fd,"wb");
        if(!out && fd>=0) close(fd);
        bool ok=out!=nullptr;
        while(ok) {
            auto n=fread(reply,1,sizeof reply,in);
            if(!n) {ok=feof(in) && !ferror(in);break;}
            ok=fwrite(reply,1,n,out)==n;
        }
        fclose(in);
        if(out) {
            ok=ok && !fflush(out) && syncPart(fd);
            if(fclose(out)) ok=false;
        }
        if(!ok) return false;
    }
    return matches(staging,sdlaunch::loaderHash) && guard::absent(sdlaunch::source) &&
        !rename(staging,sdlaunch::source) && matches(sdlaunch::source,sdlaunch::loaderHash);
}
static bool restore(Action expected) {
    if(expected==None || inspect().action!=expected) return false;
    if(expected==RestoreLoader) return copyLoader();
    // The existing startup recovery can finish an interrupted swap from stock321.dol.
    if(!guard::absent(archived) || rename(guard::app,archived)) return false;
    if(matches(archived,guard::fixed) && guard::recover()) return true;
    if(guard::absent(guard::app) && matches(archived,guard::fixed))
        rename(archived,guard::app);
    return false;
}
}
