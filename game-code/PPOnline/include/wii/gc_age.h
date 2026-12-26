#pragma once
namespace wii {
// Ages from pad-thread publication, not the hardware sample or display.
// Buckets are upper bounds in half milliseconds, 129 denotes overflow.
struct GcAge {
    struct Histogram {
        unsigned buckets[130];
        void add(unsigned ticks) {
            unsigned bin=ticks/30375u+(ticks%30375u!=0);
            ++buckets[bin>128?129:bin];
        }
        unsigned percentile(unsigned n,unsigned pct) const {
            unsigned target=(n*pct+99)/100;
            if(!target) return 0;
            for(unsigned i=0;i<130;++i) {
                if(target<=buckets[i]) return i;
                target-=buckets[i];
            }
            return 129;
        }
    } consume,submit;
    unsigned count,previous,reused,skipped,missing;
    void record(unsigned seq,unsigned at,unsigned read,unsigned sent) {
        if(!seq) { ++missing; return; }
        if(previous) {
            unsigned delta=seq-previous;
            if(!delta) ++reused;
            else skipped+=delta-1;
        }
        previous=seq;
        consume.add(read-at);
        submit.add(sent-at);
        ++count;
    }
};
}
