#pragma once

namespace wii {
// IPv4 in host order (0x7f000001 for loopback). Gekko is big-endian.
struct Endpoint {
    unsigned ip;
    unsigned short port;
    bool valid() const { return ip && ip < 0xe0000000u && port; }
    bool same(Endpoint b) const { return ip == b.ip && port == b.port; }
};

#if defined(WII_STAGING) || defined(WII_PLAYER)
enum { MaxUdp = 1472, Slots = 8 };
#else
enum { MaxUdp = 1472, Slots = 4 };
#endif
struct Packet {
    Endpoint source;             // received from; to send: the destination, port 0 the only peer
    unsigned size;
    unsigned char bytes[MaxUdp + 1]; // one spare byte detects truncated input
};

// Single producer / single consumer. Only the owner of a slot touches its data.
struct Ring {
    unsigned head, tail;
    Packet data[Slots];
    Packet* reserve() {
        return head - __atomic_load_n(&tail, __ATOMIC_ACQUIRE) == Slots ?
            nullptr : &data[head % Slots];
    }
    void publish() { __atomic_store_n(&head, head + 1, __ATOMIC_RELEASE); }
    Packet* front() {
        return tail == __atomic_load_n(&head, __ATOMIC_ACQUIRE) ?
            nullptr : &data[tail % Slots];
    }
    void pop() { __atomic_store_n(&tail, tail + 1, __ATOMIC_RELEASE); }
};

enum Phase { Idle, Opening, Searching, Switching, Playing, Failed, Closing, Closed };
struct Transport {
    Ring tx, rx;
    // Pad thread to network worker. Never compete with the game thread
    // for ownership of tx. Skip a suggestion if one is still in flight.
    unsigned earlyReady;
    unsigned char earlyBytes[82];
    bool queueEarly(unsigned peer,unsigned frame,const unsigned char* pad) {
        if(!peer || peer>65535 || frame>=0x40000000u || !pad || state()!=Playing ||
           __atomic_load_n(&earlyReady,__ATOMIC_ACQUIRE)) return false;
        // Link::pump's uncompressed one-frame Gekko input packet.
        unsigned char header[18]={'G',1,(unsigned char)peer,(unsigned char)(peer>>8),0,
            0,0,0,0,1,0,64,0,0,64,0,0,0};
        for(unsigned i=0;i<4;++i) header[5+i]=frame>>(8*i);
        for(unsigned i=0;i<18;++i) earlyBytes[i]=header[i];
        for(unsigned i=0;i<64;++i) earlyBytes[18+i]=pad[i];
        __atomic_store_n(&earlyReady,1u,__ATOMIC_RELEASE);
        return true;
    }
    unsigned hintReady;
    unsigned char hintBytes[74];
    bool queueHint(const unsigned char (&bytes)[74]) {
        if(state()!=Playing || __atomic_load_n(&hintReady,__ATOMIC_ACQUIRE)) return false;
        for(unsigned i=0;i<74;++i) hintBytes[i]=bytes[i];
        __atomic_store_n(&hintReady,1u,__ATOMIC_RELEASE);
        return true;
    }
    Endpoint server, peer;
    Endpoint others[2];          // a 3-4 player game: the opponents after `peer`
    unsigned otherCount;
    bool knows(Endpoint from) const {
        if(peer.same(from)) return true;
        for(unsigned i=0;i<otherCount;++i) if(others[i].same(from)) return true;
        return false;
    }
    unsigned short port;
    unsigned phase, stop;
    unsigned dropped, sendErrors; // worker-owned counters, read after join
    Phase state() const { return (Phase)__atomic_load_n(&phase, __ATOMIC_ACQUIRE); }
    void set(Phase p) { __atomic_store_n(&phase, (unsigned)p, __ATOMIC_RELEASE); }
    // Below: one caller on the game side. Never calls IOS.
    bool send(const void* bytes, unsigned size, Endpoint to = {0, 0});
    bool handoff(Endpoint opponent);
    bool handoff(const Endpoint* opponents, unsigned count);   // 1-3
    const Packet* receive(); // valid until release or handoff
    void release() { rx.pop(); }
    // Network worker only. Backend provides bindPort, write, read and closePort.
    template<class Backend> bool step(Backend& io) {
        if (__atomic_load_n(&stop, __ATOMIC_ACQUIRE)) {
            set(Closing);
            io.closePort();
            set(Closed);
            return false;
        }
        Phase p = state();
        if (p == Opening) {
            if (!io.bindPort(port)) { io.closePort(); set(Failed); return false; }
            set(Searching);
            return true;
        }
        if (p == Switching) {
            // Finish any reliable acknowledgements before changing destination.
            if (!tx.front()) { set(Playing); return true; }
        } else if (p != Searching && p != Playing) return false;
        Endpoint remote = p == Playing ? peer : server;
        if(p==Playing && __atomic_load_n(&earlyReady,__ATOMIC_ACQUIRE)) {
            if(io.write(remote,earlyBytes,sizeof(earlyBytes))!=82) ++sendErrors;
            __atomic_store_n(&earlyReady,0u,__ATOMIC_RELEASE);
        }
        if (Packet* out = tx.front()) {
            int n = io.write(p == Playing && out->source.port ? out->source : remote, out->bytes, out->size);
            out->source = {0, 0};        // the slot's next user may write to the only peer
            if (n < 0 || (unsigned)n != out->size) ++sendErrors;
            tx.pop();
        }
        if(p==Playing && !tx.front() && __atomic_load_n(&hintReady,__ATOMIC_ACQUIRE)) {
            if(io.write(remote,hintBytes,sizeof(hintBytes))!=74) ++sendErrors;
            __atomic_store_n(&hintReady,0u,__ATOMIC_RELEASE);
        }
        Packet* in = rx.reserve();
        if (!in || p == Switching) return true;
        int n = io.read(in->source, in->bytes, MaxUdp + 1);
        if (n > 0 && n <= MaxUdp && (p == Playing ? knows(in->source) : remote.same(in->source))) {
            in->size = (unsigned)n;
            rx.publish();
        } else if (n != 0) ++dropped;
        // One opponent already sends and gets more than three packets a frame, three of them nine: as long as there is
        // something, up to three more of each. One of each a pass was too few on a console, where every call to IOS takes
        // its time: packets queued up, the inputs came later and later, and both games waited for each other.
        for (unsigned more = 0; p == Playing && more < 3; ++more) if (!oneMore(io)) break;
        return true;
    }
    template<class Backend> bool oneMore(Backend& io) {
        bool any = false;
        if (Packet* out = tx.front()) {
            const int n = io.write(out->source.port ? out->source : peer, out->bytes, out->size);
            out->source = {0, 0};
            if (n < 0 || (unsigned)n != out->size) ++sendErrors;
            tx.pop();
            any = true;
        }
        if (Packet* in = rx.reserve()) {
            const int n = io.read(in->source, in->bytes, MaxUdp + 1);
            if (n > 0 && n <= MaxUdp && knows(in->source)) { in->size = (unsigned)n; rx.publish(); }
            else if (n != 0) ++dropped;
            any = any || n > 0;
        }
        return any;
    }
};
// Start only after Brawl networking is available. Join outside the frame loop.
Transport* startUdp(Endpoint server, unsigned short localPort);
bool stopUdp();
}
