#pragma once
#include "wii/setup.h"
namespace wii {
// Reorder only local nodes within their original list, with stable duplicate
// names. Validate every list before committing a single scheduler write.
struct TaskOrder {
    unsigned nodes[768],ordered[768],ends[71];
    unsigned changed,at,seen;
    template<class Scheduler> bool plan(Scheduler& local,const StartData& peer) {
        unsigned cursor=0;
        changed=seen=0;
        if(peer.used>sizeof peer.names || peer.count>768 || !peer.count) return false;
        for(at=0;at<71;++at) {
            unsigned begin=seen,prev=0,current;
            if(!local.head(at,current)) return false;
            while(current) {
                if(seen>=peer.count) return false;
                nodes[seen++]=current;
                unsigned next;
                if(!local.next(at,current,prev,next)) return false;
                prev=current;
                current=next;
            }
            ends[at]=seen;
            bool moved=false;
            for(unsigned i=begin;i<seen;++i) {
                if(cursor>=peer.used) return false;
                unsigned n=(unsigned char)peer.names[cursor++];
                if(n>48 || cursor+n>peer.used) return false;
                unsigned j=begin;
                while(j<seen && (!nodes[j] || !local.matches(nodes[j],peer.names+cursor,n))) ++j;
                if(j==seen) return false;
                moved|=i!=j;
                ordered[i]=nodes[j];
                nodes[j]=0;
                cursor+=n;
            }
            if(cursor>=peer.used || (unsigned char)peer.names[cursor++]!=255) return false;
            if(moved) ++changed;
        }
        return cursor==peer.used && seen==peer.count;
    }
    template<class Scheduler> void commit(Scheduler& local) const {
        unsigned first=0;
        for(unsigned list=0;list<71;++list) {
            if(first<ends[list]) {
                local.setHead(list,ordered[first]);
                for(unsigned j=first;j<ends[list];++j)
                    local.setLinks(list,ordered[j],j==first?0:ordered[j-1],j+1==ends[list]?0:ordered[j+1]);
            }
            first=ends[list];
        }
    }
};
}
