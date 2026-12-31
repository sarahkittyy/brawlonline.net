#include "wii/chat_crypto.h"
#include "wii/chat_mono.h"
namespace wii { namespace chatcrypto {
namespace {
// What is signed, hashed or authenticated: "label" 0 group 0 ... Bounded by the callers' own limits.
byte scratch[24+MaxGroup+1+UidBytes+1+8+MaxText];
unsigned used;
void put(const void* p,unsigned n) {
    for(unsigned i=0;i<n && used<sizeof scratch;++i) scratch[used++]=((const byte*)p)[i];
}
void zero() { const byte z=0; put(&z,1); }
void words(const char* s) { while(*s && used<sizeof scratch) scratch[used++]=byte(*s++); }
void start(const char* label,const char* group) { used=0; words(label); zero(); words(group); zero(); }
void kxMessage(const char* group,const byte kx[32]) { start("brawlonline-chat-kx-v1",group); put(kx,32); }
void le64(byte out[8],unsigned long long v) { for(unsigned i=0;i<8;++i) out[i]=byte(v>>(8*i)); }
void textMessage(const char* group,const char* from,unsigned long long seq,const char* text,unsigned n) {
    byte s[8];
    le64(s,seq);
    start("brawlonline-chat-msg-v1",group); put(from,UidBytes); zero(); put(s,8); put(text,n);
}
void boxData(const char* group,const char* from,const char* to) {
    start("brawlonline-chat-box-v1",group); put(from,UidBytes); zero(); put(to,UidBytes);
}
// XChaCha20-Poly1305 as crypto_aead_lock: block 0 of the stream keys the MAC, the text starts at block 1.
void subKeys(byte sub[32],byte auth[64],const byte key[32],const byte nonce[24]) {
    crypto_chacha20_h(sub,key,nonce);
    for(unsigned i=0;i<64;++i) auth[i]=0;
    chacha20_xor(auth,64,sub,nonce+16,0);
}
}
void wipe(void* data,unsigned n) { crypto_wipe(data,n); }
bool equal(const byte* a,const byte* b,unsigned n) { return verify(a,b,n)==0; }
void identityPublic(byte out[32],const byte seed[32]) { crypto_ed25519_public(out,seed); }
void groupPublic(byte out[32],const byte secret[32]) { crypto_x25519_public_key(out,secret); }
void signGroupKey(byte sig[64],const byte seed[32],const byte pub[32],const char* group,const byte kx[32]) {
    kxMessage(group,kx);
    crypto_ed25519_sign(sig,seed,pub,scratch,used);
}
bool verifyGroupKey(const byte pub[32],const byte sig[64],const char* group,const byte kx[32]) {
    kxMessage(group,kx);
    return crypto_ed25519_check(sig,pub,scratch,used)==0;
}
bool pairKey(byte out[32],const byte secret[32],const byte own[32],const byte theirs[32],const char* group) {
    byte shared[32],any=0;
    crypto_x25519(shared,secret,theirs);
    for(unsigned i=0;i<32;++i) any|=shared[i];
    if(any) {
        int order=0;                                                  // both are public
        for(unsigned i=0;i<32 && !order;++i) order=int(own[i])-int(theirs[i]);
        start("brawlonline-chat-key-v1",group);
        put(shared,32); put(order<0?own:theirs,32); put(order<0?theirs:own,32);
        blake2b_256(out,scratch,used);
        wipe(scratch,sizeof scratch);
    }
    wipe(shared,32);
    return any!=0;
}
void signMessage(byte sig[64],const byte seed[32],const byte pub[32],const char* group,const char* from,
    unsigned long long seq,const char* text,unsigned n) {
    textMessage(group,from,seq,text,n>MaxText?MaxText:n);
    crypto_ed25519_sign(sig,seed,pub,scratch,used);
}
bool verifyMessage(const byte pub[32],const byte sig[64],const char* group,const char* from,
    unsigned long long seq,const char* text,unsigned n) {
    if(n>MaxText) return false;
    textMessage(group,from,seq,text,n);
    return crypto_ed25519_check(sig,pub,scratch,used)==0;
}
unsigned seal(byte box[MaxBox],const byte key[32],const byte nonce[24],const char* group,const char* from,
    const char* to,unsigned long long seq,const byte sig[64],const char* text,unsigned n) {
    if(!n || n>MaxText) return 0;
    byte sub[32],auth[64],*p=box+BoxOverhead;
    for(unsigned i=0;i<24;++i) box[i]=nonce[i];
    p[0]=1; le64(p+1,seq);
    for(unsigned i=0;i<64;++i) p[9+i]=sig[i];
    for(unsigned i=0;i<n;++i) p[PlainHeader+i]=byte(text[i]);
    const unsigned size=PlainHeader+n;
    subKeys(sub,auth,key,nonce);
    chacha20_xor(p,size,sub,nonce+16,1);
    boxData(group,from,to);
    lock_auth(box+24,auth,scratch,used,p,size);
    wipe(sub,32); wipe(auth,64);
    return BoxOverhead+size;
}
Open open(Opened& out,const byte key[32],const char* group,const char* from,const char* to,const byte* box,unsigned n) {
    out.n=0; out.text[0]=0;
    if(n<=BoxOverhead || n>MaxBox) return Open::Box;
    static byte plain[MaxBox-BoxOverhead];
    const unsigned size=n-BoxOverhead;
    byte sub[32],auth[64],mac[16];
    subKeys(sub,auth,key,box);
    boxData(group,from,to);
    lock_auth(mac,auth,scratch,used,box+BoxOverhead,size);
    Open result=Open::Box;
    if(equal(mac,box+24,16)) {
        for(unsigned i=0;i<size;++i) plain[i]=box[BoxOverhead+i];
        chacha20_xor(plain,size,sub,box+16,1);
        result=Open::Plain;
        if(size>PlainHeader && size<=MaxPlain && plain[0]==1) {
            out.seq=0;
            for(unsigned i=0;i<8;++i) out.seq|=(unsigned long long)plain[1+i]<<(8*i);
            for(unsigned i=0;i<64;++i) out.sig[i]=plain[9+i];
            out.n=size-PlainHeader;
            for(unsigned i=0;i<out.n;++i) out.text[i]=char(plain[PlainHeader+i]);
            out.text[out.n]=0;
            result=Open::Ok;
        }
    }
    wipe(sub,32); wipe(auth,64);
    return result;
}
void toHex(char* out,const byte* bytes,unsigned n) {
    for(unsigned i=0;i<2*n;++i) { const unsigned v=bytes[i/2]>>(i&1?0:4)&15; out[i]=char(v<10?'0'+v:'a'+v-10); }
    out[2*n]=0;
}
bool fromHex(byte* out,const char* hex,unsigned digits) {
    if(digits&1) return false;
    for(unsigned i=0;i<digits;++i) {
        const char c=hex[i];
        int v=c>='0'&&c<='9' ? c-'0' : c>='a'&&c<='f' ? c-'a'+10 : c>='A'&&c<='F' ? c-'A'+10 : -1;
        if(v<0) return false;
        out[i/2]=byte(i&1 ? out[i/2]|v : v<<4);
    }
    return true;
}
void Random::add(const void* data,unsigned n) {
    byte block[32+64];
    const byte* p=(const byte*)data;
    do {
        const unsigned k=n<64?n:64;
        for(unsigned i=0;i<32;++i) block[i]=state[i];
        for(unsigned i=0;i<k;++i) block[32+i]=p[i];
        blake2b_256(state,block,32+k);
        p+=k; n-=k;
    } while(n);
    wipe(block,sizeof block);
}
void Random::take(byte* out,unsigned n) {
    byte block[33];
    while(n) {
        for(unsigned i=0;i<32;++i) block[i]=state[i];
        byte part[32];
        block[32]=1; blake2b_256(part,block,33);
        block[32]=2; blake2b_256(state,block,33);
        const unsigned k=n<32?n:32;
        for(unsigned i=0;i<k;++i) out[i]=part[i];
        out+=k; n-=k; ++count;
        wipe(part,32);
    }
    wipe(block,sizeof block);
}
} }
