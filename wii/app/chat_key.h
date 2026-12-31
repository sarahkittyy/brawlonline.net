#pragma once
// plugins/bo-chat.bin for a player who linked before the PC tool made one (companion/wii_account.py ensure_chat):
// 0 "BWC1", 4 the chat identity's seed, 36 more random bytes, 68 CRC-32 of the first 68 bytes, big-endian.
// A good file is never touched. Without one the game makes an identity for the session, so nothing here is an error.
namespace chatkey {
static bool good(const Byte* k) {
    unsigned crc=~0u,any=0;
    for(unsigned i=0;i<68;++i) {
        crc^=k[i];
        for(unsigned j=0;j<8;++j) crc=crc>>1^(crc&1?0xedb88320u:0);
    }
    for(unsigned i=4;i<36;++i) any|=k[i];
    return !memcmp(k,"BWC1",4) && any && wire::load(k+68)==~crc;
}
static void clear(void* p,unsigned n) {
    auto b=(volatile Byte*)p;
    while(n--) *b++=0;
}
// The Wii has no random source a program can use. The play key is secret and from one (the accounts service); what
// it is mixed with is new each time: the clock to 1/60 of a microsecond before and after 64 reads of the card.
static bool random(const char* plugin,const wii::PlayerProfile& user,Byte* out) {
    struct { char key[256],uid[64]; uint64_t at[65],now; Byte seen[64]; unsigned part; } m;
    memset(&m,0,sizeof m);
    memcpy(m.key,user.key,sizeof m.key);
    memcpy(m.uid,user.uid,sizeof m.uid);
    m.now=uint64_t(time(nullptr));
    m.at[64]=gettime();
    FILE* f=fopen(plugin,"rb");
    if(!f) { clear(&m,sizeof m); return false; }
    setvbuf(f,nullptr,_IONBF,0);
    for(unsigned i=0;i<64;++i) {
        fseek(f,long(i)*7919,SEEK_SET);
        fread(m.seen+i,1,1,f);
        m.at[i]=gettime();
    }
    fclose(f);
    Byte key[32];
    bool ok=wire::mac((const Byte*)m.key,(const Byte*)&m,sizeof m,key);
    for(m.part=1;ok && m.part<=2;++m.part) ok=wire::mac(key,(const Byte*)&m.part,sizeof m.part,out+32*(m.part-1));
    clear(&m,sizeof m); clear(key,sizeof key);
    return ok;
}
static bool ensure(const char* drive,const wii::PlayerProfile& user) {
    char path[96],temp[96],plugin[96];
    snprintf(path,sizeof path,"%s:/Project+/pf/plugins/bo-chat.bin",drive);
    snprintf(temp,sizeof temp,"%s:/Project+/pf/plugins/bo-chat.new",drive);
    snprintf(plugin,sizeof plugin,"%s:/Project+/pf/plugins/PPOnline.rel",drive);
    Byte k[72],back[72];
    bool ok=readExact(path,k,sizeof k) && good(k);
    if(!ok) {
        memcpy(k,"BWC1",4);
        if(random(plugin,user,k+4)) {
            unsigned crc=~0u;
            for(unsigned i=0;i<68;++i) {
                crc^=k[i];
                for(unsigned j=0;j<8;++j) crc=crc>>1^(crc&1?0xedb88320u:0);
            }
            wire::store(k+68,~crc);
            // Written beside it and read back first, so that a pulled card leaves no half of a key.
            if(good(k) && writeExact(temp,k,sizeof k) && readExact(temp,back,sizeof back) && !memcmp(k,back,sizeof k)) {
                remove(path);
                ok=!rename(temp,path);
            }
            if(!ok) remove(temp);
        }
    }
    clear(k,sizeof k); clear(back,sizeof back);
    return ok;
}
}
