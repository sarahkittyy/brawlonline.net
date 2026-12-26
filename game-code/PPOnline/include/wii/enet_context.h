#pragma once
// ENet 1.3.18 keeps no globals of its own, but its callbacks (memory, clock, socket) take no
// context. Two connections run at once here, each on one thread: the ticket and punch of a game
// on the game thread (ticket.cpp) and the permanent connection to mm on its own (mmlink.cpp). So
// each callback works on the context of the thread it is called on.
struct _ENetBuffer;
namespace wii {
struct EnetContext {
    unsigned char* pool;          // this connection's memory, 8-byte aligned
    unsigned bytes;
    unsigned clock;               // monotonic ms, set by the owner before it calls ENet
    unsigned short port;          // the bound UDP port
    bool exhausted;               // an allocation failed: the owner drops the connection
    // Both work on the already bound socket and never block. Addresses in host order.
    int (*send)(unsigned ip,unsigned short port,const void* buffers,unsigned count);
    int (*receive)(unsigned& ip,unsigned short& port,void* data,unsigned capacity);
    void reset() {                // an empty pool: call with no host alive
        ((unsigned*)pool)[0]=bytes; ((unsigned*)pool)[1]=0;
        exhausted=false;
    }
};
EnetContext& enetContext();       // the calling thread's
extern EnetContext matchEnet;     // ticket.cpp's, also every thread's without one of its own
// The other thread's, once its connection uses ENet (null thread: none).
void setEnetThread(const void* thread,EnetContext* context);
}
