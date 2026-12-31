#pragma once
// What the app found out about files on the card, kept in checked.bin, so that a start doesn't read 20 MB again to learn
// what the last one learned. An answer counts for as long as the file's size and time of change are the same. "Check for
// updates" forgets all of them and reads everything again.
namespace known {
struct Entry { uint32_t name,size,time; Byte value[32]; };
constexpr unsigned Room=24;
static struct { uint32_t magic,count; Entry entry[Room]; Byte sum[32]; } book;
constexpr uint32_t Magic=0x424f4b31;             // "BOK1"
static bool changed=false;
static uint32_t mix(uint32_t h,const void* data,unsigned n) {
    for(auto* p=(const Byte*)data;n--;++p) h=(h^*p)*16777619u;
    return h;
}
static bool sum(Byte* out) { return !mbedtls_sha256_ret((const Byte*)&book,offsetof(decltype(book),sum),out,0); }
static void forget() { memset(&book,0,sizeof book); book.magic=Magic; changed=true; }
// In the app's folder.
static void load() {
    Byte check[32];
    if(!readExact("checked.bin",(Byte*)&book,sizeof book) || book.magic!=Magic || book.count>Room || !sum(check) ||
       memcmp(check,book.sum,32)) forget();
    changed=false;
}
static void save() {
    if(!changed || !sum(book.sum)) return;
    changed=!writeExact("checked.bin",(const Byte*)&book,sizeof book);
}
// `about`: what the answer is to. False: the file isn't there.
static bool key(const char* path,uint32_t about,Entry& e) {
    struct stat st;
    if(stat(path,&st) || !S_ISREG(st.st_mode)) return false;
    e.name=mix(2166136261u^about,path,strlen(path));
    e.size=uint32_t(st.st_size);
    e.time=uint32_t(st.st_mtime);
    return true;
}
static bool find(Entry& e) {
    for(unsigned i=0;i<book.count;++i) {
        const Entry& old=book.entry[i];
        if(old.name!=e.name || old.size!=e.size || old.time!=e.time) continue;
        memcpy(e.value,old.value,32);
        return true;
    }
    return false;
}
static void keep(const Entry& e) {
    static unsigned oldest=0;
    unsigned at=0;
    while(at<book.count && book.entry[at].name!=e.name) ++at;
    if(at==Room) at=oldest++%Room;
    else if(at==book.count) ++book.count;
    book.entry[at]=e;
    changed=true;
}
}
