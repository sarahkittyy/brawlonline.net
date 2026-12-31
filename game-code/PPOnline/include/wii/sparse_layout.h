#pragma once

namespace wii {
// Disjoint writable test spans in logical order. Only pages split across
// spans need scratch. The final span includes any zero tail.
struct SparseLayout {
    using U=unsigned;
#ifdef WII_CORRECTION_TEST
    enum { Page=256, MaxPages=3072, MaxSpans=192 };
#else
    enum { Page=256, MaxPages=1536, MaxSpans=72 };
#endif
    struct Span { U* data; U words; };
    struct Edge { U* live; U* scratch; U words; };
    U* pages[MaxPages];
    Edge edges[MaxSpans*2];
    U edgeCount;
    bool build(const Span* spans,U n,U words,U*& pool,U& left) {
        if(!spans || !n || n>MaxSpans || !words || words%Page ||
           words>Page*MaxPages || !pool) return false;
        U cursor=0;
        edgeCount=0;
        for(U s=0;s<n;++s) {
            U* live=spans[s].data;
            U remain=spans[s].words;
            if(!live || !remain || remain>words-cursor) return false;
            while(remain) {
                U id=cursor/Page, off=cursor%Page;
                U take=Page-off;
                if(take>remain) take=remain;
                if(take==Page) pages[id]=live;
                else {
                    if(!off) {
                        if(left<Page) return false;
                        pages[id]=pool;
                        pool+=Page;
                        left-=Page;
                    }
                    if(edgeCount>=MaxSpans*2) return false;
                    edges[edgeCount++]={live,pages[id]+off,take};
                }
                cursor+=take;
                remain-=take;
                live+=take;
            }
        }
        return cursor==words;
    }
    void transfer(bool writeBack) const {
        for(U i=0;i<edgeCount;++i) {
            const Edge& e=edges[i];
            U* out=writeBack?e.live:e.scratch;
            const U* in=writeBack?e.scratch:e.live;
            for(U j=0;j<e.words;++j) out[j]=in[j];
        }
    }
};
}
