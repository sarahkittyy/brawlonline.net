#pragma once
#include "wii/prediction.h"
namespace wii {
// Caller supplies a disjoint, simulation-only arena and preallocated storage.
// A write barrier MUST call before() before every mutation. Untracked writes
// cannot be recovered. This backend does not instrument Brawl's stores.
// Shared mode lends unused frame entries to larger bursts. The ring holds
// each frame contiguously in logical order, including across wrap. Starting
// frame N expires N-Slots. A restore pops from the write end only.
template<unsigned Bytes,bool Shared=false>
struct Journal {
    static_assert(Bytes && !(Bytes & (Bytes-1)), "power of two granule");
    enum { Slots=Prediction::Window };
    using Byte=unsigned char;
    struct Entry { unsigned block; Byte data[Bytes]; };
    struct Frame { int tag; unsigned count; };
    Frame frames[Slots];
    Entry* entries;
    Byte *base,*seen;
    unsigned size,capacity,used,write;
    int next;
    bool failed,open;

    bool init(Byte* arena,unsigned length,Entry* pool,unsigned count,Byte* bits,unsigned bitBytes) {
        failed=true;
        if(!arena || !length || length%Bytes || !pool || count<Slots ||
           !bits || bitBytes<((length/Bytes-1)/8+1)) return false;
        base=arena; size=length; entries=pool; capacity=Shared?count:count/Slots; seen=bits;
        used=write=0;
        for(auto& f:frames) f={-1,0};
        next=0; failed=false; open=false;
        return true;
    }
    bool begin(int slot,int frame) {
        if(failed || frame!=next || slot!=frame%Slots || frame>=0x40000000) return false;
        for(unsigned i=0;i<=(size/Bytes-1)/8;++i) seen[i]=0;
        if(Shared) used-=frames[slot].count;
        frames[slot]={frame,0};
        ++next; open=true;
        return true;
    }
    bool before(unsigned offset,unsigned length) {
        if(failed || !open || !next || !length || offset>=size || length>size-offset) return false;
        unsigned slot=(next-1)%Slots;
        Frame& f=frames[slot];
        if(f.tag!=next-1) return false;
        for(unsigned b=offset/Bytes;b<=(offset+length-1)/Bytes;++b) {
            unsigned mask=1u<<(b&7);
            if(seen[b/8]&mask) continue;
            if((Shared?used:f.count)>=capacity) { failed=true; return false; }
            Entry& e=entries[Shared?write:slot*capacity+f.count];
            ++f.count;
            if(Shared) {
                ++used;
                if(++write==capacity) write=0;
            }
            e.block=b;
            for(unsigned j=0;j<Bytes;++j) e.data[j]=base[b*Bytes+j];
            seen[b/8]|=mask;
        }
        return true;
    }
    bool restore(int slot,int frame) {
        if(failed || frame<0 || frame>=next || next-frame>Slots || slot!=frame%Slots) return false;
        for(int i=next-1;i>=frame;--i)
            if(frames[i%Slots].tag!=i) return false;
        while(next>frame) {
            unsigned index=--next%Slots;
            Frame& f=frames[index];
            while(f.count) {
                --f.count;
                if(Shared) {
                    if(!write) write=capacity;
                    --write;
                    --used;
                }
                const Entry& e=entries[Shared?write:index*capacity+f.count];
                if(e.block>=size/Bytes) { failed=true; return false; }
                for(unsigned j=0;j<Bytes;++j) base[e.block*Bytes+j]=e.data[j];
            }
            f.tag=-1;
        }
        // No open write interval until begin() is called for replay.
        open=false;
        return true;
    }
};
}
