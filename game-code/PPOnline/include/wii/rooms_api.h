#pragma once
#include "wii/menu.h"
#include "wii/mesh_game.h"
// Rooms are a code block (PPOnlineRooms, block.h): this is its border with the plugin. Without the block every room request is answered
// with a clear line and everything else plays as before. The block refers to nothing of the plugin by name: Host hands it over.
namespace wii {
struct EnetContext;
struct GameEnd64;
namespace chat { struct Api; }
namespace mmlink { struct Calls; }
namespace roomsCode {
struct Host {
    unsigned version;
    Menu* menu; Lobby* room; PPOM::Block* block;
    TicketState (*beginTicket)(Transport&,unsigned,const Identity&,Request,const char*,const unsigned char*,unsigned,const SearchAgain*);
    void (*cancelTicket)(); const GameTicket* (*gameTicket)(); const char* (*ticketError)(); unsigned (*unreachablePorts)();
    unsigned (*roomBytes)(const char*,unsigned char*,unsigned);
    bool (*select)(Lobby&,const Pick&); bool (*configure)(Lobby&,unsigned,unsigned,unsigned); void (*leave)(Lobby&);
    void (*setEnetThread)(const void*,EnetContext*);
    const void* enet;                         // EnetCalls, rooms_enet.h
    const chat::Api* const* chat;             // the chat block, null until it is loaded
    // For the session of 3 or 4 players.
    const MatchPort* match;
    bool (*send)(Transport&,const void*,unsigned,Endpoint); const Packet* (*receive)(Transport&);
    bool (*validPick)(const Pick&,unsigned); unsigned (*piece)(Lobby::Assembly&,const unsigned char*,unsigned);
    bool (*readStart)(const char*,unsigned,StartData&,unsigned); void (*seeds)(unsigned,unsigned,unsigned*);
    char* (*scratch)(unsigned);
    void (*note)(const char*,int);            // netNote, network.h
    bool (*networkUp)();                      // network.h
    void (*replayFrame)(unsigned,const void*,unsigned); void (*replaySum)(unsigned,unsigned);     // replay.h
};
struct Api {
    enum : unsigned { Version=8 };
    unsigned version;
    void (*begin)(const Identity&); void (*tick)(unsigned); void (*publish)(unsigned);
    bool (*command)(const PPOM::Request&,PPOM::Response&,unsigned);
    bool (*owns)(); bool (*goesOn)(); bool (*matchTick)(unsigned); void (*gameOver)(bool,unsigned,bool); bool (*timeoutDecided)();
    bool (*online)(); const char* (*error)(); bool (*inRoom)();
    TicketState (*readTicket)(const char*,unsigned,Request,const char*,const GameTicket*&,Match&,char*,unsigned);
    void (*unreached)(unsigned,char*,unsigned); void (*errorText)(const char*,unsigned,char*,unsigned);
    // 3 or 4 players, or 2 on other ports than 1 and 2 (mesh_game.h). Only while *mesh; everything else is the lobby's.
    const bool* mesh;
    int (*meshBegin)(Transport&,unsigned ms); RoomState (*meshStep)(unsigned); void (*meshLeave)();
    bool (*meshBarrier)(unsigned,unsigned); bool (*meshGo)(); int (*meshFrame)(unsigned);
    bool (*meshNeutral)(); bool (*meshMayEnd)(); bool (*meshNext)(unsigned);
    // Rollback of 3 fighters (MeshRb): while *meshRb.
    const bool* meshRb; bool (*meshTop)(unsigned); unsigned (*meshPlayed)(); unsigned (*meshSim)(); void (*meshRbClose)(); bool (*meshAgain)();
    const mmlink::Calls* link;                // for the sign-in screen, before begin
    // For the plugin's replays (replay.cpp).
    const MeshGame* meshGame; void (*readResult)(GameEnd64&,bool timedOut); const char* (*characterName)(unsigned);
};
extern const Api* api;                        // null: no block
extern bool refused;                          // it will not come any more (no room, damaged, another version)
void load();                                  // on the main menu
bool command(const PPOM::Request&,PPOM::Response&,unsigned ms);
inline bool meshOn() { return api && *api->mesh; }
inline bool meshRbOn() { return meshOn() && *api->meshRb; }
inline bool owns() { return api && api->owns(); }
inline bool goesOn() { return !api || api->goesOn(); }
inline bool online() { return api && api->online(); }
inline bool inRoom() { return api && api->inRoom(); }
inline void tick(unsigned ms) { if(api) api->tick(ms); }
inline void publish(unsigned ms) { if(api) api->publish(ms); }
} }
