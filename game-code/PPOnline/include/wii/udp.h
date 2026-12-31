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
    // Every call to IOS costs a console 0.5-3 ms, whatever is in the packet. Players whose game says so ("gb" in its state)
    // take several of GekkoNet's messages in one datagram, as the PCs do among themselves: 'B', then per message its
    // length (16 bits, little endian) and the message as it follows a 'G'. Bit 0 the peer, 1 and 2 the others.
    enum { MostBundled = 64, LargestBundle = 1200 };
    unsigned bundles;            // set by the game's side
    unsigned cut, whole;         // the game's side: how far the bundle at the front of rx is read, and its size
    int which(Endpoint to) const {
        if(!to.port || peer.same(to)) return 0;
        for(unsigned i=0;i<otherCount;++i) if(others[i].same(to)) return int(i)+1;
        return -1;
    }
    bool bundled(Endpoint to) const {
        const int i=which(to);
        return i>=0 && (__atomic_load_n(&bundles,__ATOMIC_ACQUIRE)>>i&1);
    }
    void bundle(Endpoint to, bool takes) {
        const int i=which(to);
        if(i<0) return;
        const unsigned now=__atomic_load_n(&bundles,__ATOMIC_RELAXED);
        __atomic_store_n(&bundles,takes?now|1u<<i:now&~(1u<<i),__ATOMIC_RELEASE);
    }
    static bool well(const Packet& p);     // a bundle's lengths add up
    // The next message of the bundle at the front, as the packet it would have been.
    void next(Packet& p) {
        const unsigned length=p.bytes[cut]|unsigned(p.bytes[cut+1])<<8;
        // Down to the start, over what is read already: never over what is not (a message is at least two bytes behind).
        for(unsigned i=0;i<length;++i) p.bytes[1+i]=p.bytes[cut+2+i];
        p.bytes[0]='G';
        p.size=length+1;
        cut+=2+length;
    }
    // The worker: the packets behind `out` for the same player into the same datagram. How many slots it took.
    unsigned merge(Packet& out) {
        if(out.bytes[0]!='G' || out.size<2 || !bundled(out.source)) return 1;
        const unsigned end=__atomic_load_n(&tx.head,__ATOMIC_ACQUIRE);
        unsigned n=1,size=out.size+2;
        for(;tx.tail+n!=end;++n) {
            const Packet& more=tx.data[(tx.tail+n)%Slots];
            if(more.bytes[0]!='G' || more.size<2 || which(more.source)!=which(out.source) || size+more.size+1>LargestBundle) break;
            if(n==1) {
                for(unsigned i=out.size;--i;) out.bytes[i+2]=out.bytes[i];
                out.bytes[0]='B'; out.bytes[1]=(unsigned char)(out.size-1); out.bytes[2]=(unsigned char)((out.size-1)>>8);
            }
            const unsigned length=more.size-1;
            out.bytes[size]=(unsigned char)length; out.bytes[size+1]=(unsigned char)(length>>8);
            for(unsigned i=0;i<length;++i) out.bytes[size+2+i]=more.bytes[1+i];
            size+=2+length;
        }
        if(n>1) out.size=size;
        return n;
    }
    // The round trip picks both players' input delay. The game's thread can stand still for half a second while it loads a
    // match: pings that waited for it made 70 ms look like 150. So the worker answers the other side's by itself, and
    // times ours: 'P', 4 bytes of the game's, then the clock as it goes out, which comes back as it went.
    // The game gets the pong with its round trip in milliseconds behind it (`Timed` bytes), those 4 bytes 0 again.
    enum { Ping = 9, Timed = 13, TicksPerMs = 60750 };
    static unsigned get4(const unsigned char* p) { return p[0]|unsigned(p[1])<<8|unsigned(p[2])<<16|unsigned(p[3])<<24; }
    static void put4(unsigned char* p,unsigned v) { for(unsigned i=0;i<4;++i,v>>=8) p[i]=(unsigned char)v; }
    // A pong as the game gets it: how long it took, or `waited`, the game's own count, when no worker timed it.
    static bool pong(const Packet& p) { return p.bytes[0]=='Q' && (p.size==Ping || p.size==Timed); }
    static unsigned took(const Packet& p,unsigned waited) { return p.size==Timed ? get4(p.bytes+Ping) : waited; }
    // Whether the game gets `p`, just read. A ping it doesn't.
    template<class Backend> bool timed(Backend& io,Packet& p) {
        if(p.size==Ping && p.bytes[0]=='P') {
            p.bytes[0]='Q';
            if(io.write(p.source,p.bytes,Ping)!=Ping) ++sendErrors;
            return false;
        }
        if(p.bytes[0]=='Q') {
            if(p.size!=Ping) return false;
            put4(p.bytes+Ping,(io.clock()-get4(p.bytes+5))/TicksPerMs);
            put4(p.bytes+5,0);
            p.size=Timed;
        }
        return true;
    }
    // One packet from the line. Whether there was one, and room to go on.
    // The game may take none for a while. Reading goes on then, for the pings among them: what the other side says again
    // and again by itself goes (its state: pieces, or some 400 bytes whole), anything else (inputs, that it leaves) waits
    // in `spare`, and the line with it.
    static bool repeated(const Packet& p) { return p.bytes[0]=='F' || p.bytes[0]=='Q' || (p.bytes[0]=='C' && p.size>=320); }
    template<class Backend> bool take(Backend& io,bool playing) {
        Packet* in=rx.reserve();
        if(held) {
            if(!in) return false;
            in->source=spare.source; in->size=spare.size;
            for(unsigned i=0;i<spare.size;++i) in->bytes[i]=spare.bytes[i];
            held=false;
            rx.publish();
            return true;
        }
        if(!in && !playing) return false;
        Packet& to=in?*in:spare;
        const int n=io.read(to.source,to.bytes,MaxUdp+1);
        if(!n) return false;
        if(n<0 || n>MaxUdp || !(playing ? knows(to.source) : server.same(to.source))) { ++dropped; return n>0; }
        to.size=unsigned(n);
        if(playing && !timed(io,to)) return true;
        if(in) rx.publish();
        else if(repeated(to)) ++dropped;
        else held=true;
        return true;
    }
    template<class Backend> void put(Backend& io,Packet* out,Endpoint remote,bool playing) {
        if(playing && out->size==Ping && out->bytes[0]=='P') put4(out->bytes+5,io.clock());
        const unsigned slots = playing ? merge(*out) : 1;
        const int n = io.write(playing && out->source.port ? out->source : remote, out->bytes, out->size);
        if (n < 0 || (unsigned)n != out->size) ++sendErrors;
        for (unsigned i = 0; i < slots; ++i) {
            tx.front()->source = {0, 0};   // the slot's next user may write to the only peer
            tx.pop();
        }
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
    void release() {
        if(cut && cut<whole) { next(*rx.front()); return; }
        cut=0;
        rx.pop();
    }
    // Network worker only. Backend provides bindPort, write, read, closePort and clock (the time base).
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
        if (Packet* out = tx.front()) put(io, out, remote, p == Playing);
        if(p==Playing && !tx.front() && __atomic_load_n(&hintReady,__ATOMIC_ACQUIRE)) {
            if(io.write(remote,hintBytes,sizeof(hintBytes))!=74) ++sendErrors;
            __atomic_store_n(&hintReady,0u,__ATOMIC_RELEASE);
        }
        if (p == Switching) return true;
        take(io, p == Playing);
        // One opponent already sends and gets more than three packets a frame, three of them nine: as long as there is
        // something, up to three more of each. One of each a pass was too few on a console, where every call to IOS takes
        // its time: packets queued up, the inputs came later and later, and both games waited for each other.
        for (unsigned more = 0; p == Playing && more < 3; ++more) if (!oneMore(io)) break;
        return true;
    }
    template<class Backend> bool oneMore(Backend& io) {
        bool any = false;
        if (Packet* out = tx.front()) {
            put(io, out, peer, true);
            any = true;
        }
        return take(io, true) || any;
    }
    Packet spare;                // the worker's: read with no room for it in rx
    bool held;                   // it is one the game must get
};
// Start only after Brawl networking is available. Join outside the frame loop.
Transport* startUdp(Endpoint server, unsigned short localPort);
bool stopUdp();
}
