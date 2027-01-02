#pragma once
// Report a problem, on the home screen and in Options: what the player says and the console's logs, to the same
// place as the launcher's bug reports (accounts' bug_reports.rs): POST /v1/bug-reports with the text, then PUT .../logs
// with a zip. Sent with the account's play key when this Wii is signed in; the key itself is in no file of the zip.
#include "report_zip.h"
namespace report {
static const char* const kinds[]={"The game crashed or froze","Lag or a dropped connection","Can't connect or find a match",
                                  "Controllers","Picture or sound","Something else"};
enum : int { KindCount=sizeof kinds/sizeof *kinds, Sessions=4, LogMax=64*1024, ReplayMax=1024*1024 };
static const char gameLog[]="Project+/pf/plugins/bo-log.txt";   // the game's (game-code, wii/game_log.cpp)
static bool crashed=false;                       // the game's last run ended in a crash
static const char* drive() { return signin::drive?signin::drive:"sd"; }
static const char* options();                    // preferences.h
static char lastPlay[400]="";                    // what Play gave the loader last time, and whether the game came up

// After keep() has looked for the game's log. Each game writes one within seconds (not with Project+ on USB).
static void readPlay(bool came) {
    static const char old[]="played.txt";
    if(FILE* f=fopen(start::played,"rb")) {
        char args[300];
        const unsigned n=fread(args,1,sizeof args-1,f);
        fclose(f);
        args[n]=0;
        snprintf(lastPlay,sizeof lastPlay,"%s / %s",args,came?"the game came up":"no log from the game");
        remove(start::played);
        if(FILE* to=fopen(old,"wb")) { fputs(lastPlay,to); fclose(to); }
        if(came) remove("loader.txt");
        else if(args[0]=='1') { remove("loader.txt"); ::rename(start::loaderLog,"loader.txt"); }
    } else if(FILE* f=fopen(old,"rb")) {
        lastPlay[fread(lastPlay,1,sizeof lastPlay-1,f)]=0;
        fclose(f);
    }
    // Every second one of a row of failed starts: if it were the log itself that fails, the game still starts.
    start::log=!usbAsSd && lastPlay[0]=='0' && strstr(lastPlay,"no log from the game");
}

// The game's log is from its last run only, and the next one writes over it: kept as logs/game-1.txt, the ones before move up.
static void keep() {
    char from[80],a[32],b[32];
    snprintf(from,sizeof from,"sd:/%s",gameLog);
    FILE* f=fopen(from,"rb");
    readPlay(f!=nullptr);
    if(!f) return;
    static char text[16*1024];
    const unsigned n=fread(text,1,sizeof text-1,f);
    fclose(f);
    text[n]=0;
    crashed=strstr(text,"CRASH ")!=nullptr;
    mkdir("logs",0777);
    for(int i=Sessions;i>0;--i) {
        snprintf(b,sizeof b,"logs/game-%d.txt",i);
        if(i==Sessions) { remove(b); continue; }
        snprintf(a,sizeof a,"logs/game-%d.txt",i+1);
        rename(b,a);
    }
    rename(from,b);
}
static bool add(Zip& zip,const char* name,const char* path,unsigned most) {
    FILE* f=fopen(path,"rb");
    if(!f) return false;
    unsigned room;
    Byte* const to=zip.space(room);
    const unsigned n=fread(to,1,room<most?room:most,f);
    const bool whole=fgetc(f)==EOF && !ferror(f);
    fclose(f);
    return whole && n && zip.add(name,to,n);
}
// "2026-12-31 1403 Ranked G2 - ....brep": the newest has the last name.
static void addReplay(Zip& zip) {
    static char newest[300],path[340];
    newest[0]=0;
    snprintf(path,sizeof path,"%s:/Brawl Online Replays",drive());
    DIR* d=opendir(path);
    if(!d) return;
    while(const dirent* e=readdir(d)) {
        const unsigned n=strlen(e->d_name);
        if(n>5 && n<sizeof newest && !strcasecmp(e->d_name+n-5,".brep") && strcmp(e->d_name,newest)>0) strcpy(newest,e->d_name);
    }
    closedir(d);
    if(!newest[0]) return;
    snprintf(path,sizeof path,"%s:/Brawl Online Replays/%s",drive(),newest);
    add(zip,"last-game.brep",path,ReplayMax);
}
static void console(char* out,unsigned n) {
    // The Wii U's Wii has a register a Wii has not; it can only be read with the hardware's access.
    const bool u=start::ahbValue()==~0u && *(volatile uint32_t*)0xcd8005a0>>16==0xcafe;
    snprintf(out,n,"%s (IOS %ld v%ld)",u?"Wii U":"Wii",long(IOS_GetVersion()),long(IOS_GetRevision()));
}
// What the app knows of this card, as its screens say it, and what lies in the game's plugin folder.
static void addCard(Zip& zip) {
    unsigned room;
    char* const to=(char*)zip.space(room);
    if(room<20000) return;
    unsigned n=0;
    auto say=[&](const char* what,const char* value) { if(n<18000) n+=snprintf(to+n,600,"%s: %.500s\r\n",what,value?value:"-"); };
    char line[400];
    console(line,sizeof line); say("console",line);
    consoleinfo::system(line,sizeof line); say("system",line);
    consoleinfo::picture(line,sizeof line); say("picture",line);
    consoleinfo::controllers(line,sizeof line); say("controllers",line);
    snprintf(line,sizeof line,"app %u, game %u, signed in: %s",Build,haveGame==~0u?0:haveGame,signin::linked?"yes":"no"); say("Brawl Online",line);
    if(!usbAsSd) { usbdrive::about(line,sizeof line); say("USB drive",line); }
    consoleinfo::ports(line,sizeof line); say("USB ports",line);
    consoleinfo::ioses(say);
    say("Brawl on SD",sdAbout); say("Brawl on USB",usbAbout);
    say("drives",ui::sources); say("sources",modeLine); say("Project+",start::plan.issue?start::plan.issue:ui::startInfo); say("loader",start::plan.loader);
    say("last Play",lastPlay[0]?lastPlay:"none");
    say("game files",ui::game); say("updates",ui::pc);
    say("options",options());
    snprintf(line,sizeof line,"state %d, start %d, link up at %u ms",online::state,online::why,online::linkAt); say("network",line);
    struct statvfs v{};
    if(!statvfs("sd:/",&v)) {
        snprintf(line,sizeof line,"%u MB free of %u, %lu bytes a cluster",unsigned((uint64_t)v.f_bavail*v.f_bsize>>20),
                 unsigned((uint64_t)v.f_blocks*v.f_bsize>>20),(unsigned long)v.f_bsize);
        say("card",line);
    }
    char folder[64];
    snprintf(folder,sizeof folder,"%s:/Project+/pf/plugins",drive());
    if(DIR* d=opendir(folder)) {
        while(const dirent* e=readdir(d)) {
            if(e->d_name[0]=='.') continue;
            char path[340]; struct stat st;
            snprintf(path,sizeof path,"%s/%s",folder,e->d_name);
            snprintf(line,sizeof line,"%.80s %ld",e->d_name,stat(path,&st)?-1L:long(st.st_size)); say("plugin file",line);
        }
        closedir(d);
    }
    zip.add("card.txt",(const Byte*)to,n);
}
static unsigned gather() {
    Zip zip(reply,sizeof reply);
    addCard(zip);
    char path[80],name[32];
    snprintf(path,sizeof path,"%s:/%s",drive(),gameLog);
    add(zip,"game.txt",path,LogMax);             // a run since this app's start, or Project+ on another drive
    for(int i=1;i<=Sessions;++i) { snprintf(path,sizeof path,"logs/game-%d.txt",i); snprintf(name,sizeof name,"game-%d.txt",i); add(zip,name,path,LogMax); }
    snprintf(path,sizeof path,"%s:/Project+/pf/plugins/bo-net.txt",drive());
    add(zip,"bo-net.txt",path,LogMax);
    add(zip,"start.txt","start.txt",LogMax);
    add(zip,"loader.txt","loader.txt",LogMax);   // Project+'s loader, after a start that failed
    snprintf(path,sizeof path,"%s:/Project+/launcher/loader.cfg",drive());
    add(zip,"loader.cfg",path,LogMax);
    add(zip,"channel.txt","channel.txt",LogMax);
    addReplay(zip);
    return zip.finish();
}

// The newest log of the game: of a run since this app's start, else the last one kept.
static bool lastLog(char* out,unsigned cap) {
    static char text[LogMax/4];
    char path[80];
    snprintf(path,sizeof path,"%s:/%s",drive(),gameLog);
    FILE* f=fopen(path,"rb");
    if(!f) f=fopen("logs/game-1.txt","rb");
    if(!f) return false;
    text[fread(text,1,sizeof text-1,f)]=0;
    fclose(f);
    return excerpt(text,out,cap);
}

static char message[128];
static long number=0;                            // the report's, as the server answered
// True: the server has the report. `message`: what there is to say about it.
static bool send(int kind,const char* text) {
    static char body[5000],said[1300],log[1100],logged[1800],token[100];
    static wii::PlayerProfile user;
    char where[64],path[96];
    message[0]=0; number=0;
    // The text was typed on our own keyboard: it always fits.
    if(!signin::jsonEscape(text,said,sizeof said)) said[0]=0;
    // A crash's own lines go with the text: the zip is a second connection, and a Wii whose network just failed may not get it.
    if(kind || !lastLog(log,sizeof log) || !signin::jsonEscape(log,logged,sizeof logged)) logged[0]=0;
    console(where,sizeof where);
    int n=snprintf(body,sizeof body,"{\"description\":\"%s%s%s%s%s\",\"launcherVersion\":\"Wii app %u, game %u\",\"platform\":\"%s\"",
                   kinds[kind],*said?": ":"",said,*logged?"\\n\\nFrom the game's log:\\n":"",logged,Build,haveGame==~0u?0:haveGame,where);
    snprintf(path,sizeof path,"%s:/Project+/pf/plugins/bo-player.bin",drive());
    if(readExact(path,(Byte*)&user,sizeof user) && user.valid()) {
        char key[520];
        if(signin::jsonEscape(user.key,key,sizeof key)) n+=snprintf(body+n,sizeof body-n,",\"uid\":\"%s\",\"playKey\":\"%s\"",user.uid,key);
        signin::wipe(key,sizeof key);
    }
    user.clear();
    snprintf(body+n,sizeof body-n,"}");
    const int status=signin::call("POST","/v1/bug-reports",nullptr,body);
    signin::wipe(body,sizeof body);
    if(!status) { signin::networkText(message,sizeof message); return false; }
    const char* const id=strstr(signin::answer,"\"id\":");
    if(status!=201 || !id || !signin::jsonString(signin::answer,signin::answerLength,"uploadToken",token,sizeof token)) {
        signin::errorText(status,signin::answer,signin::answerLength,message,sizeof message);
        return false;
    }
    number=strtol(id+5,nullptr,10);
    snprintf(path,sizeof path,"/v1/bug-reports/%ld/logs",number);
    const signin::Upload zip={reply,gather(),token};
    // Without an answer the server still waits for them (an hour): again, unless the player has had enough (B).
    int put=0;
    for(unsigned i=0;i<4 && !put && !Skippable::pressed;++i) {
        if(i) for(unsigned t=0;t<3000 && !Skippable::ask();t+=20) usleep(20*1000);
        if(!Skippable::pressed) put=signin::call("PUT",path,nullptr,nullptr,&zip);
    }
    if(put==204) crashed=false;
    else snprintf(message,sizeof message,"The logs could not be sent, only your message.");
    signin::wipe(token,sizeof token);
    return true;
}

// ---- the screens
enum Screen { Pick, Write, Sending, Sent, Failed };
static Screen screen;
static int kind;
static char text[401];
static const char* const actions[signin::ActionCount]={"Shift","#+=","Space","Delete","Clear all","Send","Back"};
static void page() {
    ui::centre(screen==Write?92:98,"Report a problem",250,true);
    if(screen==Pick) {
        for(int i=0;i<KindCount;++i) {
            const bool focus=kind==i;
            ui::rounded(58,142+i*38,524,34,focus?ui::Mint:ui::Panel);
            ui::line(80,145+i*38,kinds[i],focus?252:214,false,530);
            if(focus) ui::line(544,145+i*38,">",252);
        }
        ui::centre(384,"Your logs and last replay are sent with it.",222);
    } else if(screen==Write) {
        // The last two lines of what was typed.
        ui::rounded(40,126,560,72,ui::Mint+20); ui::rounded(42,128,556,68,ui::Mint);
        const unsigned n=strlen(text),line=44,from=n/line?(n/line-1)*line:0;
        for(unsigned i=0;i<2;++i) {
            char part[line+2];
            if(from+i*line>n) break;
            snprintf(part,sizeof part,"%.*s",int(line),text+from+i*line);
            if(from+i*line+strlen(part)==n && strlen(part)<line) strcat(part,"_");
            ui::line(54,131+i*30,part,252,false,590);
        }
        if(!n) ui::line(54,161,"What happened? You can leave this empty.",205,false,590);
        signin::drawKeys();
    } else if(screen==Sending) ui::centre(220,"Sending...",246);
    else {
        char line[64];
        snprintf(line,sizeof line,screen==Sent?"Report #%ld sent. Thank you!":"Could not send the report.",number);
        ui::centre(190,line,250,true);
        ui::centre(250,message,screen==Sent?214:240);
    }
}
static void show() {
    ui::pageFn=page;
    ui::controls=screen==Pick?"Up / Down   Move       A   Select       B   Back":
        screen==Write?"A Type   B Delete   +/START Send   HOME Back":
        screen==Sending?"B   Cancel":screen==Sent?"A   Continue":"A   Try again       B   Back";
    ui::draw("",true);
    ui::pageFn=nullptr;
    ui::controls=nullptr;
}
static void run() {
    screen=Pick; kind=0; text[0]=0;
    unsigned quiet=12,lastW=WPAD_ButtonsHeld(0),lastP=PAD_ButtonsHeld(0);
    for(bool redraw=true;;) {
        if(redraw) { show(); redraw=false; }
        ui::refreshBadge();
        VIDEO_WaitVSync();
        WPAD_ScanPads(); PAD_ScanPads();
        // As the sign-in: a press that opened a screen is not also one on it.
        const unsigned wh=WPAD_ButtonsHeld(0),ph=PAD_ButtonsHeld(0),w=wh&~lastW,p=ph&~lastP;
        lastW=wh; lastP=ph;
        if(quiet) { --quiet; continue; }
        const bool a=(w&WPAD_BUTTON_A) || (p&PAD_BUTTON_A),b=(w&(WPAD_BUTTON_B|WPAD_BUTTON_HOME)) || (p&PAD_BUTTON_B);
        const Screen before=screen;
        if(screen==Pick) {
            const bool up=(w&WPAD_BUTTON_UP) || (p&PAD_BUTTON_UP),down=(w&WPAD_BUTTON_DOWN) || (p&PAD_BUTTON_DOWN);
            if(b || (p&PAD_BUTTON_START)) return;
            if(up!=down) { kind=(kind+(down?1:KindCount-1))%KindCount; redraw=true; }
            else if(a) { signin::openKeys(actions,text,sizeof text); screen=Write; }
        } else if(screen==Write) {
            switch(signin::keys(w,p)) {
                case signin::Moved: redraw=true; break;
                case signin::OtherField: text[0]=0; redraw=true; break;
                case signin::Submitted: case signin::Entered: screen=Sending; break;
                case signin::Left: screen=Pick; break;
                default: break;
            }
            if(w&WPAD_BUTTON_HOME) screen=Pick;
            if(screen!=Write) signin::closeKeys();
        } else if(screen==Sent) { if(a || b || (p&PAD_BUTTON_START)) return; }
        else if(screen==Failed) { if(b) return; if(a) screen=Sending; }
        if(screen==Sending) {
            show();
            Skippable skippable;
            screen=send(kind,text)?Sent:Failed;
            if(screen==Failed && Skippable::pressed) snprintf(message,sizeof message,"Cancelled.");
        }
        if(screen!=before) { redraw=true; quiet=12; }
    }
}
}
