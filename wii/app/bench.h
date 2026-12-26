#pragma once
#include <stdint.h>
#include <string.h>
#include "wii/sparse_undo.h"

namespace bench {
using U=uint32_t;
using History=wii::SparseUndo;
constexpr U P=History::Page, Pages=3000, Words=P*Pages;
struct Metrics {
    U count, savePeak, loadPeak, failures;
};
struct Fixture {
    History history{};
    alignas(32) U data[Words];
    alignas(32) U work[736*256];
    template<class Clock> Metrics run(Clock clock) {
        Metrics m{};
        for(U i=0;i<Words;i++) data[i]=i*4051u;
        if(!history.warm(data,Words,work,736*256)) return {0,0,0,1};
        for(U i=0;i<540;i++) data[i*P]^=1;
        if(!history.start(data)) return {0,0,0,1};
        for(U i=0;i<120;i++) {
            U a=i%540*P;
            U b=(540+(i*13)%(Pages-540))*P;
            U t=clock();
            if(!history.checkpoint(data)) { ++m.failures; break; }
            U cost=clock()-t;
            if(cost>m.savePeak) m.savePeak=cost;
            const U v=data[a],w=data[b];
            data[a]^=0x80000000;
            data[b]^=i+1;
            t=clock();
            bool ok=history.cancelEndpoint(data);
            cost=clock()-t;
            if(cost>m.loadPeak) m.loadPeak=cost;
            if(!ok || data[a]!=v || data[b]!=w) { ++m.failures; break; }
            data[a]+=i+1;
            ++m.count;
        }
        return m;
    }
};
}
