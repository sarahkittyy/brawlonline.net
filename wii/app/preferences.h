#pragma once
#include "wii/prefs.h"
// Options > Preferences: what the PC's launcher has in Settings and a player of a Wii would look for, in one list.
// The game reads them at its main menu, from Project+'s plugin folder (game-code source/wii/prefs.cpp, replay.cpp).
// A file is written when the player leaves the row or the page, not for every step of a long choice.
namespace preferences {
enum Row { Pause,Results,Opponent,Character,Chat,Names,Ping,Replays,Potato,Shake,Flash,Lag,RowCount };
enum : int { Shown=7 };
struct State { wii::Prefs game; bool lag,replays,ping; };
static State now,saved;
static int row=0,top=0;
static char message[80];

// Project+'s characters in the order of their names, by gmCharacterKind.
struct Fighter { Byte kind; const char* name; };
static const Fighter fighters[]={{12,"Bowser"},{10,"Captain Falcon"},{30,"Charizard"},{28,"Diddy Kong"},{1,"Donkey Kong"},
    {21,"Falco"},{7,"Fox"},{22,"Ganondorf"},{16,"Ice Climbers"},{37,"Ike"},{34,"Ivysaur"},{39,"Jigglypuff"},{35,"King Dedede"},
    {6,"Kirby"},{0x35,"Knuckles"},{2,"Link"},{36,"Lucario"},{27,"Lucas"},{9,"Luigi"},{0,"Mario"},{19,"Marth"},{24,"Meta Knight"},
    {0x33,"Mewtwo"},{20,"Mr. Game & Watch"},{11,"Ness"},{26,"Olimar"},{13,"Peach"},{8,"Pikachu"},{25,"Pit"},{38,"R.O.B."},
    {0x32,"Roy"},{3,"Samus"},{15,"Sheik"},{42,"Snake"},{43,"Sonic"},{32,"Squirtle"},{40,"Toon Link"},{23,"Wario"},{41,"Wolf"},
    {5,"Yoshi"},{14,"Zelda"},{4,"Zero Suit Samus"}};
enum : int { Fighters=sizeof fighters/sizeof *fighters };

static const char* path(const char* name) {
    static char at[64];
    snprintf(at,sizeof at,"%s:/Project+/pf/plugins/%s",report::drive(),name);
    return at;
}
static bool offered() { return access(path(""),F_OK)==0; }
// Every time the drives were looked at (main.cpp findMedia).
static void load() {
    now.game=wii::Prefs{};
    if(FILE* f=fopen(path("bo-prefs.bin"),"rb")) {        // an older app's is shorter: 0, the default, for the rest
        wii::Prefs read{};
        const size_t n=fread(&read,1,sizeof read,f);
        fclose(f);
        if(n>=4 && read.magic==wii::Prefs::Magic) now.game=read;
    }
    now.game.magic=wii::Prefs::Magic;
    if(now.game.cpu>10) now.game.cpu=0;
    now.replays=access(path("bo-noreplay.bin"),F_OK)!=0;
    now.ping=access(path("bo-noping.bin"),F_OK)!=0;
    now.lag=ui::lessLag;
    saved=now;
}
static bool flag(const char* name,bool off) { return off?writeExact(path(name),(const Byte*)"OFF1",4):!remove(path(name)); }
static void save() {
    bool ok=true;
    if(memcmp(&now.game,&saved.game,sizeof now.game)) ok&=writeExact(path("bo-prefs.bin"),(const Byte*)&now.game,sizeof now.game);
    if(now.replays!=saved.replays) ok&=flag("bo-noreplay.bin",!now.replays);
    if(now.ping!=saved.ping) ok&=flag("bo-noping.bin",!now.ping);
    if(now.lag!=saved.lag) {
        ok&=writeExact("lag.bin",(const Byte*)(now.lag?"ON 1":"OFF1"),4);
        ui::lessLag=now.lag;
    }
    if(!ok) { snprintf(message,sizeof message,"Could not save. Check the SD card."); ui::lessLag=saved.lag; now=saved; }
    saved=now;
}

// The rows that say something here: a game on USB can't write, and a Sandbag is no character.
static bool has(int r) {
    if(r==Character) return now.game.cpu!=0;
    if(r==Replays || r==Lag) return !packOnUsb;
    return r>=0 && r<RowCount;
}
static int fighter() {                                     // 0 random, 1 the player's own, then the list
    const int kind=now.game.cpuKind;
    for(int i=0;i<Fighters;++i) if(kind==wii::Prefs::FirstCpu+fighters[i].kind) return i+2;
    return kind==wii::Prefs::OwnCpu;
}
static const char* value(int r) {
    static char level[16];
    const wii::Prefs& g=now.game;
    switch(r) {
    case Pause: return g.hold?"Hold":"Press";
    case Results: return g.results?"On":"Off";
    case Opponent:
        if(!g.cpu) return "Sandbag";
        if(g.cpu==1) return "Standing CPU";
        snprintf(level,sizeof level,"Level %d CPU",g.cpu-1);
        return level;
    case Character: { const int at=fighter(); return !at?"Random":at==1?"Same as yours":fighters[at-2].name; }
    case Chat: return g.noChat?"Off":"On";
    case Names: return g.blind?"Hidden":"Shown";
    case Ping: return now.ping?"On":"Off";
    case Replays: return now.replays?"On":"Off";
    case Potato: return g.potato?"On":"Off";
    case Shake: return g.noShake?"Off":"On";
    case Flash: return g.redFlash?"On":"Off";
    default: return now.lag?"On":"Off";
    }
}
static const char* const titles[]={"Pause Behavior","Results Screen","Waiting Room","CPU Character","Chat","Ranked Opponent's Name",
    "Show Ping","Save Replays","Potato Mode","Screen Shake","Red Flash on Missed L-Cancel","Less Input Lag"};
static const char* const hints[]={"Hold: START pauses after almost a second, not at once.",
    "Brawl's results after an online match.","Who you fight while Unranked or Ranked looks for an opponent.",
    "The CPU in the waiting room.","Messages and quick chat, yours and the other players'.","Hidden: you see ???? instead of who you play.",
    "At the top left during an online match.","Online games go to Brawl Online Replays on the SD card.",
    "Disables shadows and backgrounds.","The camera's shaking on strong hits.","Your fighter flashes red when you miss one.",
    "Turn it off if the picture misbehaves."};
static_assert(sizeof titles/sizeof *titles==RowCount && sizeof hints/sizeof *hints==RowCount,"one of each per row");
static void change(int by) {
    wii::Prefs& g=now.game;
    switch(row) {
    case Pause: g.hold=!g.hold; break;
    case Results: g.results=!g.results; break;
    case Opponent: g.cpu=Byte((g.cpu+11+by)%11); break;
    case Character: {
        const int at=(fighter()+Fighters+2+by)%(Fighters+2);
        g.cpuKind=Byte(at<2?at:wii::Prefs::FirstCpu+fighters[at-2].kind);
        break;
    }
    case Chat: g.noChat=!g.noChat; break;
    case Names: g.blind=!g.blind; break;
    case Ping: now.ping=!now.ping; break;
    case Replays: now.replays=!now.replays; break;
    case Potato: g.potato=!g.potato; break;
    case Shake: g.noShake=!g.noShake; break;
    case Flash: g.redFlash=!g.redFlash; break;
    default: now.lag=!now.lag; break;
    }
}
static void page() {
    int list[RowCount],n=0,at=0;
    for(int r=0;r<RowCount;++r) if(has(r)) { if(r==row) at=n; list[n++]=r; }
    if(at<top) top=at;
    if(at>=top+Shown) top=at-Shown+1;
    if(top>n-Shown) top=n>Shown?n-Shown:0;
    ui::centre(95,"Preferences",248,true);
    for(int i=0;i<Shown && top+i<n;++i) {
        const int r=list[top+i],y=132+i*34;
        const bool focus=r==row;
        ui::rounded(58,y,510,30,focus?ui::Mint:ui::Panel);
        ui::line(78,y+5,titles[r],focus?252:214,false,368);
        if(focus) { ui::line(376,y+5,"<",252); ui::line(548,y+5,">",252); }
        const char* const v=value(r);
        const int w=ui::widthOf(v,false);
        ui::line(w<150?464-w/2:389,y+5,v,focus?252:190,false,540);
    }
    if(n>Shown) {                                          // where in the list this is
        const int track=Shown*34-4,thumb=track*Shown/n;
        ui::rounded(576,132,8,track,ui::Panel);
        ui::rounded(576,132+(track-thumb)*top/(n-Shown),8,thumb,ui::Mint+20);
    }
    ui::centre(378,message[0]?message:hints[row],message[0]?246:222);
    ui::centre(405,"Used the next time you press Play.",186);
}
static void run() {
    row=top=0; message[0]=0;
    unsigned quiet=12,lastW=WPAD_ButtonsHeld(0),lastP=PAD_ButtonsHeld(0),held=0;
    for(bool redraw=true;;) {
        if(redraw) {
            ui::pageFn=page;
            ui::controls="Up/Down  Move    Left/Right  Change    B  Back";
            ui::draw("",true);
            ui::pageFn=nullptr;
            ui::controls=nullptr;
            redraw=false;
        }
        ui::refreshBadge();
        VIDEO_WaitVSync();
        WPAD_ScanPads(); PAD_ScanPads();
        // As the sign-in: a press that opened the page is not also one on it.
        const unsigned wh=WPAD_ButtonsHeld(0),ph=PAD_ButtonsHeld(0),w=wh&~lastW,p=ph&~lastP;
        lastW=wh; lastP=ph;
        if(quiet) { --quiet; continue; }
        if((w&(WPAD_BUTTON_B|WPAD_BUTTON_HOME)) || (p&(PAD_BUTTON_B|PAD_BUTTON_START))) {
            save();
            if(message[0]) snprintf(ui::report,sizeof ui::report,"%s",message);      // said on Options
            return;
        }
        const bool up=(w&WPAD_BUTTON_UP) || (p&PAD_BUTTON_UP),down=(w&WPAD_BUTTON_DOWN) || (p&PAD_BUTTON_DOWN);
        const bool leftHeld=(wh&WPAD_BUTTON_LEFT) || (ph&PAD_BUTTON_LEFT),rightHeld=(wh&WPAD_BUTTON_RIGHT) || (ph&PAD_BUTTON_RIGHT);
        const bool left=(w&WPAD_BUTTON_LEFT) || (p&PAD_BUTTON_LEFT),right=(w&WPAD_BUTTON_RIGHT) || (p&PAD_BUTTON_RIGHT);
        const bool next=(w&WPAD_BUTTON_A) || (p&PAD_BUTTON_A);
        held=leftHeld!=rightHeld && !left && !right?held+1:0;
        const bool again=held>=24 && held%5==4 && row==Character;      // held on the long list: it runs
        if(up!=down) {
            message[0]=0;
            save();
            do row=(row+(down?1:RowCount-1))%RowCount; while(!has(row));
            redraw=true;
        } else if(next || (left!=right) || again) {
            message[0]=0;
            change(next || rightHeld?1:-1);
            redraw=true;
        }
    }
}
}
// For a problem report's card.txt.
static const char* report::options() {
    using preferences::saved;
    static char line[160];
    unsigned n=snprintf(line,sizeof line,"less lag %d, replays %d, ping %d, preferences",saved.lag,saved.replays,saved.ping);
    const Byte* const p=&saved.game.hold;
    for(unsigned i=0;i<16 && n<sizeof line-5;++i) n+=snprintf(line+n,sizeof line-n," %u",p[i]);
    return line;
}
