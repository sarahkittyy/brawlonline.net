// Separate release domain for the Project+ Wii 3.2.1 plugin.
static const char *live="sd:/Project+/pf/plugins/PPOnline.rel";
static const char *pending="game.new";
static const char *active="game.bwg";
static const char *backup="prior.bwg";
static bool exists(const char* path) { return access(path,F_OK)==0; }
static bool digestOf(const char* file,Byte* digest) {
    FILE* f=fopen(file,"rb");
    if(!f) return false;
    alignas(32) static Byte chunk[32768];        // (one thread at a time looks at files)
    setvbuf(f,nullptr,_IONBF,0);
    mbedtls_sha256_context ctx;
    mbedtls_sha256_init(&ctx);
    bool ok=!mbedtls_sha256_starts_ret(&ctx,0);
    while(ok) {
        auto n=fread(chunk,1,sizeof chunk,f);
        if(!n) break;
        ok=!mbedtls_sha256_update_ret(&ctx,chunk,n);
    }
    ok=ok && feof(f) && !ferror(f) && !mbedtls_sha256_finish_ret(&ctx,digest);
    mbedtls_sha256_free(&ctx);
    fclose(f);
    return ok;
}
static bool matches(const char* file,const Byte* expected) {
    Byte digest[32];
    return digestOf(file,digest) && !memcmp(digest,expected,32);
}
#include "known.h"
// The same for a file that was not just written: from known.h when the file is as it was.
static bool same(const char* file,const Byte* expected) {
    known::Entry e;
    if(!known::key(file,0,e)) return false;
    if(!known::find(e)) {
        if(!digestOf(file,e.value)) return false;
        known::keep(e);
    }
    return !memcmp(e.value,expected,32);
}
#include "launcher_pins.h"
#include "usb_gct.h"
// Project+ 3.2.1's loader.dol and RSBE01.GCT, and the loader for everything on USB (usb_only.h).
static const Byte loader321[]={0x2e,0x03,0xaf,0xac,0x0c,0x83,0x28,0x96,0x60,0xf6,0xd3,0xc2,0x5b,0xa3,0x2b,0x1f,
        0xc0,0xc1,0xc8,0x3a,0xad,0xaf,0x37,0x8e,0x3b,0x88,0xa1,0x82,0xd7,0x4e,0x9e,0xdd};
static const Byte loaderUsb[]={0x3f,0x14,0xeb,0x50,0x7e,0x0b,0x23,0x65,0x47,0xa4,0xd2,0x61,0xce,0x63,0x3c,0x7d,0x61,0xac,0x35,0x8b,0xec,0x48,0x6c,0x5b,0x4c,0x20,0x3d,0x37,0x16,0xfa,0x3c,0xc4};
static const Byte gct321[]={189,62,207,243,31,110,68,233,77,25,29,216,214,228,234,140,21,115,98,52,240,56,135,43,96,189,247,200,29,191,229,37};
static bool integratedLoader(bool usb) {
    return same("sd:/apps/brawl-wii-check/loader.dol",usb?loaderUsb:loader321);
}
// v31: replace the USB-only package's RSBE01.GCT (USB driver that accepted failed d2x sector reads)
// with the fixed one, only when the file is exactly the old package GCT. Writes a temp copy, checks
// it, keeps the old file as RSBE01.v30, then renames. Returns true when the fixed GCT is in place.
// The v31 USB GCT (68803b76): v36 replaces its driver tail (partition-aware driver).
static const Byte v31Gct[]={0x68,0x80,0x3b,0x76,0xf9,0x17,0x5a,0x74,0xf2,0xe7,0xed,0x56,0x1e,0x50,0x9c,0x05,
    0xe3,0xe4,0x10,0x93,0x4b,0x32,0xa2,0x5c,0x59,0x3e,0xce,0xec,0x0e,0xe1,0x30,0xf1};
