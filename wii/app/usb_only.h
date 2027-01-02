#pragma once
// Everything on one USB drive, no SD card. Project+'s loader.dol reads Project+ from the SD card only. Seimy's USB build of
// it is the same file but for 256 bytes (usb-only/scripts/patch_loader.py of the port), so the app makes it from the one that
// is on the drive, as its own loader.dol, and game.h then puts the USB reader's codes in place. Both are checked by hash.
// A drive's files copied to an SD card get Project+'s own back.
namespace usbonly {
struct Part { unsigned at,size; const Byte* bytes; };
static const Byte at91c60[]={0x60,0x00,0x00,0x00};   // -sdmode=1 (the disc) also when it was started from USB
static const Byte at91cbf[]={0x0e};   // the codespath from behind its "usb"
static const Byte at91cca[]={0x95,0x10};   // ... with the first text below
static const Byte at91cea[]={0x95,0x30};   // ... and the second
static const Byte atcf4a0[]={0x48,0x12,0xa4,0x29};   // before it looks for the codes: the first function below
static const Byte atd1a68[]={0x60,0x00,0x00,0x00};   // /dev/usb2 stays open: the game reads through it
// "usb1%s/launcher/" and "usb1%s/", its own name for the drive's first partition
static const Byte at1f960a[]={
    0x00,0x00,0x00,0x00,0x00,0x00,0x75,0x73,0x62,0x31,0x25,0x73,0x2f,0x6c,0x61,0x75,0x6e,0x63,0x68,0x65,
    0x72,0x2f,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x75,0x73,
    0x62,0x31,0x25,0x73,0x2f,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00};
// with the disc: USB is mounted too. Then the second function
static const Byte at1f98c6[]={
    0x00,0x00,0x94,0x21,0xff,0x70,0x7c,0x08,0x02,0xa6,0x90,0x01,0x00,0x94,0xbc,0x61,0x00,0x08,0x60,0x00,
    0x00,0x00,0x48,0x00,0x04,0xc1,0x3d,0x20,0x80,0xd6,0xa9,0x29,0x05,0x12,0x2c,0x09,0x00,0x01,0x40,0x82,
    0x00,0x10,0x4b,0xea,0x4a,0x0d,0x38,0x80,0x00,0x00,0x4b,0xea,0x4e,0xa5,0xb8,0x61,0x00,0x08,0x80,0x01,
    0x00,0x94,0x7c,0x08,0x03,0xa6,0x38,0x21,0x00,0x90,0x4c,0xc6,0x31,0x82,0x4b,0xec,0x5b,0x5c,0x00,0x00,
    0x00,0x00,0x00,0x00};
// opens /dev/usb2 and leaves its number for the game at 0x80002ff0 (usb_gct.h)
static const Byte at1f9d9b[]={
    0x00,0x7c,0x08,0x02,0xa6,0x94,0x21,0xff,0xf0,0x90,0x01,0x00,0x14,0x38,0x60,0x00,0x00,0x4b,0xed,0x7e,
    0x19,0x3d,0x40,0x80,0xd3,0x81,0x4a,0xb3,0xe8,0x3d,0x20,0x80,0x00,0x3d,0x60,0x55,0x53,0x61,0x6b,0x42,
    0x32,0x91,0x69,0x2f,0xf0,0x91,0x49,0x2f,0xf4,0x39,0x89,0x2f,0xf0,0x7c,0x00,0x60,0xac,0x7c,0x00,0x04,
    0xac,0x80,0x01,0x00,0x14,0x7c,0x08,0x03,0xa6,0x38,0x21,0x00,0x10,0x4e,0x80,0x00,0x20,0x00};
static const Part parts[]={{0x91c60,sizeof at91c60,at91c60},
    {0x91cbf,sizeof at91cbf,at91cbf},
    {0x91cca,sizeof at91cca,at91cca},
    {0x91cea,sizeof at91cea,at91cea},
    {0xcf4a0,sizeof atcf4a0,atcf4a0},
    {0xd1a68,sizeof atd1a68,atd1a68},
    {0x1f960a,sizeof at1f960a,at1f960a},
    {0x1f98c6,sizeof at1f98c6,at1f98c6},
    {0x1f9d9b,sizeof at1f9d9b,at1f9d9b}};
// Where the codes built in for USB (usb_gct_prefix.h) leave Project+'s SD driver alone: what Project+ has there.
static const struct { unsigned at; Byte bytes[4]; } sdDriver[]={{26976,{0xc2,0x3e,0xee,0x18}},{27264,{0x04,0x3e,0xea,0x20}},{27272,{0x04,0x3e,0xec,0x1c}},{27328,{0x04,0x3e,0xeb,0x6c}},{27336,{0x04,0x3e,0xed,0x68}}};
static const char *const source="sd:/apps/project+/loader.dol",*const own="sd:/apps/brawl-wii-check/loader.dol",
                  *const fresh="sd:/apps/brawl-wii-check/loader.tmp",*const pack="sd:/Project+/pf/system/common2.pac";
static const char *issue=nullptr;                // why Project+ on this USB drive can't start
static bool make() {
    FILE *in=fopen(source,"rb"),*out=in?fopen(fresh,"wb"):nullptr;
    alignas(32) static Byte chunk[32768];
    bool ok=out;
    for(unsigned at=0;ok;) {
        const unsigned n=fread(chunk,1,sizeof chunk,in);
        if(!n) { ok=!ferror(in); break; }
        for(const Part& p:parts) for(unsigned i=0;i<p.size;++i)
            if(p.at+i>=at && p.at+i<at+n) chunk[p.at+i-at]=p.bytes[i];
        ok=fwrite(chunk,1,n,out)==n;
        at+=n;
    }
    if(in) fclose(in);
    if(out && (fflush(out) || fsync(fileno(out)))) ok=false;
    if(out && fclose(out)) ok=false;
    return ok && matches(fresh,loaderUsb);
}
// `wanted`: play Project+ from this drive. True: it was just set up.
static bool setUp(bool wanted) {
    issue=nullptr;
    if(!usbAsSd || !wanted || !exists(pack) || !exists(source) || (exists(own) && same(own,loaderUsb))) return false;
    if(!same(source,loader321)) { issue="Project+ on the USB drive is not v3.2.1."; return false; }
    remove(fresh);
    if(make() && (!exists(own) || !remove(own)) && !rename(fresh,own)) return true;
    remove(fresh);
    issue="Could not set up Project+ on USB. Check its free space.";
    return false;
}
// The drive's files on an SD card. True: Project+'s own loader and codes are back.
static bool leave() {
    if(usbAsSd || !exists(own) || !same(own,loaderUsb) || !exists(source) || !same(source,loader321)) return false;
    const char *gct="sd:/Project+/RSBE01.GCT",*tmp="sd:/Project+/RSBE01.tmp";
    if(!same(gct,gct321)) {
        static const Byte end[8]={0xf0};
        Byte *codes=!exists(gct) || knownUsbGct(gct)?(Byte*)malloc(usbGctPrefix+sizeof end):nullptr;
        if(!codes) return false;
        memcpy(codes,usbGctCodes,usbGctPrefix);
        for(const auto& d:sdDriver) memcpy(codes+d.at,d.bytes,4);
        memcpy(codes+usbGctPrefix,end,sizeof end);
        remove(tmp);
        const bool ok=writeExact(tmp,codes,usbGctPrefix+sizeof end) && matches(tmp,gct321);
        free(codes);
        if(!ok) { remove(tmp); return false; }
        if((exists(gct) && remove(gct)) || rename(tmp,gct)) return false;
    }
    return !remove(own);                         // last: until then the next start tries again
}
}
