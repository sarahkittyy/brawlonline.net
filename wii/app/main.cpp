#include <gccore.h>
#include <wiiuse/wpad.h>
#include <fat.h>
#include <sdcard/wiisd_io.h>
#include <network.h>
#include <ogc/lwp_watchdog.h>
#include <stdio.h>
#include <unistd.h>
#include <fcntl.h>
#include <malloc.h>
#include <sys/statvfs.h>
#include "gc_pads.h"
#include "media.h"
#include "load_method.h"
#include "wire.h"

using wire::Byte;
#ifndef CHECK_BUILD
#define CHECK_BUILD 10
#endif
#define BO_STR2(x) #x
#define BO_STR(x) BO_STR2(x)
static constexpr unsigned Build=CHECK_BUILD;
static const char* root="sd:/apps/brawl-wii-check";
alignas(32) static Byte reply[wire::Max+52];
static bool writeExact(const char* path,const Byte* data,unsigned n);
#include "trace.h"
#ifdef BENCH
namespace bench { static volatile bool wanted=false; }   // the PC asked for the game (bench.h)
#endif
#include "connection.h"
#include "ui.h"
#include "opening.h"
#include "wii/player.h"
// Every public build carries this tag with its number. A folder boot.dol without it, or with
// another number, is not the build that is running (a hand-copied lab build, or this app sent
// over Wi-Fi with Wiiload): Start then reinstalls the current signed release into the folder.
__attribute__((used)) static const char buildTag[]="BOWII-BUILD-TAG:" BO_STR(CHECK_BUILD) ";";
static bool folderCurrent() {
    FILE *f=fopen("boot.dol","rb");
    if(!f) return true;   // no folder copy: nothing to repair
    static char chunk[65536+32];
    const size_t prefix=16;   // "BOWII-BUILD-TAG:"
    size_t keep=0;
    bool found=false,same=false;
    for(;;) {
        size_t got=fread(chunk+keep,1,sizeof chunk-keep-1,f);
        if(!got) break;
        size_t len=keep+got;
        for(size_t i=0;i+prefix<=len && !found;++i)
            if(!memcmp(chunk+i,buildTag,prefix)) {
                found=true;
                same=i+sizeof buildTag-1<=len && !memcmp(chunk+i,buildTag,sizeof buildTag-1);
                if(!same && i+sizeof buildTag-1>len) {   // tag split across reads: compare the rest
                    char rest[32]={};
                    size_t have=len-i;
                    memcpy(rest,chunk+i,have);
                    fread(rest+have,1,sizeof buildTag-1-have,f);
                    same=!memcmp(rest,buildTag,sizeof buildTag-1);
                }
            }
        if(found) break;
        keep=len<31?len:31;
        memmove(chunk,chunk+len-keep,keep);
    }
    fclose(f);
    return found && same;
}
static bool readExact(const char* path,Byte* out,unsigned n) {
    FILE* f=fopen(path,"rb");
    if(!f) return false;
    bool ok=fread(out,1,n,f)==n && fgetc(f)==EOF && !ferror(f);
    fclose(f);
    return ok;
}
static bool writeExact(const char* path,const Byte* data,unsigned n) {
    FILE* f=fopen(path,"wb");
    if(!f) return false;
    bool ok=fwrite(data,1,n,f)==n && !fflush(f) && fsync(fileno(f))==0;
    return fclose(f)==0 && ok;
}
static const char *spaceIssue(unsigned bytes,unsigned files);
#include "homebrew.h"
#include "install.h"
#include "channel.h"
#include "usb_ios.h"
static const char *updateIssue=nullptr;          // why the app's update is not on the card; never a reason not to play
// The package in `reply` as the card's boot.dol.
static bool apply(unsigned n,const Byte* key,unsigned floor=Build) {
    updateIssue="App verification failed.";
    if(!wire::signedBuild(reply,n,floor) || !wire::valid(key,reply,n+20)) return false;
    const unsigned offered=wire::load(reply+4);
    ui::installScreen();
    updateIssue=install::app(reply+84,n-64,offered,[&](const char* path) {
        return readExact(path,reply+84,n-64) && wire::valid(key,reply,n+20) && wire::signedBuild(reply,n,floor);
    },[](unsigned bytes) { return spaceIssue(bytes,2); });
    if(updateIssue) return false;
    ui::homebrewWarning=!homebrew::sync(offered);   // the next start tries it again
    return true;
}
static bool usbAsSd=false;
#include "sources.h"
#include "usb_drive.h"
#include "usb_apps.h"
#include "game.h"
#include "usb_only.h"
#include "sd_launch.h"
#include "chat_key.h"
#include "menus.h"
static const char* menuIssue;
#include "entropy.h"
#include "direct.h"
#include "updates.h"
#include "signin.h"
#include "bench.h"
static const char *spaceIssue(unsigned bytes,unsigned files) {
    struct statvfs v{};
    if(statvfs("sd:/",&v)!=0) return "Cannot read SD space";
    uint64_t unit=v.f_frsize?v.f_frsize:v.f_bsize;
    if(!unit) return "Unknown SD block size";
    // Allow one allocation unit per entry plus two for directory growth.
    if((uint64_t)v.f_bavail<(bytes+unit-1)/unit+files+2) return "Not enough SD space";
    return nullptr;
}
static bool syncPart(int fd) { return fsync(fd)==0; }
#include "guard.h"
// Around the update check's waits for the network: B ends them, and the rest of the check with them.
struct Skippable {
    static inline bool pressed=false;
    static bool ask() {
        ui::refreshBadge();
        WPAD_ScanPads(); PAD_ScanPads();
        if((WPAD_ButtonsDown(0)&(WPAD_BUTTON_B|WPAD_CLASSIC_BUTTON_B)) || (PAD_ButtonsDown(0)&PAD_BUTTON_B)) pressed=true;
        return pressed;
    }
    Skippable() { pressed=false; online::skip=ask; ui::waiting="B   Skip"; }
    ~Skippable() { online::skip=nullptr; ui::waiting=nullptr; }
};
static bool pullUpdate(bool game,unsigned v,const char* action) {
    Skippable skippable;
    ui::draw(action);
    if(direct::pull(game,v)) return true;
    if(Skippable::pressed) tried::download(game,direct::newest[game],tried::Downloads);   // not again by itself in this run
    return false;
}
static void linkError(bool plugin) {
    if(Skippable::pressed) { snprintf(ui::pc,sizeof ui::pc,"Update check skipped."); return; }
    int code=direct::stage;
    const char *hint=code==1?"Check Wii network":code==2?"Check DNS or network":
        code==3?"Check Wi-Fi and clock":code==4 || (code>=100 && code<200)?"Check time and TLS":
        code==7?"Retry download":"Server error. Retry";
    const char* what=plugin?"Plugin offline":"Link unavailable";
    if(code==1) snprintf(ui::pc,sizeof ui::pc,"%s 1 (%d). %s",what,online::why,hint);   // libogc's reason
    else snprintf(ui::pc,sizeof ui::pc,"%s %d. %s",what,code,hint);
}
// Normally ask for anything newer than this build. If the folder holds another build (see
// folderCurrent), ask from one below so the current signed release is sent and reinstalled.
static unsigned appFloor() {
    if(Build<2) return Build;
    known::Entry e;
    if(!known::key("boot.dol",Build,e)) return folderCurrent()?Build:Build-1;
    if(!known::find(e)) {
        memset(e.value,0,sizeof e.value);
        e.value[0]=folderCurrent();
        known::keep(e);
    }
    return e.value[0]?Build:Build-1;
}
static bool cloudCheck() {
    const unsigned floor=appFloor();
    if(!pullUpdate(false,floor,"Checking signed Wii updates...")) {
        linkError(false);
        ui::note(true,Skippable::pressed?"Installed files kept.":"Update check failed. Installed files kept.");
        return false;
    }
    ui::note(false,"Checking Brawl Online for Wii and plugin...");
    unsigned n=wire::load(reply+16);
    if(n) {
        tried::installing(false,wire::load(reply+4));
        ui::restart=apply(n,channel,floor);
        trace::mark(updateIssue?updateIssue:"app updated");
        if(ui::restart) {
            ui::note(false,"Brawl Online for Wii updated. Reopen it once.");
            ui::note(true,"Reopen Brawl Online for Wii to finish.");
            return true;
        }
        ui::note(false,updateIssue);             // the plugin's update doesn't need the app's
    } else snprintf(ui::pc,sizeof ui::pc,"Brawl Online for Wii %u: no newer app.",Build);
    if(!compatible()) {ui::note(true,"Check your Project+ Wii 3.2.1 files.");return true;}
    if(menuIssue) return true;
    unsigned v=gameVersion();
    if(v==~0u) {ui::note(true,"Custom plugin found. Files kept."); return true;}
    if(!pullUpdate(true,v,"Checking signed game updates...")) {
        linkError(true); return false;
    }
    n=wire::load(reply+16);
    unsigned offered=wire::load(reply+4);
    if(n) {
        tried::installing(true,offered);
        const bool ok=installGame(n,v);
        trace::mark(ok?"plugin updated":"plugin update failed");
        if(ok && !updateIssue) snprintf(ui::pc,sizeof ui::pc,"Game %u update received.",offered);
        else if(!ok) ui::note(false,"Plugin update failed. Check SD.");
    } else if(updateIssue) {}
    else if(v && offered==v) snprintf(ui::pc,sizeof ui::pc,"Brawl Online for Wii %u + Game %u current.",Build,v);
    else ui::note(false,offered>v?"Plugin update failed. Check SD.":"No matching plugin update offered.");
    return true;
}
// Only query drive cover state. No spin-up, reset, IOS reload or title reads.
static const char *discPresence() {
    alignas(32) static const char device[]="/dev/di";
    alignas(32) unsigned int in[8]={},out[8]={};
    int fd=IOS_Open(device,2);
    if(fd<0) return "?";
    int rc=IOS_Ioctl(fd,0x88,in,sizeof in,out,sizeof out);
    IOS_Close(fd);
    if(rc!=1) return "?";
    return (out[0]&2)?"in":"-";
}
#include "play_check.h"
#include "start.h"
static playcheck::Result play;
static bool offerSd=false,offerUsb=false;
static const char* sdHint=nullptr;
// A USB-only setup (no SD card) serves its USB drive as "sd:" so every Wii Check path works.

