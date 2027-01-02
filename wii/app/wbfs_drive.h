#pragma once
#include <string.h>
// Brawl on a USB drive formatted as WBFS, as Wii Backup Manager and older USB loaders make them: no folders and files, but a
// table of games, each known by its disc ID. Project+'s loader plays from one by itself; only this app has to find the game
// there. The loader takes the first WBFS partition of a drive, wherever in the table it is, and then looks at nothing else: not
// at a second one, nor at the files of a FAT32 partition beside it. So this does the same.
// `read`: one sector of the drive, or false. Nothing here writes.
namespace wbfsdrive {
struct Found {
    bool there=false;        // the drive has such a partition
    bool us=false;           // with the US Brawl, whose disc reads
    bool region=false;       // a Brawl of another region is there
    bool broken=false;       // the partition or its Brawl doesn't read
    unsigned start=0,games=0;
};
static unsigned le32(const unsigned char* p) { return unsigned(p[3])<<24|p[2]<<16|p[1]<<8|p[0]; }
// The head's sector has a byte for each place a game can have. Then come the places: a copy of the disc's first 256 bytes, and
// where on the partition each piece of the disc is.
template<class Read> static void games(Read read,unsigned sectorSize,unsigned char* sector,Found& f) {
    const unsigned hd=sector[8],piece=sector[9];
    if(hd<9 || hd>12 || 1u<<hd!=sectorSize || piece<15 || piece>26) { f.broken=true; return; }
    static unsigned char used[4096-12];
    const unsigned places=sectorSize-12;
    memcpy(used,sector+12,places);
    const unsigned pieces=(143432u*2)>>(piece-15);      // of a disc with two layers, the largest there is
    const unsigned each=(0x100+2*pieces+sectorSize-1)>>hd;
    for(unsigned i=0;i<places;++i) {
        if(!used[i]) continue;
        if(!read(f.start+1+i*each,sector)) { f.broken=true; return; }
        if(memcmp(sector+24,"\x5d\x1c\x9e\xa3",4)) continue;
        ++f.games;
        if(memcmp(sector,"RSB",3) || memcmp(sector+4,"01",2)) continue;
        if(sector[3]!='E') { f.region=true; continue; }
        const unsigned first=sector[0x100]<<8|sector[0x101];
        f.us=first && read(f.start+(first<<(piece-hd)),sector) && !memcmp(sector,"RSBE01",6);
        f.broken=!f.us;
        return;
    }
}
template<class Read> static Found look(Read read,unsigned sectorSize,unsigned char* sector) {
    Found f;
    auto here=[&](unsigned start) {
        if(!read(start,sector) || memcmp(sector,"WBFS",4)) return false;
        f.there=true;
        f.start=start;
        games(read,sectorSize,sector,f);
        return true;
    };
    if(here(0) || !read(0u,sector) || sector[510]!=0x55 || sector[511]!=0xaa) return f;
    unsigned char table[64];
    memcpy(table,sector+446,sizeof table);
    for(const unsigned char* p=table;p<table+64;p+=16) {
        const unsigned start=le32(p+8);
        if(!p[4] || !start) continue;
        if(p[4]==0xee) {                             // GPT: a longer table of its own
            if(!read(start,sector) || memcmp(sector,"EFI PART",8)) continue;
            const unsigned first=le32(sector+72),size=le32(sector+84);
            unsigned count=le32(sector+80);
            if(size<128 || size>sectorSize || sectorSize%size) continue;
            if(count>128) count=128;
            for(unsigned i=0;i<count;++i) {
                if(!read(first+i/(sectorSize/size),sector)) break;
                const unsigned char* entry=sector+i%(sectorSize/size)*size;
                if(le32(entry+32) && !le32(entry+36) && here(le32(entry+32))) return f;
            }
        } else if(p[4]==0x05 || p[4]==0x0f) {        // extended: a chain of tables, each with one partition and the next table
            unsigned at=start;
            for(unsigned i=0;i<32 && read(at,sector) && sector[510]==0x55 && sector[511]==0xaa;++i) {
                const unsigned one=le32(sector+454),next=le32(sector+470);
                if(one && here(at+one)) return f;
                if(!next) break;
                at=start+next;
            }
        } else if(here(start)) return f;
    }
    return f;
}
}
