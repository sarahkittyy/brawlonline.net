#include "wii/gc_age.h"
#include <cassert>
int main() {
    wii::GcAge g={};
    g.record(0,0,0,0);
    g.record(1,0xfffffff0u,0,30360);
    g.record(1,100,100+30375,100+60750);
    g.record(4,0,4000000,5000000);
    assert(g.missing==1 && g.count==3 && g.reused==1 && g.skipped==2);
    assert(g.consume.percentile(3,50)==1 && g.submit.percentile(3,50)==2);
    assert(g.consume.percentile(3,99)==129 && g.submit.percentile(3,95)==129);
    g={};
    for(unsigned i=1;i<=10000;i++) g.record(i,0,30375*((i-1)/100+1),30375*((i-1)/100+2));
    assert(g.consume.percentile(g.count,50)==50);
    assert(g.consume.percentile(g.count,95)==95);
    assert(g.submit.percentile(g.count,99)==100);
}
