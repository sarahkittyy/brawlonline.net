"""Measure ambiguous parity sets without any game data or controller traffic."""
import json
from pathlib import Path
import subprocess
import tempfile


def measure():
    with tempfile.TemporaryDirectory() as temp:
        src=Path(temp)/"counts.cpp"
        exe=src.with_suffix(".exe")
        src.write_text(r"""
#define WII_SPARSE_AUDIT
#include "wii/sparse_undo.h"
#include <cstdio>
#include <random>
using T=wii::SparseUndo;
int main(){
    std::mt19937 random(617);
    constexpr unsigned pages=1350*256/T::Page;
    T u{};
    for(bool adjacent:{false,true}) for(unsigned n:{8,16,24,32,36,40,48,56,64,72,80,88,96,104,112,120,128,136,144,152,160,176,192}) {
        unsigned failed[2]={};
        for(unsigned trial=0;trial<2000;++trial){
            bool seen[pages]={};
            unsigned ids[192]={};
            unsigned start=random()%(pages-n+1);
            for(unsigned i=0;i<n;++i){
                unsigned p=adjacent?start+i:random()%pages;
                while(seen[p]) p=random()%pages;
                seen[p]=true;
                ids[i]=p;
            }
            for(unsigned wide=0;wide<2;++wide){
                u.active=wide?unsigned(T::Wide):unsigned(T::Buckets);
                for(auto& v:u.buckets) v={0,0};
                for(unsigned i=0;i<n;++i) u.toggle(ids[i],true);
                unsigned left=n,before;
                do {
                    before=left;
                    for(unsigned i=0;i<u.active;++i) if(u.buckets[i].count==1) {
                        unsigned p=u.buckets[i].index;
                        if(p>=pages || !seen[p] || !left) return 2;
                        u.toggle(p,false);
                        --left;
                    }
                } while(left && left<before);
                if(left) ++failed[wide];
            }
        }
        std::printf("%u %u %u %u\n",unsigned(adjacent),n,failed[0],failed[1]);
    }
}
""")
        subprocess.run(["g++","-std=c++17","-O2","-Wall","-Iinclude",src,"-o",exe],check=True)
        lines=subprocess.check_output([exe],text=True).splitlines()
        return [dict(zip(("adjacent","pages","narrowFailures","wideFailures"),map(int,l.split()))) for l in lines]


if __name__=="__main__":
    print(json.dumps(dict(scope="Synthetic changed-page locations, 2000 trials per row per width. No time or storage limits.",rows=measure()),indent=2))
