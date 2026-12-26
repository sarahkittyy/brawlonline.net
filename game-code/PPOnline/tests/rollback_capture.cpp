// Exercise rollback bookkeeping on corrected controller captures from
// Sarahkittyy's desktop. The state below is a checksum, never a fighter.
#include "wii/rollback.h"
#include <array>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <fstream>
#include <random>
#include <vector>
using namespace wii;
using Frame=std::array<unsigned char,128>;
struct State {
    uint64_t hash=14695981039346656037ull;
    int next=0;
    void step(int f,const unsigned char* a,const unsigned char* b) {
        assert(f==next++);
        for(auto pad:{a,b}) for(unsigned i=0;i<64;++i)
            hash=(hash^pad[i])*1099511628211ull;
    }
};
static State current,saved[Prediction::Window];
static int shown;
bool capture(void*,int i,int f) {
    assert(current.next==f);
    saved[i]=current;
    return true;
}
bool restore(void*,int i,int f) {
    assert(saved[i].next==f);
    current=saved[i];
    return true;
}
bool run(void*,int f,const unsigned char* a,const unsigned char* b,bool replay) {
    if(!replay) assert(shown++==f);
    current.step(f,a,b);
    return true;
}
int main(int argc,char** argv) {
    assert(argc==2);
    std::ifstream file(argv[1],std::ios::binary);
    Frame frame;
    std::vector<Frame> pads;
    while(file.read(reinterpret_cast<char*>(frame.data()),128)) pads.push_back(frame);
    assert(file.eof() && !file.gcount() && pads.size()>=360);
    const int count=int(pads.size());
    unsigned stalls=0,corrected=0,replayed=0,depth=0;
    for(int scenario=0;scenario<512;++scenario) {
        const int local=64*(scenario&1),remote=64-local;
        int limit=(scenario/2)%16,accuracy=(scenario/32)%4;
        std::mt19937 random(1000+scenario);
        current={}; shown=0;
        Rollback rollback{};
        assert(rollback.begin({nullptr,capture,restore,run}));
        State truth{};
        std::vector<int> due(count);
        for(int f=0;f<count;++f) {
            truth.step(f,pads[f].data()+local,pads[f].data()+remote);
            due[f]=f+int(random()%(limit+1));
            if(scenario>=128 && (f%103==7 || f%103==8)) due[f]+=scenario/64;
        }
        int head=0;
        for(int clock=0;head<count && clock<count+100;++clock) {
            while(head<rollback.next && due[head]<=clock) {
                assert(rollback.accept(head,pads[head].data()+remote));
                ++head;
            }
            int f=rollback.next;
            if(f>=count) continue;
            auto pad=pads[f].data();
            if(f==head && due[f]<=clock) {
                assert(rollback.known(pad+local,pad+remote));
                ++head;
            } else {
                if(accuracy && f && random()%4<unsigned(accuracy))
                    rollback.remote.suggest(f,clock,pads[f-(random()%5==0)].data()+remote);
                if(!rollback.advance(pad+local)) assert(!rollback.fault && f-head==Prediction::Window);
            }
        }
        assert(head==count && current.next==count && shown==count);
        assert(current.hash==truth.hash && !rollback.fault);
        stalls+=rollback.stalls;
        corrected+=rollback.corrections;
        replayed+=rollback.replayed;
        if(depth<rollback.maxDepth) depth=rollback.maxDepth;
    }
    assert(stalls && corrected && replayed && depth==Prediction::Window);
    printf("PASS 512 scenarios x %d captured frames, %u corrections, %u replay steps, %u stalls, max depth %u\n",count,corrected,replayed,stalls,depth);
}
