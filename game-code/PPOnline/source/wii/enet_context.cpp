#include "wii/enet_context.h"
#include <enet/enet.h>
#if ENET_VERSION_MAJOR != 1 || ENET_VERSION_MINOR != 3 || ENET_VERSION_PATCH != 18
#error Use the pinned ENet 1.3.18 submodule
#endif
namespace wii {
namespace {
const void* volatile otherThread;
EnetContext* volatile otherContext;
struct Block { unsigned size,used; };
const void* running() {
#ifdef WII_HOST_TEST
    return nullptr;
#else
    return *(void* volatile*)0x800000e4;      // OSGetCurrentThread
#endif
}
}
EnetContext& enetContext() {
    return otherThread && running()==otherThread ? *otherContext : matchEnet;
}
void setEnetThread(const void* thread,EnetContext* context) {
    otherThread=nullptr;
    otherContext=context;
    otherThread=thread;
}
}
using namespace wii;
// The ENet socket handle stands for the context's bound socket and never closes it.
extern "C" {
void* enet_malloc(size_t size) {
    EnetContext& c=enetContext();
    if(size && size<=c.bytes-sizeof(Block)) {
        const unsigned need=(((unsigned)size+7u)&~7u)+sizeof(Block);
        for(unsigned off=0;off<c.bytes;) {
            Block* b=(Block*)(c.pool+off);
            if(!b->used) {
                while(off+b->size<c.bytes) {
                    Block* next=(Block*)(c.pool+off+b->size);
                    if(next->used) break;
                    b->size+=next->size;
                }
                if(b->size>=need) {
                    if(b->size-need>=16) {
                        Block* tail=(Block*)(c.pool+off+need);
                        tail->size=b->size-need; tail->used=0; b->size=need;
                    }
                    b->used=1;
                    return b+1;
                }
            }
            off+=b->size;
        }
    }
    c.exhausted=true;
    return nullptr;
}
void enet_free(void* ptr) { if(ptr) ((Block*)ptr)[-1].used=0; }
enet_uint32 enet_time_get() { return enetContext().clock; }
enet_uint32 enet_host_random_seed() { const EnetContext& c=enetContext(); return c.clock^(unsigned(c.port)<<15); }
ENetSocket enet_socket_create(ENetSocketType kind) { return kind==ENET_SOCKET_TYPE_DATAGRAM ? 1 : ENET_SOCKET_NULL; }
int enet_socket_bind(ENetSocket,const ENetAddress* a) { return a->port==enetContext().port ? 0 : -1; }
int enet_socket_get_address(ENetSocket,ENetAddress* a) { a->host=ENET_HOST_ANY; a->port=enetContext().port; return 0; }
int enet_socket_set_option(ENetSocket,ENetSocketOption,int) { return 0; }
void enet_socket_destroy(ENetSocket) {}
int enet_socket_wait(ENetSocket,enet_uint32* condition,enet_uint32) { *condition=0; return 0; }   // always timeout 0
int enet_socket_send(ENetSocket,const ENetAddress* a,const ENetBuffer* v,size_t count) {
    return a ? enetContext().send(ENET_NET_TO_HOST_32(a->host),a->port,v,(unsigned)count) : -1;
}
int enet_socket_receive(ENetSocket,ENetAddress* a,ENetBuffer* v,size_t count) {
    unsigned ip=0; unsigned short port=0;
    if(!count) return -1;
    const int n=enetContext().receive(ip,port,v[0].data,(unsigned)v[0].dataLength);
    a->host=ENET_HOST_TO_NET_32(ip); a->port=port;
    return n;
}
}