// The v36 USB GCT (f61e336a): v37 makes game-side USB writes no-ops.
static const Byte v36Gct[]={0xf6,0x1e,0x33,0x6a,0xdf,0x6f,0x3f,0xbf,0xc0,0x98,0x70,0xbc,0xaa,0xc5,0x20,0xa7,0x44,0xeb,0x05,0xbd,0xa5,0x2b,0xcf,0x1a,0xd1,0x20,0xbc,0xc3,0x77,0x3c,0x42,0xd1};
// The v37 USB GCT (d0debe3a): v38 adds read retries and on-screen USB errors.
static const Byte v37Gct[]={0xd0,0xde,0xbe,0x3a,0xa6,0x6c,0x86,0x79,0x65,0xe8,0x5f,0x25,0x66,0xf2,0x1c,0xf5,0x36,0x7d,0x21,0xd4,0xf9,0xc9,0x22,0x6b,0x8b,0x35,0x5f,0x52,0xa8,0xf3,0xe3,0xae};
// The v38 USB GCT (61e8f0bd): v39 adds the disc slot light during USB reads.
static const Byte v38Gct[]={0x61,0xe8,0xf0,0xbd,0x74,0xa5,0x69,0xbf,0xd5,0x17,0xa3,0xb0,0xfa,0x5c,0x16,0x69,0x02,0x56,0x7d,0xe5,0x04,0x2f,0x90,0x89,0xe6,0x87,0xbf,0x0b,0x35,0xc9,0x74,0x23};
// The v39 USB GCT (6a236720): v40 blinks the slot light at mount and reads 4 KiB at a time.
static const Byte v39Gct[]={0x6a,0x23,0x67,0x20,0x99,0x5d,0xc8,0xc1,0x4c,0x03,0xdf,0xa7,0x75,0x5b,0x0e,0x79,0xcd,0x82,0xae,0x28,0xa1,0xc6,0x3b,0x84,0x00,0x33,0xcf,0xef,0x26,0xe4,0x7a,0xdd};
// v40 USB driver, prior to isolated IOS inputs and bounded waits.
static const Byte v40Gct[]={0xd4,0x87,0x82,0xe2,0xaa,0x8f,0xad,0x3f,0x98,0xc7,0x45,0x38,0xe0,0xe4,0xc5,0x09,0x2a,0x43,0x8e,0xca,0x4d,0x58,0x88,0x2a,0xe2,0xe4,0x50,0x50,0x2b,0x07,0x60,0x7d};
static const Byte v41Gct[]={0x5f,0x2d,0xdc,0xb7,0x74,0x44,0x5a,0x79,0x99,0x54,0x92,0xd1,0xf4,0x41,0xad,0xcd,0x22,0xc4,0x7d,0x74,0xa5,0x78,0x14,0x3c,0xe1,0x8e,0x5b,0xfb,0xcd,0x6b,0xfb,0x03};
static bool knownUsbGct(const char *gct) {
    static const Byte oldGct[]={0x3e,0x66,0xdc,0xbd,0x86,0x68,0xf0,0x18,0x39,0x07,0x3d,0x32,0x89,0x0c,0x21,0xbb,
        0x81,0xf2,0x9b,0x90,0x84,0x07,0x7b,0xb1,0x86,0x29,0xca,0xd4,0xf9,0xa5,0x20,0x34};
    return same(gct,usbGctSha) || same(gct,oldGct) || same(gct,v31Gct) || same(gct,v36Gct) || same(gct,v37Gct) || same(gct,v38Gct) || same(gct,v39Gct) || same(gct,v40Gct) || same(gct,v41Gct);
}
static bool upgradeUsbGct() {
    const char *gct="sd:/Project+/RSBE01.GCT",*tmp="sd:/Project+/RSBE01.tmp",*old="sd:/Project+/RSBE01.v30";
    if(!usbAsSd || same(gct,usbGctSha) || !knownUsbGct(gct)) return false;
    remove(tmp);
    // Same Project+ codes, new driver tail: copy the prefix from the installed file.
    static Byte fixed[usbGctPrefix+sizeof usbGctTail];
    FILE *in=fopen(gct,"rb");
    bool ok=in && fread(fixed,1,usbGctPrefix,in)==usbGctPrefix;
    if(in) fclose(in);
    if(!ok) return false;
    memcpy(fixed+usbGctPrefix,usbGctTail,sizeof usbGctTail);
    if(!writeExact(tmp,fixed,sizeof fixed) || !matches(tmp,usbGctSha)) {remove(tmp);return false;}
    remove(old);
    if(rename(gct,old)) {remove(tmp);return false;}
    if(rename(tmp,gct)) {rename(old,gct);return false;}
    return matches(gct,usbGctSha);
}
#include "usb_gct_prefix.h"
static_assert(usbGctPrefix+sizeof usbGctTail<=0x80580000u-0x80566528u,"USB GCT exceeds loader space");
static_assert(sizeof usbGctCodes==usbGctPrefix,"USB GCT prefix size");
// v36: on a USB-only setup with the integrated loader, any other RSBE01.GCT (a lab variant, a
// damaged copy) means Project+ runs vanilla or hangs. Write the exact shipped GCT, verified by
// hash, and keep the replaced file as RSBE01.lab. Returns true when a file was replaced.
static bool restoreUsbGct() {
    const char *gct="sd:/Project+/RSBE01.GCT",*tmp="sd:/Project+/RSBE01.tmp",*lab="sd:/Project+/RSBE01.lab";
    struct stat st;
    if(!usbAsSd || !exists("sd:/apps/brawl-wii-check/loader.dol") ||
       stat("sd:/Project+",&st)!=0 || !S_ISDIR(st.st_mode)) return false;
    if(same(gct,usbGctSha)) return false;
    static Byte fixed[usbGctPrefix+sizeof usbGctTail];
    memcpy(fixed,usbGctCodes,usbGctPrefix);
    memcpy(fixed+usbGctPrefix,usbGctTail,sizeof usbGctTail);
    remove(tmp);
    if(!writeExact(tmp,fixed,sizeof fixed) || !matches(tmp,usbGctSha)) {remove(tmp);return false;}
    if(exists(gct)) {
        remove(lab);
        if(rename(gct,lab)) {remove(tmp);return false;}
    }
    if(rename(tmp,gct)) {rename(lab,gct);return false;}
    return matches(gct,usbGctSha);
}
static bool compatible() {
    static const Byte boot[]={204,244,43,153,220,45,37,183,177,136,134,195,132,52,65,196,168,254,210,39,36,76,192,226,134,12,205,208,135,77,78,8};
    static const Byte usbBoot[]={35,126,135,237,47,183,123,195,115,116,128,209,159,135,116,67,32,10,213,69,189,156,45,147,24,199,84,247,88,223,93,60}, usbCode[]={62,102,220,189,134,104,240,24,57,7,61,50,137,12,33,187,129,242,155,144,132,7,123,177,134,41,202,212,249,165,32,52};
    if(exists("sd:/Project+/NETPLAY.GCT") || exists("sd:/Project+/pf/plugins/bo-test.bin")) return false;
    // A bundled loader wins at launch, so never validate it via an unrelated boot.dol.
    if(exists("sd:/apps/brawl-wii-check/loader.dol"))
        return (usbAsSd?knownUsbGct("sd:/Project+/RSBE01.GCT"):
                same("sd:/Project+/RSBE01.GCT",gct321)) && integratedLoader(usbAsSd);
    return usbAsSd ? (same("sd:/apps/project+/boot.dol",usbBoot) &&
                      (same("sd:/Project+/RSBE01.GCT",usbCode) || same("sd:/Project+/RSBE01.GCT",usbGctSha))) :
                     ((same("sd:/apps/project+/boot.dol",boot) || same("sd:/apps/project+/boot.dol",guard::fixed)) &&
                      same("sd:/Project+/RSBE01.GCT",gct321));
}
// Whether a file is exactly these bytes.
static bool holds(const char* path,const Byte* bytes,unsigned n) {
    FILE* f=fopen(path,"rb");
    if(!f) return false;
    alignas(32) static Byte chunk[32768];
    setvbuf(f,nullptr,_IONBF,0);
    unsigned at=0;
    bool ok=true;
    while(ok) {
        const unsigned got=fread(chunk,1,sizeof chunk,f);
        if(!got) break;
        ok=got<=n-at && !memcmp(chunk,bytes+at,got);
        at+=got;
    }
    ok=ok && at==n && !ferror(f);
    fclose(f);
    return ok;
}
// Only a signed receipt whose payload matches the installed REL proves ownership.
static unsigned receipt(const char* name,const char* compare) {
    FILE* f=fopen(name,"rb");
    if(!f) return 0;
    auto size=fread(reply,1,sizeof reply,f);
    bool ok=feof(f) && !ferror(f);
    if(size==sizeof reply) ok=fgetc(f)==EOF && !ferror(f);
    fclose(f);
    if(!ok || size<52 || memcmp(reply,"BWR1",4) ||
       !wire::signedBuild(reply,size-52,0,true)) return 0;
    if(compare && !holds(compare,reply+84,size-116)) return 0;
    return wire::load(reply+4);
}
static bool finishGame() {
    if(exists(active)) {
        if(exists(backup) && remove(backup)) return false;
        if(rename(active,backup)) return false;
    }
    return rename(pending,active)==0;
}
static bool gameMissing(const char* path) {
    struct stat st;
    return stat(path,&st)!=0 && errno==ENOENT;
}
static bool restorePrior() {
    if(!receipt(active,"prior.bin") || !gameMissing(live)) return false;
    return !rename("prior.bin",live) && receipt(active,live);
}
static unsigned gameVersion() {
    if(!gameMissing(pending)) {
        if(exists(live) && receipt(pending,live)) {
            if(!finishGame()) return ~0u;
        } else {
            // A power cut can leave the live slot empty after the first rename.
            // Preserve ambiguous transactions and never promote arbitrary bytes.
            if(gameMissing(live)) {
                if(!gameMissing(active)) {
                    if(!restorePrior()) return ~0u;
                } else if(!gameMissing("prior.bin")) return ~0u;
            } else if(!receipt(active,live)) return ~0u;
            if(remove(pending)) return ~0u;
        }
    }
    if(gameMissing(live)) return gameMissing(active)?0:~0u;
    // The answer is about both files.
    known::Entry e,signature;
    const bool files=known::key(live,1,e) && known::key(active,1,signature);
    if(files) {
        e.time=known::mix(e.time,&signature,offsetof(known::Entry,value));
        if(known::find(e)) return wire::load(e.value);
    }
    const unsigned v=receipt(active,live);
    if(!v) return ~0u;
    if(files) { memset(e.value,0,sizeof e.value); wire::store(e.value,v); known::keep(e); }
    return v;
}
static bool installGame(unsigned n,unsigned current) {
    if(!wire::signedBuild(reply,n,current,true) ||
       !writeExact(pending,reply,n+52) || !receipt(pending,nullptr)) return false;
    if(!writeExact("game.tmp",reply+84,n-64) ||
       !readExact("game.tmp",reply+84,n-64) || !wire::signedBuild(reply,n,current,true)) return false;
    if(current) {
        // Staging overwrote reply. Recheck ownership immediately before moving files.
        if(receipt(active,live)!=current) return false;
        // The plugin before that one. The one in use was just checked, so it isn't needed, whole or not.
        if(!gameMissing("prior.bin") && remove("prior.bin")) return false;
        if(rename(live,"prior.bin")) return false;
    } else if(!gameMissing(live)) return false;
    if(rename("game.tmp",live)) {
        if(current) restorePrior();
        return false;
    }
    if(!receipt(pending,live)) {
        remove("bad.bin");
        if(rename(live,"bad.bin")) return false;
        if(current) restorePrior();
        return false;
    }
    return finishGame() && writeExact("game.ver",reply+4,4);
}
