// chat_crypto.cpp against the PC client's own ChatCrypto.cpp and Monocypher, both directions, random input.
#include "BrawlOnline/Online/ChatCrypto.h"
#include "Common/Random.h"
#include "wii/chat_crypto.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <random>
namespace CC=Online::ChatCrypto; namespace W=wii::chatcrypto;
static std::mt19937_64 rng(20261220);
namespace Common::Random { void Generate(void* p,size_t n) { memset(p,0,n); } }
static void fill(void* p,size_t n) { for(size_t i=0;i<n;++i) ((unsigned char*)p)[i]=(unsigned char)rng(); }
#define CHECK(x) do { if(!(x)) { printf("FAIL line %d: %s\n",__LINE__,#x); exit(1); } ++checks; } while(0)
static long checks;
static void hex(unsigned char* o,const char* h,unsigned n) { CHECK(strlen(h)==2*n && W::fromHex(o,h,2*n)); }
static std::string uid() { std::string s; for(int i=0;i<36;++i) s+=i==8||i==13||i==18||i==23?'-':"0123456789abcdef"[rng()%16]; return s; }
template<class A> static bool eq(const A& a,const unsigned char* b) { return !memcmp(a.data(),b,a.size()); }
int main(int argc,char** argv) {
    const int rounds=argc>1?atoi(argv[1]):1000; if(argc>2) rng.seed(atoi(argv[2]));
    // RFC 8032 7.1 through the PC's library and ours: seed -> public key (tests 1-3).
    const char* ed[3][2]={{"9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60","d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"},
        {"4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb","3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c"},
        {"c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7","fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025"}};
    unsigned char a[64],b[64],c[64],o[64];
    for(auto& v:ed) { hex(a,v[0],32); hex(b,v[1],32); W::identityPublic(o,a); CHECK(!memcmp(o,b,32)); }
    // RFC 7748 6.1
    hex(a,"77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a",32); hex(b,"8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a",32);
    W::groupPublic(o,a); CHECK(!memcmp(o,b,32));
    hex(a,"5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb",32); hex(b,"de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f",32);
    W::groupPublic(o,a); CHECK(!memcmp(o,b,32));
    for(int r=0;r<rounds;++r) {
        CC::Key32 seed,s1,s2; fill(seed.data(),32); fill(s1.data(),32); fill(s2.data(),32);
        CC::Identity id(seed); unsigned char pub[32]; W::identityPublic(pub,seed.data()); CHECK(eq(id.PublicKey(),pub));
        auto g1=CC::GroupKeyFromSecret(s1),g2=CC::GroupKeyFromSecret(s2); unsigned char x1[32],x2[32];
        W::groupPublic(x1,s1.data()); W::groupPublic(x2,s2.data()); CHECK(eq(g1.public_key,x1)); CHECK(eq(g2.public_key,x2));
        std::string g; for(int n=1+rng()%96;n--;) g+="ABCdef019._:+-"[rng()%14];
        const std::string from=uid(),to=uid();
        unsigned char sig[64]; W::signGroupKey(sig,seed.data(),pub,g.c_str(),x1); auto theirs=id.Sign(CC::KxSigMessage(g,g1.public_key)); CHECK(eq(theirs,sig));
        CHECK(W::verifyGroupKey(pub,sig,g.c_str(),x1)); sig[rng()%64]^=1<<rng()%8; CHECK(!W::verifyGroupKey(pub,sig,g.c_str(),x1));
        unsigned char k1[32],k2[32]; CHECK(W::pairKey(k1,s1.data(),x1,x2,g.c_str())); CHECK(W::pairKey(k2,s2.data(),x2,x1,g.c_str()));
        auto pk=CC::PairKey(g1,g2.public_key,g); CHECK(pk && eq(*pk,k1) && eq(*pk,k2));
        std::string text(r<300?r+1:1+rng()%300,0); fill(text.data(),text.size()); const unsigned long long seq=r&1?rng():r+1;
        unsigned char ms[64]; W::signMessage(ms,seed.data(),pub,g.c_str(),from.c_str(),seq,text.data(),text.size());
        auto pms=id.Sign(CC::MessageSigMessage(g,from,seq,text)); CHECK(eq(pms,ms));
        // theirs -> ours
        CC::Nonce24 nonce; fill(nonce.data(),24); const auto ad=CC::AssociatedData(g,from,to);
        auto box=CC::Seal(*pk,nonce,ad,CC::EncodePlaintext(seq,pms,text)); W::Opened op;
        CHECK(W::open(op,k2,g.c_str(),from.c_str(),to.c_str(),box.data(),box.size())==W::Open::Ok);
        CHECK(op.seq==seq && op.n==text.size() && !memcmp(op.text,text.data(),op.n) && eq(pms,op.sig)); CHECK(W::verifyMessage(pub,op.sig,g.c_str(),from.c_str(),op.seq,op.text,op.n));
        // ours -> theirs, the same bytes
        unsigned char mine[W::MaxBox]; const unsigned n=W::seal(mine,k1,nonce.data(),g.c_str(),from.c_str(),to.c_str(),seq,ms,text.data(),text.size());
        CHECK(n==box.size() && !memcmp(mine,box.data(),n));
        auto plain=CC::Open(*pk,ad,std::span(mine,n)); CHECK(plain); auto d=CC::DecodePlaintext(*plain); CHECK(d && d->seq==seq && d->text==text && CC::Verify(id.PublicKey(),d->signature,CC::MessageSigMessage(g,from,seq,text)));
        // one bit anywhere, a cut box, the wrong sender, reader or group
        auto bad=box; bad[rng()%bad.size()]^=1<<rng()%8; CHECK(W::open(op,k2,g.c_str(),from.c_str(),to.c_str(),bad.data(),bad.size())==W::Open::Box);
        CHECK(W::open(op,k2,g.c_str(),from.c_str(),to.c_str(),box.data(),rng()%box.size())==W::Open::Box);
        CHECK(W::open(op,k2,g.c_str(),to.c_str(),from.c_str(),box.data(),box.size())==W::Open::Box); CHECK(W::open(op,k2,(g+"x").substr(1).c_str(),from.c_str(),to.c_str(),box.data(),box.size())==W::Open::Box);
        // a correctly sealed but malformed inside: what DecodePlaintext says, we say
        std::vector<u8> in(1+rng()%472); fill(in.data(),in.size()); if(r&1) in[0]=1; auto odd=CC::Seal(*pk,nonce,ad,in); auto dp=CC::DecodePlaintext(in);
        CHECK(W::open(op,k2,g.c_str(),from.c_str(),to.c_str(),odd.data(),odd.size())==(dp?W::Open::Ok:W::Open::Plain)); if(dp) CHECK(op.seq==dp->seq && std::string(op.text,op.n)==dp->text);
        // random, low-order and non-canonical keys and signatures: the same verdict as the PC
        CC::Key32 rk; CC::Sig64 rs; fill(rk.data(),32); fill(rs.data(),64); if(r%4==0) { rk={}; rk[0]=rng()%3; rk[31]=rng()&128; } if(r%4==1) { rs={}; rs[0]=1; } if(r%4==2) { rs=pms; for(int i=32,cy=0;i<64;++i) { static const u8 L[32]={0xed,0xd3,0xf5,0x5c,0x1a,0x63,0x12,0x58,0xd6,0x9c,0xf7,0xa2,0xde,0xf9,0xde,0x14,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0x10}; cy+=rs[i]+L[i-32]; rs[i]=cy; cy>>=8; } rk=id.PublicKey(); }
        const bool pc=CC::Verify(rk,rs,CC::MessageSigMessage(g,from,seq,text)); CHECK(W::verifyMessage(rk.data(),rs.data(),g.c_str(),from.c_str(),seq,text.data(),text.size())==pc); if(r%4==2) CHECK(!pc);
        auto p2=CC::PairKey(g1,rk,g); unsigned char k3[32]; CHECK(W::pairKey(k3,s1.data(),x1,rk.data(),g.c_str())==p2.has_value()); if(p2) CHECK(eq(*p2,k3));
        char h[129]; W::toHex(h,ms,64); CHECK(CC::ToHex(pms)==h);
    }
    W::Random q{}; q.add("seed",4); unsigned char z[200],y[200]; q.take(z,200); W::Random q2{}; q2.add("seed",4); q2.take(y,200); CHECK(!memcmp(y,z,200)); q2.add("more",4); q.take(z,200); q2.take(y,200); CHECK(memcmp(y,z,200));
    printf("chat crypto: %d rounds against the PC's ChatCrypto.cpp, %ld checks passed\n",rounds,checks);
}
