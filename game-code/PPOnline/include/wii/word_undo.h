#pragma once
#include "wii/prediction.h"

namespace wii {
// A queue of old words for seven adjacent transitions. The caller supplies
// one private mirror, not seven copies. Never apply this to live memory or
// omit a write from the scan. Only the host tests hold full oracle copies.
struct WordUndo {
    using Word=unsigned;
    static_assert(sizeof(Word)==4,"requires a 32-bit word");
    enum { Slots=Prediction::Window, Words=16 };
    struct Frame { unsigned id,count,blocks; };
    Frame frames[Slots];
    Word *mirror,*ring;
    unsigned size,capacity,head,used,next,cursor;
    bool failed,open;

    bool init(Word* target,unsigned length,Word* storage,unsigned limit) {
        failed=true;
        if(!target || !storage || !length || length%Words || limit<3) return false;
        mirror=target; size=length; ring=storage; capacity=limit;
        head=used=next=cursor=0;
        for(auto& f:frames) f={~0u,0,0};
        open=failed=false;
        return true;
    }
    bool begin(unsigned id) {
        if(failed || open || id!=next || id>=0x40000000u) return false;
        auto& f=frames[id%Slots];
        used-=f.count;
        f={id,0,0};
        cursor=0;
        open=true;
        return true;
    }
    void push(Word w) {
        ring[head]=w;
        if(++head==capacity) head=0;
    }
    Word pop() {
        if(!head) head=capacity;
        return ring[--head];
    }
    // Multiple chunks are allowed, in address order. A record ends with a
    // bit mask and a block number so undo can walk it backwards across wrap.
    bool scan(const Word* live,unsigned length) {
        if(failed || !open || !live || !length || length%Words || length>size-cursor) return false;
        auto& f=frames[next%Slots];
        for(unsigned i=0;i<length;i+=Words,cursor+=Words) {
            Word* dst=mirror+cursor;
            Word mask=0;
            for(unsigned k=0;k<Words;++k) {
                Word value=live[i+k];
                if(dst[k]==value) continue;
                if(capacity-used<3) { failed=true; return false; }
                push(dst[k]);
                ++used; ++f.count;
                mask|=1u<<k;
                dst[k]=value;
            }
            if(mask) {
                push(mask); push(cursor/Words);
                used+=2; f.count+=2; ++f.blocks;
            }
        }
        return true;
    }
    bool finish() {
        if(failed || !open || cursor!=size) return false;
        ++next;
        open=false;
        return true;
    }
    bool restore(unsigned id) {
        if(failed || open || id>=next || next-id>Slots) return false;
        for(unsigned i=id;i<next;++i) if(frames[i%Slots].id!=i) return false;
        while(next>id) {
            auto& f=frames[(--next)%Slots];
            used-=f.count;
            while(f.blocks) {
                unsigned block=pop(),mask=pop();
                if(block>=size/Words || !mask || mask>65535) { failed=true; return false; }
                for(int k=Words-1;k>=0;--k)
                    if(mask&(1u<<k)) mirror[block*Words+k]=pop();
                --f.blocks;
            }
            f={~0u,0,0};
        }
        return true;
    }
};
}