// When USB takes "sd:" while a card is inserted, the card stays readable as "card:".
static bool cardMoved=false;
static media::Scan usbInfo;
static sources::Pair chosen;
static media::Scan sdInfo;
static char sdAbout[480]="",usbAbout[480]="";       // what the search for Brawl found, for a problem report
static bool activeVerified,usingActive;
static bool packOnUsb=false;                     // the chosen Project+: the game can't write there, nor have the lag codes
static unsigned haveApp=Build,haveGame=~0u;      // what the update check has to beat; ~0: no plugin of ours to replace
static char modeLine[64];
#include "console_info.h"
#include "report.h"
#include "preferences.h"
static const char *checkSelection(bool usb) {
    const char *mount=start::mountFor(usb,usbAsSd,cardMoved);
    if(!mount || !start::plan.loader[0]) return start::plan.issue;
    if(!same(start::plan.loader,usb?start::usbLoaderSha:sdlaunch::loaderHash))
        return !usb?"SD needs the SD Project+ loader.":usbonly::issue?usbonly::issue:start::noUsbSetup;
    if(usingActive) {
        if(activeVerified) return nullptr;
        if(menuIssue) {
            static char reason[96];
            snprintf(reason,sizeof reason,"Project+ is missing or not v3.2.1 (%s).",menuIssue);
            return reason;
        }
        return "Check Project+ files on the app drive.";
    }
    static const Byte sdCode[]={189,62,207,243,31,110,68,233,77,25,29,216,214,228,234,140,21,115,98,52,240,56,135,43,96,189,247,200,29,191,229,37};
    char path[192],proof[96];
    auto file=[&](const char *suffix) {
        snprintf(path,sizeof path,"%s:%s",mount,suffix);
        return path;
    };
    if(exists(file("/Project+/NETPLAY.GCT")) || exists(file("/Project+/pf/plugins/bo-test.bin")))
        return "Conflicting Project+ files on selected drive.";
    if(usb ? !knownUsbGct(start::plan.gct) : !same(start::plan.gct,sdCode)) return "Wrong GCT for selected Project+ drive.";
    for(unsigned i=0;i<coreMenuCount;i++)
        if(!same(file(menuAssets[i].path+3),menuAssets[i].digest)) return "Check menus on selected Project+ drive.";
    snprintf(proof,sizeof proof,"%s:/apps/brawl-wii-check/game.bwg",mount);
    unsigned version=receipt(proof,file(live+3));
    if(!version) return "Verify the plugin on the Project+ drive.";
    snprintf(ui::game,sizeof ui::game,"Plugin %u verified on %s.",version,usb?"USB":"SD");
    return nullptr;
}
// Project+ on the drive this app is on, a USB drive: made ready to start from there (usb_only.h), unless Options > Sources
// says SD, or says nothing and there is Project+ on an SD card too.
static bool setUpUsb() {
    const auto pack=sources::current().pack;
    return usbonly::setUp(pack==sources::USB ||
        (pack==sources::Auto && !(cardMoved && exists("card:/Project+/pf/system/common2.pac"))));
}
static bool bundled() { return exists("sd:/apps/brawl-wii-check/loader.dol"); }
static const char *usbAppsHint() {
    const char *mount=start::mountFor(true,usbAsSd,cardMoved);
    char path[80];
    snprintf(path,sizeof path,"%s:/apps/project+/boot.dol",mount);
    if(start::isFile(path) && start::readablePlayFile(path)) return "USB apps: Project+ boot.dol found";
    snprintf(path,sizeof path,"%s:/apps/brawl-wii-check/boot.dol",mount);
    if(start::isFile(path) && start::readablePlayFile(path)) return "USB apps: Brawl Online (integrated)";
    return nullptr;
}
// The account on the verified Project+ drive (from the launcher or a sign-in on this Wii: the same file).
static void readAccount(const char* drive) {
    ui::linked[0]=0;
    signin::drive=drive;
    signin::linked=false;
    signin::who[0]=0;
    if(!drive) return;
    char file[96];
    snprintf(file,sizeof file,"%s:/Project+/pf/plugins/bo-player.bin",drive);
    wii::PlayerProfile user{};
    if(readExact(file,(Byte*)&user,sizeof user) && user.valid()) {
        snprintf(ui::linked,sizeof ui::linked,"Linked %s   /   Signing in when game starts",user.code);
        snprintf(signin::who,sizeof signin::who,"%s   %s",user.name,user.code);
        signin::linked=true;
        chatkey::ensure(drive,user);
    }
    user.clear();
}
#include "plugins.h"
static const char* iosHint=nullptr;      // Brawl is on USB or SD, and this Wii has nothing to start it from there with
static void findMedia() {
    ui::draw("Checking SD, USB and disc...");
    chosen=sources::current();
    snprintf(modeLine,sizeof modeLine,"Brawl %s   /   P+ %s",sources::name(chosen.image),sources::name(chosen.pack));
    ui::savedMethod=modeLine;
    sdHint=nullptr;
    media::sdState=media::None;
    sdInfo=media::Scan{};
    usbInfo=media::Scan{};
    sdInfo.unavailable=usbAsSd && !cardMoved;
    auto card=sdInfo.unavailable?media::Missing:media::find(cardMoved?"card:/":"sd:/",sdInfo);
    ui::draw("Reading USB headers and part sizes...");
    if(!usbAsSd) usbdrive::check();
    auto readDrive=[] {
        const auto found=media::find(usbAsSd?"sd:/":"usb:/",usbInfo);
        if(!usbAsSd && usbInfo.unavailable && usbdrive::mounted()) usbInfo.noAnswer("usb:/");
        return found;
    };
    auto drive=readDrive();
    if(!usbAsSd && usbInfo.lost[0] && !usbInfo.copies && usbdrive::anew()) drive=readDrive();
    if(!usbAsSd && usbdrive::games.there) drive=media::fromTable(usbdrive::games,usbInfo);
    ui::usbAutoMiss=false;
    ui::sdInfo=sdInfo.summary(card);
    ui::usbInfo=usbInfo.summary(drive);
    const char *noDrive=usbAsSd?nullptr:usbdrive::issue();
    if(noDrive) ui::usbInfo=noDrive;
    sdInfo.about(sdAbout,sizeof sdAbout,card);
    usbInfo.about(usbAbout,sizeof usbAbout,drive);
    const char *disc=discPresence();
    snprintf(ui::sources,sizeof ui::sources,"SD %s    USB %s    Disc %s",
             media::label(card),media::label(drive),disc);
    auto game=sources::pick(chosen.image,usbInfo.copies,sdInfo.copies);
    // Auto takes the disc when this Wii can't start the image it found (usb_ios.h).
    if(chosen.image==sources::Auto && game!=sources::Disc && !strcmp(disc,"in") && usbios::missing()) game=sources::Disc;
    auto &scan=game==sources::SD?sdInfo:usbInfo;
    bool ok=scan.copies==1 && scan.sizesOk==1 && !scan.unavailable;
    // Auto with nothing found stays Auto: nobody picked the disc, and a USB drive would do as well.
    auto how=game==sources::SD?start::SdImage:game==sources::USB?start::Usb:
        chosen.image==sources::Auto && !ok?start::Auto:start::Disc;
    bool usb=chosen.pack==sources::Auto?usbAsSd:chosen.pack==sources::USB;
    const bool fallback=chosen.pack==sources::Auto && !activeVerified && start::mountFor(!usb,usbAsSd,cardMoved);
    const char *problem=start::selectPack(usb,fallback,[&](bool candidate) {
        usingActive=candidate==usbAsSd;
        start::resolve(usbAsSd,cardMoved,ok,!strcmp(disc,"in") ||
            (chosen.image==sources::Disc && !strcmp(disc,"?")),how,candidate);
        return checkSelection(candidate);
    });
    usingActive=usb==usbAsSd;
    packOnUsb=usb;
    ui::verified=!problem && start::plan.loader[0];
    const char *packDrive=ui::verified?start::mountFor(usb,usbAsSd,cardMoved):nullptr;
    if(packDrive) {
        char plugin[64],otherPlugin[256];
        snprintf(plugin,sizeof plugin,"%s%s",packDrive,live+2);
        plugins::findable(plugin);
        if(!plugins::clear(packDrive,otherPlugin,sizeof otherPlugin)) {
            static char reason[128];
            snprintf(reason,sizeof reason,"Delete %.60s from Project+/pf/plugins.",otherPlugin);
            problem=reason;
        }
    }
    readAccount(packDrive);
    preferences::load();
    if(problem) {
        start::plan.issue=problem;
    } else if(game!=sources::Disc && scan.copies>1) start::plan.issue="Multiple copies on selected Brawl drive.";
    else if(game!=sources::Disc && ok && !scan.table && !media::layout(scan.selected,scan.selectedWbfs))
        start::plan.issue=media::rename(scan.selected,scan.selectedWbfs,game==sources::SD);
    // A drive that could not be opened: why, before what the search says (bug #1269).
    if(noDrive && start::plan.issue && (start::plan.issue==start::badUsb ||
        (usbdrive::seen && start::plan.issue==start::noBrawl))) start::plan.issue=noDrive;
    if(!scan.copies) {
        if(start::plan.issue==start::badSd) start::plan.issue=sdInfo.none(true);
        if(start::plan.issue==start::badUsb || ((usbInfo.beside || usbInfo.lost[0]) && start::plan.issue==start::noBrawl)) start::plan.issue=usbInfo.none(false);
    }
    iosHint=game!=sources::Disc && !start::plan.issue && usbios::missing()?game==sources::USB?usbios::hint:usbios::hintSd:nullptr;
    if(start::plan.issue==start::noPack) ui::game[0]=0;   // which of its files are missing says nothing more
    play=usingActive && !usbAsSd && !bundled()?playcheck::inspect():playcheck::Result{};
    ui::boot=usb?"Project+ on USB":"Project+ on SD";
    ui::loader=ui::verified?"Loader and plugin verified":"Check Project+ installation";
    ui::guardHint=usbAppsHint();
    ui::autoInfo=start::plan.issue?start::plan.issue:"Options > Sources changes either drive.";
    if(start::plan.issue) snprintf(ui::startInfo,sizeof ui::startInfo,"%s",start::plan.issue);
    else snprintf(ui::startInfo,sizeof ui::startInfo,"Brawl on %s   /   P+ on %s",sources::name(game),usb?"USB (experimental)":"SD");
}
// Everything the home screen shows: the files on the card, the drives, the account. `first`: the start, behind the
// opening and without the server; updates.h asks that once the home screen is there. Else the update check is part of it.
static void inspect(bool sd,bool first) {
    updateIssue=nullptr;
    haveGame=~0u;
    ui::nav={};
    ui::boot="Game files";
    ui::loader="";
    ui::savedMethod="Load Method: Unknown";
    ui::context=ui::controls=nullptr;
    ui::report[0]=0;
    ui::allowDetails=ui::details=false;
    ui::refresh=ui::usbAutoMiss=ui::verified=false;
    ui::pc[0]=ui::game[0]=ui::sources[0]=0;
    ui::guardHint=sdHint=menuIssue=nullptr;
    play={};
    start::plan=start::Plan{};
    snprintf(ui::startInfo,sizeof ui::startInfo,"Not checked");
    offerSd=offerUsb=false;
    media::sdState=media::None;
    if(sd) {
        ui::draw("Checking HUD, training and menu files...");
        if(!bundled() && !usbAsSd && first && guard::recover())
            ui::guardHint="Original launcher restored. Recheck with - / L.";
        else if(!bundled() && guard::absent(guard::app))
            ui::guardHint=usbAsSd?"Check USB apps/project+/boot.dol.":"Check SD apps/project+/boot.dol.";
#ifndef BO_MEDIA_LAB
        if(setUpUsb()) {
            restoreUsbGct();
            ui::note(true,"Project+ on USB is set up.");
        } else if(first && usbonly::leave()) ui::note(true,"Project+ set back to SD.");
        else if(first && upgradeUsbGct()) ui::note(true,"USB driver updated.");
        else if(first && restoreUsbGct()) ui::note(true,"Project+ codes restored.");
#endif
        menuIssue=checkMenus();
        trace::mark("menu files");
#ifndef START_TEST
        if(!first) cloudCheck();
#endif
#if defined(START_TEST) && !defined(BO_PREVIEW)
        // Lab build: "relaunch.test" on the card stands in for a finished self-update.
        if(first && exists("relaunch.test") && !remove("relaunch.test")) {ui::restart=true;}
#endif
        // v30: after a verified self-update, restart into the new build at once (same
        // app_booter path as Start) instead of asking the player to exit and reopen.
        if(ui::restart) {
            trace::save();
            ui::draw("Updated. Restarting Brawl Online for Wii...");
            start::boot("sd:/apps/brawl-wii-check/boot.dol");   // the app's own drive is "sd:" here
            // Only returns if boot.dol could not be read. This app goes on: the game starts from it as before.
            ui::restart=false;
        }
        if(updateIssue) snprintf(ui::report,sizeof ui::report,"Update failed: %s",updateIssue);
    } else {
        ui::note(false,"Check apps/brawl-wii-check on USB or SD.");
        ui::note(true,"Offline only.");
    }
    // A network status string is not evidence of a working installation.
    // Recheck the signed receipt against the live SD file after all transfers.
    if(sd && !ui::restart && menuIssue) {
        snprintf(ui::game,sizeof ui::game,"Project+ is missing or not v3.2.1 (%s).",menuIssue);
    } else if(sd && !ui::restart && compatible()) {
        unsigned installed=haveGame=gameVersion();
        if(installed && installed!=~0u) {
            ui::verified=true;
            tried::done(true,installed);
            snprintf(ui::game,sizeof ui::game,"Plugin %u verified on %s.",installed,usbAsSd?"USB":"SD");
        } else if(!installed) {
            ui::note(true,"Plugin missing. Check internet and retry.");
        } else ui::note(true,"Plugin unverified. Files kept.");
    }
    trace::mark("Project+ and plugin");
    activeVerified=ui::verified;
    usingActive=true;
    ui::choosing=false;
    if(sd && !ui::restart) findMedia();
    if(sd) {
        haveApp=appFloor();
        if(haveApp==Build) tried::done(false,Build);
        known::save();
    }
    trace::mark("drives and account");
}
// After updates.h read the feed: whether something in it is newer. Else says so in Game info.
static bool newer() {
    if(!updates::ok) { linkError(false); return false; }
    const bool app=direct::newest[0]>haveApp,game=haveGame!=~0u && direct::newest[1]>haveGame;
    if((app && tried::allowed(false,direct::newest[0])) || (game && tried::allowed(true,direct::newest[1]))) return true;
    if(app || game) {
        snprintf(ui::pc,sizeof ui::pc,"Update failed. Options > Updates tries again.");
        return false;
    }
    if(haveGame && haveGame!=~0u && direct::newest[1]==haveGame)
        snprintf(ui::pc,sizeof ui::pc,"Brawl Online for Wii %u + Game %u current.",Build,haveGame);
    else snprintf(ui::pc,sizeof ui::pc,"Brawl Online for Wii %u: no newer app.",Build);
    return false;
}
// The home screen and all that is behind it. True: look at everything again, with the server.
static bool checkScreen(bool sd,bool first) {
    if(!first) inspect(sd,false);
    bool confirmPlay=false,playFinished=false;
    bool attemptedWrite=false;
    bool launcherMissing=ui::sources[0] && !bundled() && guard::absent(guard::app);
    if(play.issue) ui::guardHint=play.issue;
    else if(!ui::guardHint && ui::verified && same(guard::app,guard::fixed)) ui::guardHint="Restore original launcher in Game info.";
    const bool canReport=sd && !ui::restart;
    bool focusSignIn=true;
    auto finish=[&](){
#ifdef BO_PREVIEW
        if(ui::verified)
            snprintf(ui::game,sizeof ui::game,"Wii Preview 2 / %s / private game plugin",
                     !strcmp(start::plan.codes,"-codespath=usb:/Project+")?"USB":"SD");
#endif
        ui::context=nullptr;
        ui::controls="HOME / START   Exit";
        ui::allowDetails=ui::sources[0] && !attemptedWrite;
        ui::refresh=sd && !ui::restart && !attemptedWrite;
        bool canStart=ui::verified && !start::plan.issue && !attemptedWrite &&
                      !(usbAsSd && play.issue);
#ifdef START_TEST
        if(FILE* f=fopen("start-test.txt","a")) {
            fprintf(f,"finish verified=%d issue=%s update=%s written=%d restart=%d info=%s game=%s pc=%s src=%s\n",
                ui::verified,start::plan.issue?start::plan.issue:"-",updateIssue?updateIssue:"-",attemptedWrite,
                ui::restart,ui::startInfo,ui::game,ui::pc,ui::sources);
            fprintf(f,"  loader %s",start::plan.loader);
            for(unsigned i=0;const char *arg=start::argument(start::plan,i);++i) fprintf(f," | %s",arg);
            fprintf(f,"\n");
            fprintf(f,"  ahbprot %08x\n",start::ahbValue());
            fprintf(f,"  usb %s | guard %s\n",ui::usbInfo,ui::guardHint?ui::guardHint:"-");
            fclose(f);
        }
#endif
        ui::nav.enabled[ui::Play]=canStart;
        ui::nav.enabled[ui::More]=true;
        ui::nav.enabled[ui::Sources]=ui::allowDetails;
        ui::nav.enabled[ui::Summary]=ui::allowDetails;
        ui::nav.enabled[ui::SdTest]=offerSd && !play.issue && ui::verified;
        ui::nav.enabled[ui::UsbTest]=offerUsb && !play.issue && ui::verified;
        ui::nav.enabled[ui::Exit]=true;
        ui::nav.enabled[ui::SignIn]=canReport && signin::drive && !signin::linked && !ui::restart && !attemptedWrite;
        ui::nav.enabled[ui::Account]=canReport && signin::drive && !ui::restart && !attemptedWrite;
        ui::nav.enabled[ui::Retry]=ui::refresh;
        ui::nav.enabled[ui::Report]=ui::nav.enabled[ui::Bug]=canReport;
        ui::nav.enabled[ui::LessLag]=canReport && !packOnUsb;
        ui::nav.enabled[ui::Preferences]=canReport && preferences::offered();
        ui::nav.enabled[ui::Channel]=canReport && wiichannel::offered;
        ui::nav.visible=!attemptedWrite && !ui::restart && canReport;
        // Not signed in: the home screen opens on Sign in (owner 2026-12-20), once per screen.
        if(focusSignIn && ui::nav.visible && ui::nav.enabled[ui::SignIn] && !ui::nav.advanced) ui::nav.focus=ui::SignIn;
        focusSignIn=false;
        if(ui::nav.visible && !ui::nav.selectable(ui::nav.focus)) ui::nav.move(1);
        ui::draw(ui::restart?"Exit and open Brawl Online for Wii again.":
            playFinished?"Reopen Brawl Online for Wii before Play.":
            (play.issue || start::plan.issue==start::noPack) && play.action==playcheck::None?start::noPack:
            play.issue && ui::allowDetails?"Check Project+ before Play. Open Game info.":
            ui::verified && sdHint && !offerSd?sdHint:
            launcherMissing && usingActive && !start::plan.loader[0]?"Check Project+ in Game info.":
            play.action==playcheck::RestoreOriginal && ui::allowDetails?"Open Game info to review the launcher backup.":
            ui::allowDetails && start::plan.issue?start::plan.issue:
            ui::verified && iosHint?iosHint:
            ui::verified?"Press A on Play to start.":
            !sd?"Check USB or SD and reopen Brawl Online for Wii.":
            "Check the messages above before Play.",true);
        ui::nav.visible=false;
    };
    finish();
    if(first) {
        trace::mark("home screen");
#ifndef START_TEST
        // Once a run: what could not be installed is not tried again by itself.
        if(canReport) { snprintf(ui::pc,sizeof ui::pc,"Checking signed Wii updates..."); updates::begin(); }
#endif
        if(sd && !updates::running()) trace::save();
    }
    // The feed was read, or could not be. True: there is something to install.
    auto checked=[&]() {
        updates::join();
        Skippable::pressed=false;
        if(online::linkAt) trace::mark("link up",online::linkAt);
        if(online::upAt) trace::mark("network up",online::upAt);
        if(online::foundAt) trace::mark("server found",online::foundAt);
#ifdef BENCH
        if(!bench::first()) return direct::fresh=newer();     // it asks again and again: the times are of the first one
#endif
        trace::mark(updates::ok?"update check":"update check failed");
        trace::save();
        direct::fresh=newer();
        return direct::fresh;
    };
    // Before Play: an old plugin may not get a match, so a check that is nearly there gets a moment.
    auto settle=[&]() {
        if(!updates::running()) return false;
        bool skip=false;
        {
            Skippable skippable;
            if(!updates::over && online::state!=online::Offline) ui::draw("Checking signed Wii updates...");
            for(const u64 from=gettime();!updates::over && !skip;) {
                skip=Skippable::ask() || online::state==online::Offline || ticks_to_millisecs(gettime()-from)>5000;
                VIDEO_WaitVSync();
            }
        }
        if(!updates::over) {
            if(updates::cancel()) {
                snprintf(ui::pc,sizeof ui::pc,"Update check skipped.");
                trace::mark("update check skipped");
                trace::save();
                return false;
            }
        }
        return checked();
    };
    // Sign-in on this Wii (signin.h): from the home screen or Options > Account.
    auto signInNow=[&](signin::Screen how) {
        ui::nav.visible=false;
        const bool interrupted=updates::cancel();
        if(signin::run(how)) {
            readAccount(signin::drive);
            ui::nav.advanced=false;
            ui::nav.focus=ui::nav.home();
        }
        if(interrupted) updates::begin();
        finish();
    };
    bool confirmUsb=false;
    auto preview=chosen;
    auto showSources=[&](const char *hint) {
        ui::imageChoice=sources::name(preview.image);
        ui::packChoice=sources::name(preview.pack);
        ui::draw(hint,true);
    };
    static usbapps::List apps;
    bool browsing=false;
    const char *priorHint=nullptr;
    for(;;) {
        ui::refreshBadge();
        WPAD_ScanPads(); PAD_ScanPads();
        unsigned w=WPAD_ButtonsDown(0),p=PAD_ButtonsDown(0);
        if((w&WPAD_BUTTON_HOME) || (p&PAD_BUTTON_START)) break;
        if(playFinished) { VIDEO_WaitVSync(); continue; }
        const bool home=canReport && !attemptedWrite && !ui::choosing && !ui::details && !confirmUsb && !confirmPlay &&
            !ui::nav.advanced;
        if(home && updates::running() && updates::over) {
            if(checked()) return true;
            finish();
        }
        if(home && !usbAsSd && !updates::running() && usbdrive::changed()) { findMedia(); finish(); }
#ifdef BENCH
        if(home && !updates::running() && bench::due()) updates::begin();
        if(home && !updates::running() && bench::wanted && ui::nav.enabled[ui::Play]) {
            bench::wanted=false;
            bench::starting();
            ui::nav.focus=ui::Play;
            w=WPAD_BUTTON_A;
        }
#endif
        // A simultaneous cancel must never confirm a write or change a setting.
        bool cancel=(w&WPAD_BUTTON_B) || (p&PAD_BUTTON_B);
        if(cancel) {w=WPAD_BUTTON_B;p=0;}
        if(ui::choosing) {
            bool left=(w&WPAD_BUTTON_LEFT)||(p&PAD_BUTTON_LEFT);
            bool right=(w&WPAD_BUTTON_RIGHT)||(p&PAD_BUTTON_RIGHT);
            if(cancel) {
                ui::choosing=false;
                finish();
            } else if((w&(WPAD_BUTTON_UP|WPAD_BUTTON_DOWN))||(p&(PAD_BUTTON_UP|PAD_BUTTON_DOWN))) {
                ui::sourceRow^=1;
                showSources("Select each drive independently.");
            } else if(left!=right) {
                auto &v=ui::sourceRow?preview.pack:preview.image;
                v=sources::turn(v,right,ui::sourceRow!=0);
                showSources("A to save, B to cancel.");
            } else if((w&WPAD_BUTTON_A)||(p&PAD_BUTTON_A)) {
                if(!sources::save(preview)) showSources("Save failed. B to cancel.");
                else {
                    ui::choosing=false;
#ifndef BO_MEDIA_LAB
                    if(setUpUsb()) {
                        restoreUsbGct();
                        const unsigned version=compatible()?gameVersion():0;
                        activeVerified=!menuIssue && version && version!=~0u;
                    }
#endif
                    findMedia();
                    if(ui::verified && !start::plan.issue) { ui::nav.advanced=false; ui::nav.focus=ui::Play; }
                    finish();
                }
            }
            VIDEO_WaitVSync();
            continue;
        }
        if(confirmUsb) {
            if(cancel) {
                confirmUsb=false;
                finish();
            } else if((w&WPAD_BUTTON_A)||(p&PAD_BUTTON_A)) {
                confirmUsb=false;
                attemptedWrite=true;
                offerSd=offerUsb=false;
                ui::draw("Adding USB Play. Keep SD inserted.");
                sdHint=sdlaunch::install(true)?"Homebrew Channel > Brawl USB Play":
                    "Setup failed. Original kept. Check SD.";
                finish();
            }
            VIDEO_WaitVSync();
            continue;
        }
        // Navigate only on the results screen. No row selection confirms a write.
        if(!confirmPlay && !attemptedWrite &&
           !ui::details && canReport) {
            bool up=(w&WPAD_BUTTON_UP)||(p&PAD_BUTTON_UP);
            bool down=(w&WPAD_BUTTON_DOWN)||(p&PAD_BUTTON_DOWN);
            bool accept=(w&WPAD_BUTTON_A)||(p&PAD_BUTTON_A);
            const int home=ui::nav.advanced?ui::nav.focus:ui::nav.home();
            if(cancel || up || down) {
                if(cancel) ui::nav.back();
                else if(up!=down) ui::nav.move(up?-1:1);
                finish();
                VIDEO_WaitVSync();
                continue;
            }
            if(accept) {
                if(ui::nav.focus==ui::More) {
                    ui::nav.openOptions();
                    finish();
                    VIDEO_WaitVSync();
                    continue;
                }
                if(ui::nav.focus==ui::SignIn || (ui::nav.focus==ui::Account && !signin::linked)) {
                    signInNow(signin::Choose);
                    VIDEO_WaitVSync();
                    continue;
                }
                if(ui::nav.focus==ui::Account) {
                    ui::nav.visible=false;
                    if(signin::confirmSignOut()) {
                        readAccount(signin::drive);
                        ui::nav.advanced=false;
                        ui::nav.focus=ui::nav.enabled[ui::SignIn]?ui::SignIn:ui::nav.home();
                        focusSignIn=true;
                    }
                    finish();
                    VIDEO_WaitVSync();
                    continue;
                }
                if(ui::nav.focus==ui::Sources) {
                    preview=chosen;
                    ui::choosing=true;
                    ui::sourceRow=0;
                    showSources("Select each drive independently.");
                    VIDEO_WaitVSync();
                    continue;
                }
                if(ui::nav.focus==ui::Play) {
                    if(settle()) return true;
                    ui::nav.visible=false;
                    ui::context=ui::controls=nullptr;
                    ui::report[0]=0;
                    ui::draw("Starting Brawl Online...");
                    // Recheck only the selected image, never rescan the whole drive on A.
                    if(start::plan.game[0]!='-' && !(start::plan.imageSD?sdInfo.stillReadable():usbInfo.table?usbdrive::stillThere():usbInfo.stillReadable()))
                        start::plan.issue="Brawl image unreadable. Reconnect and retry.";
                    else {
#ifdef START_TEST
                        if(FILE *log=fopen("start-test.txt","a")) {
                            fprintf(log,"Play requested: %s, %s, imageSD=%d\n",start::plan.where,start::plan.game,start::plan.imageSD);
                            fclose(log);
                        }
#endif
                        start::boot();
                    }
                    // No transfer or write took place. Leave the normal retry action enabled.
                    if(!start::plan.issue) start::plan.issue="Start failed. Check the Project+ loader.dol.";
                    snprintf(ui::startInfo,sizeof ui::startInfo,"%s",start::plan.issue);
                    finish();
                    VIDEO_WaitVSync();
                    continue;
                }
                if(ui::nav.focus==ui::UsbTest) {
                    confirmUsb=true;
                    ui::context="Add Brawl USB Play to Homebrew?";
                    ui::controls="A   Add app       B   Cancel       HOME / START   Exit";
                    ui::report[0]=0;
                    ui::draw("Separate USB test. Keeps Project+ intact.",true);
                    VIDEO_WaitVSync();
                    continue;
                }
                if(ui::nav.focus==ui::LessLag) {       // not in Preferences: it is for offline play too
                    const bool ok=writeExact("lag.bin",(const Byte*)(ui::lessLag?"OFF1":"ON 1"),4);
                    if(ok) ui::lessLag=!ui::lessLag;
                    snprintf(ui::report,sizeof ui::report,"%s",ok?"Saved. Used the next time you press Play.":"Could not save. Check the SD card.");
                    finish();
                    VIDEO_WaitVSync();
                    continue;
                }
                if(ui::nav.focus==ui::Preferences) {
                    ui::nav.visible=false;
                    ui::report[0]=0;
                    preferences::run();
                    finish();
                    VIDEO_WaitVSync();
                    continue;
                }
                if(ui::nav.focus==ui::Report || ui::nav.focus==ui::Bug) {
                    ui::nav.visible=false;
                    const bool interrupted=updates::cancel();
                    report::run();
                    if(!report::crashed) ui::report[0]=0;
                    if(interrupted) updates::begin();
                    finish();
                    VIDEO_WaitVSync();
                    continue;
                }
                if(ui::nav.focus==ui::Channel) {
                    ui::nav.visible=false;
                    if(wiichannel::confirm()) {
                        const bool interrupted=updates::cancel();
                        ui::draw("Restarting Brawl Online for Wii...");
                        start::boot("sd:/apps/brawl-wii-check/boot.dol",wiichannel::Ask);
                        // Only returns if boot.dol could not be read.
                        snprintf(ui::report,sizeof ui::report,"Could not restart. Check the SD card.");
                        if(interrupted) updates::begin();
                    }
                    finish();
                    VIDEO_WaitVSync();
                    continue;
                }
                if(ui::nav.focus==ui::Exit) return false;
                static const unsigned keys[]={WPAD_BUTTON_1,WPAD_BUTTON_MINUS,WPAD_BUTTON_A};
                static_assert(ui::SdTest-ui::Summary==2 && ui::UsbTest==ui::SdTest+1,"option shortcuts");
                if(ui::nav.focus<ui::Summary || ui::nav.focus>=ui::UsbTest) continue;
                w=keys[ui::nav.focus-ui::Summary]; p=0;
            }
            // Keep the highlighted row and A in sync when an unused key is pressed.
            if(cancel || accept ||
               (ui::allowDetails && ((w&WPAD_BUTTON_1)||(p&PAD_BUTTON_X))))
                ui::nav.focus=home;
        }
        if(confirmPlay) {
            if(cancel) {
                confirmPlay=false;
                finish();
            } else if((w&WPAD_BUTTON_A)||(p&PAD_BUTTON_A)) {
                confirmPlay=false;
                attemptedWrite=true;
                offerSd=false;
                ui::draw("Restoring files. Keep power on.");
                bool ok=playcheck::restore(play.action);
                ui::guardHint=ok?"File restored and verified. Skip Update.":"Restore failed. Check SD before Play.";
                ui::report[0]=0;
                playFinished=true;
                finish();
            }
            VIDEO_WaitVSync();
            continue;
        }
        if(ui::details) {
            bool up=(w&WPAD_BUTTON_UP)||(p&PAD_BUTTON_UP);
            bool down=(w&WPAD_BUTTON_DOWN)||(p&PAD_BUTTON_DOWN);
            if((w&(WPAD_BUTTON_B|WPAD_BUTTON_1)) || (p&(PAD_BUTTON_B|PAD_BUTTON_X))) {
                ui::guardHint=priorHint;
                ui::details=false;
                finish();
            } else if(up!=down) {
                if(!browsing) apps.scan(usbAsSd?"sd:/apps":"usb:/apps");
                ui::guardHint=apps.show(browsing?(down?1:-1):0);
                browsing=true;
                ui::draw("USB Homebrew   /   Up or Down to browse",true);
            } else if(!browsing && play.action!=playcheck::None && ((w&WPAD_BUTTON_A)||(p&PAD_BUTTON_A))) {
                confirmPlay=true;
                ui::allowDetails=false;
                ui::details=false;
                ui::controls="B   Cancel      HOME / START   Exit";
                bool loader=play.action==playcheck::RestoreLoader;
                ui::context=loader?"Copy verified loader from Brawl SD Test?":"Save current launcher and restore original?";
                snprintf(ui::report,sizeof ui::report,"%s",loader?"Original copy stays in SD Test.":"Skip Project+ Update after restore.");
                ui::draw(loader?"A: Restore missing loader.dol":"A: Back up and restore original boot.dol",true);
            }
            VIDEO_WaitVSync();
            continue;
        }
        if(ui::allowDetails &&
           ((w&WPAD_BUTTON_1)||(p&PAD_BUTTON_X))) {
            ui::refresh=false;
            browsing=false;
            priorHint=ui::guardHint;
            ui::details=true;
            ui::draw(play.action==playcheck::RestoreLoader?"A: Review loader restore":
                play.action==playcheck::RestoreOriginal?"A: Review original launcher restore":
                play.issue?start::noPack:ui::autoInfo,true);
            VIDEO_WaitVSync();
            continue;
        }
        if(ui::refresh &&
           ((w&WPAD_BUTTON_MINUS) || (p&PAD_TRIGGER_L))) {
            updates::cancel();
            known::forget();   // asked for by hand: read every file, and try every update
            tried::forget();
            return true;
        }
        if(!play.issue && offerSd && ui::verified && ((w&WPAD_BUTTON_A)||(p&PAD_BUTTON_A))) {
            offerSd=false;
            attemptedWrite=true;
            ui::draw("Adding a separate SD test app...");
            sdHint=sdlaunch::install()?"Homebrew Channel > Brawl SD Test":"Could not add test. Original kept.";
            finish();
        }
        VIDEO_WaitVSync();
    }
    return false;
}
// The start's work, in a thread behind the opening: the drives, the controllers, then every check of the first screen.
struct Startup {
    int argc=0;
    char **argv=nullptr;
    bool addChannel=false;
    bool mounted=false,sd=false;
    volatile bool over=false;
    void drives();
    void run();
    static void *entry(void *self) { ((Startup*)self)->run(); return nullptr; }
};
void Startup::drives() {
    mounted=fatInitDefault();
    trace::mark("drives mounted");
    // Use the drive that holds the Wii Check folder. A readable SD without
    // the folder (an empty card left in for saves) must not hide the USB copy.
    struct statvfs v;
    struct stat st;
    bool onSd=mounted && stat(root,&st)==0 && S_ISDIR(st.st_mode) && start::isFile("sd:/apps/brawl-wii-check/boot.dol");
    bool onUsb=mounted && stat("usb:/apps/brawl-wii-check",&st)==0 && S_ISDIR(st.st_mode);
    bool noSd=mounted && statvfs("sd:/",&v)!=0 && statvfs("usb:/",&v)==0;
    const bool usbLaunch=onUsb && argc>0 && argv && bootchoice::usbOrigin(argv[0])
        && start::isFile("usb:/apps/brawl-wii-check/boot.dol");
    if(usbLaunch || (!onSd && (onUsb || noSd))) {
        fatUnmount("usb:");
        if(!noSd) { fatUnmount("sd:"); cardMoved=fatMountSimple("card",&__io_wiisd); }
        usbAsSd=fatMountSimple("sd",&__io_usbstorage);
        if(!usbAsSd) {
            if(cardMoved) { fatUnmount("card:"); cardMoved=false; }
            if(!noSd) fatMountSimple("sd",&__io_wiisd);
            fatMountSimple("usb",&__io_usbstorage);
        }
    }
    sd=mounted && chdir(root)==0;
}
void Startup::run() {
    drives();
    // Before the Wii Remote and, in a start for it, the network (channel.h).
    if(sd) { wiichannel::run(addChannel); wiichannel::look(); }
    if(addChannel) online::begin(direct::host);
    WPAD_Init();
    bo_gca_start();   // GameCube controllers on a Wii U adapter (after the drives and the Wii Remote: libogc has USB up)
    trace::mark("controllers");
    if(sd) {
        known::load();
        tried::load();
        // Older releases only replaced boot.dol. Repair their Homebrew listing
        // on first launch without waiting for another download.
        Byte installed[4];
        bool current=homebrew::missing("installed.bin") ||
            (readExact("installed.bin",installed,4) && wire::load(installed)<=Build);
#ifndef BO_MEDIA_LAB
        ui::homebrewWarning=!current || !homebrew::sync(Build);
#else
        (void)current;
#endif
        ui::themed=readExact("theme.bin",(Byte*)ui::custom,sizeof ui::custom);
        if(ui::themed) for(auto& g:ui::custom) if(g[0]<1 || g[0]>25) ui::themed=false;
        // On unless the card says off: each of the two downloads brings this file (tools/wii/release.py).
        Byte lag[4];
        ui::lessLag=!readExact("lag.bin",lag,4) || memcmp(lag,"OFF1",4);
        entropy::start();
        report::keep();
        trace::mark("settings");
    }
    inspect(sd,true);
    if(report::crashed && !ui::report[0]) snprintf(ui::report,sizeof ui::report,"The game crashed last time. Please use Report a problem.");
    if(wiichannel::said[0]) snprintf(ui::report,sizeof ui::report,"%s",wiichannel::said);
    over=true;
}
int main(int argc,char **argv) {
    trace::began=gettime();
    // First of all: on Wi-Fi a console takes seconds to get an address, and nothing here waits for it.
    const bool addChannel=argc>1 && argv && argv[1] && !strcmp(argv[1],wiichannel::Ask);
    if(!addChannel) online::begin(direct::host);
    VIDEO_Init();
    GXRModeObj* mode=VIDEO_GetPreferredMode(nullptr);
    void* fb=SYS_AllocateFramebuffer(mode);
    if(!fb) return 1;
    ui::target=static_cast<unsigned int*>(fb);
    ui::stride=mode->fbWidth;
    ui::height=mode->xfbHeight;
    if(mode->fbWidth==640 && mode->xfbHeight && mode->xfbHeight<=576) {
        opening::render(ui::target,mode->xfbHeight,0);
        DCFlushRange(fb,640*mode->xfbHeight*2);
    } else ui::draw("Starting Brawl Online for Wii...");
    VIDEO_Configure(mode); VIDEO_SetNextFramebuffer(MEM_K0_TO_K1(fb)); VIDEO_SetBlack(false);
    VIDEO_Flush(); VIDEO_WaitVSync();
    if(mode->viTVMode&VI_NON_INTERLACE) VIDEO_WaitVSync();
    PAD_Init();
    static Startup startup;
    startup.argc=argc; startup.argv=argv; startup.addChannel=addChannel;
    lwp_t worker=LWP_THREAD_NULL;
    ui::muted=true;
    // (Without the opening in a start for the channel: it says what it does.)
    if(!addChannel && LWP_CreateThread(&worker,Startup::entry,&startup,nullptr,128*1024,60)>=0) {
        // Drawing the opening takes all the time it can get, so it only gets what the work and the network leave.
        LWP_SetThreadPriority(LWP_GetSelf(),30);
        opening::play(mode,fb,[]{ return bool(startup.over); });
        LWP_SetThreadPriority(LWP_GetSelf(),64);
        ui::muted=false;
        LWP_JoinThread(worker,nullptr);
    } else {
        ui::muted=false;
        startup.run();
    }
    const bool sd=startup.sd;
    bool first=true;
    while(checkScreen(sd,first)) first=false;
    updates::cancel();
    online::end();
    bo_gca_stop();
    // Release both volumes scanned by fatInitDefault before returning to Homebrew.
    if(startup.mounted) {
        chdir("sd:/");
        fatUnmount("usb:");
        fatUnmount("sd:");
    }
    WPAD_Shutdown();
    VIDEO_SetBlack(true);
    VIDEO_Flush();
    VIDEO_WaitVSync();
    return 0;
}
