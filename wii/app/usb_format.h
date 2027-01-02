#pragma once
#include <string.h>
// What is on a drive that libfat would not take: it knows FAT alone, behind a partition table of the old kind (MBR).
// `read`: one sector of the drive, or false. Nothing here writes.
namespace usbformat {
enum Kind { Unreadable, Fat, Ntfs, Exfat, Wbfs, Gpt, Other };
static Kind boot(const unsigned char* s) {
    if(!memcmp(s,"WBFS",4)) return Wbfs;
    if(!memcmp(s+3,"NTFS    ",8)) return Ntfs;
    if(!memcmp(s+3,"EXFAT   ",8)) return Exfat;
    return !memcmp(s+0x36,"FAT",3) || !memcmp(s+0x52,"FAT",3)?Fat:Other;
}
template<class Read> static Kind look(Read read,unsigned char* sector) {
    if(!read(0u,sector)) return Unreadable;
    Kind kind=boot(sector);
    if(kind!=Other || sector[510]!=0x55 || sector[511]!=0xaa) return kind;
    unsigned char table[64];
    memcpy(table,sector+446,sizeof table);
    for(const unsigned char* p=table;p<table+64;p+=16) {
        if(!p[4]) continue;
        if(p[4]==0xee) return Gpt;
        const unsigned at=p[8]|p[9]<<8|p[10]<<16|unsigned(p[11])<<24;
        if(!read(at,sector)) return Unreadable;
        const Kind found=boot(sector);
        if(found==Fat) return Fat;
        if(kind==Other) kind=found;      // the first that says what it is
    }
    return kind;
}
static const char* issue(Kind k) {
    return k==Ntfs?"The USB drive is NTFS. It has to be FAT32.":
           k==Exfat?"The USB drive is exFAT. It has to be FAT32.":
           k==Wbfs?"The USB drive is WBFS. It has to be FAT32.":
           k==Gpt?"The USB drive is GPT. It has to be MBR, with FAT32.":
           k==Other?"The USB drive's format is unknown. It has to be FAT32.":
           "The USB drive can't be read. Plug it in again.";
}
}
