#include "wii/stage_session.h"
namespace wii {
bool selectFromGame(Lobby& lobby,const PPOM::Local& local,unsigned& seen) {
    const auto& lock=local.lockIn;
    if(!lock.seq || lock.seq==seen || lock.ready>1 ||
       (lock.ready && (local.lockPad>=PPOM::CSS_PADS || lock.game!=lobby.index+1))) return false;
    Pick p={};
    p.kind=255;
    p.stage=65535;
    if(lock.ready) {
        p.ready=true;
        p.css=lock.cssChar; p.kind=lock.charKind; p.game=lock.game;
        p.costume=lock.costume; p.stage=lock.stagePick;
        p.asl=unsigned(lock.asl)|(unsigned(local.lockAslHigh)<<8);
        const auto* src=(const unsigned char*)&local.own;
        for(unsigned j=0;j<sizeof p.controls;++j) p.controls[j]=src[j];
        p.controls[1]=0;        // the tag's rumble stays here, as on a PC
        p.controls[59]=local.lockPad>=4?PPOM::PV_WII:0;
    }
    if(!lobby.select(p)) return false;
    seen=lock.seq;
    return true;
}
bool stageSession(const Lobby& lobby, PPOM::Session& session) {
    static_assert(sizeof(PPOM::PortValues)==60,"Port layout changed");
    static_assert(sizeof(PPOM::Session)==0x640,"Session layout changed");
    if(lobby.state!=BothLocked || !lobby.agreed.configured || !lobby.agreed.seeded ||
       lobby.barrier.mismatch || !lobby.agrees(lobby.agreed.setup) ||
       session.state!=PPOM::SS_LOBBY || session.game!=lobby.index+1 || session.numPlayers!=2 ||
       (session.mode!=PPOM::MODE_DIRECT && session.mode!=PPOM::MODE_UNRANKED) ||
       session.teams || session.restore || session.setupError ||
       !session.players[0].present || !session.players[1].present ||
       session.players[2].present || session.players[3].present) return false;
    const Setup& s=lobby.agreed.setup;
    session.stageKind=s.stage;
    session.asl=s.asl&255;
    session.special.aslHigh=s.asl>>8;
    for(unsigned i=0;i<2;++i) {
        PPOM::SessionPlayer& player=session.players[i];
        const Fighter& f=s.player[i];
        player.charKind=f.kind;
        player.costume=f.costume;
        player.team=255;
        unsigned char* bytes=(unsigned char*)&player.pv;
        for(unsigned j=0;j<60;++j) bytes[j]=f.controls[j];
    }
    session.state=PPOM::SS_MATCH_READY;
    ++session.seq;
    return true;
}
}
