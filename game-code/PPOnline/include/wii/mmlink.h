#pragma once
// The permanent connection to mm (docs/rooms-protocol.md section 2): one socket and one ENet host on a
// thread of their own, so it stays up while the game loads, waits at a barrier or plays. The game
// thread hands it whole messages and takes whole messages; it never sees the network.
namespace wii {
// Whole messages from one thread to another. One producer, one consumer. A message is contiguous and
// at most half the ring, so one always fits once the ring is empty.
template<unsigned N> struct MessageRing {
    unsigned head,tail;                       // free-running, multiples of 4
    alignas(8) unsigned char bytes[N];
    enum : unsigned { Wrap=0xffffffffu, Most=N/2-8 };
    unsigned* at(unsigned pos) { return (unsigned*)(bytes+pos%N); }
    // Copies a message in (a first part and the rest); false when there is no room.
    bool push(const void* data,unsigned n) {
        if(n>Most) return false;
        const unsigned need=4+((n+3)&~3u),h=head,end=N-h%N;
        const unsigned used=h-__atomic_load_n(&tail,__ATOMIC_ACQUIRE);
        const unsigned skip=need>end?end:0;
        if(N-used<skip+need) return false;
        if(skip) *at(h)=Wrap;
        unsigned char* p=(unsigned char*)at(h+skip);
        *(unsigned*)p=n;
        for(unsigned i=0;i<n;++i) p[4+i]=((const unsigned char*)data)[i];
        __atomic_store_n(&head,h+skip+need,__ATOMIC_RELEASE);
        return true;
    }
    const unsigned char* front(unsigned& n) {
        while(tail!=__atomic_load_n(&head,__ATOMIC_ACQUIRE)) {
            const unsigned size=*at(tail);
            if(size!=Wrap) { n=size; return (const unsigned char*)at(tail)+4; }
            __atomic_store_n(&tail,tail+N-tail%N,__ATOMIC_RELEASE);
        }
        return nullptr;
    }
    void pop() { __atomic_store_n(&tail,tail+4+((*at(tail)+3)&~3u),__ATOMIC_RELEASE); }
};
enum class Link64 { Closed, Opening, Up, Lost, Unreachable };
namespace mmlink {
bool open();                                  // false while a connection or a close is under way
void close();                                 // tells mm, then Closed
Link64 state();
bool send(const char* json,unsigned n);       // reliable, in order; false: no room
const char* receive(unsigned& n);             // the next message of this connection, until release()
void release();
// Every game frame: the proof that the game runs. `alive`: this mm takes game-alive messages.
void beat(bool alive,bool ranked);
// The same for the chat block's sign-in screen (chat_ui.cpp), which has the connection to itself: a Wii with no account
// says no hello.
struct Calls {
    bool (*open)(); void (*close)(); Link64 (*state)();
    bool (*send)(const char*,unsigned); const char* (*receive)(unsigned&); void (*release)();
};
}
}
