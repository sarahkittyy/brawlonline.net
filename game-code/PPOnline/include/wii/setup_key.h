#pragma once
// The fixed part of the PC client's SetupKey (GameplaySession.cpp): what both machines hash before a
// match may start. `key` is the 133 bytes of a free-for-all without stock control; a team battle
// has each port's team after its four bytes, stock control each port's stock count after the rule.
namespace wii {
struct SetupKey {
    using Byte=unsigned char;
    enum : unsigned { Most=145 };
    // (No lambda here: this compiler crashes on one inside a header's member function.)
    static void take(Byte* out,unsigned& n,const Byte* from,unsigned count) { while(count--) out[n++]=*from++; }
    static unsigned write(const Byte* key,const Byte* mm,bool stockControl,Byte* out) {
        unsigned n=0;
        take(out,n,key,32);
        for(unsigned i=0;i<4;++i) {
            take(out,n,key+32+4*i,4);
            if(mm[0x13]) out[n++]=mm[0x98+0x5c*i+0x0b];
        }
        take(out,n,key+48,68);
        if(stockControl) for(unsigned i=0;i<4;++i) take(out,n,mm+0x98+0x5c*i+0x26,2);
        take(out,n,key+116,17);
        return n;
    }
};
}
