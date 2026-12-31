#pragma once

namespace wii {
// The desktop's GameplaySession.cpp AgreedSubstage / PinSubstage.
// Table begins 0x80 bytes before STEX. Preserve a world already loaded
// so the barrier can detect a mismatch instead of relabeling its file.
inline bool pinSubstage(volatile unsigned char* table, unsigned char* init,
                        unsigned firstSeed, bool loading) {
    const volatile unsigned char* file = table + 0x80;
    if (file[0]!='S' || file[1]!='T' || file[2]!='E' || file[3]!='X' ||
        table[0]!=init[18] || table[1]!=init[19] || (file[0x15]&0x28) ||
        !file[0x16] || file[0x16]==0xff || !file[0x17]) return false;
    unsigned char agreed = (firstSeed >> 8) % file[0x17];
    if (loading || table[2]==0xff) table[2]=agreed;
    init[20]=table[2];
    return true;
}
// The stage has one file, whatever its variant: no substages (operation 0 or 0xff), nor one kept from the init block or
// a second file with it (flags 0x28).
inline bool oneFile(const volatile unsigned char* table, const unsigned char* init) {
    const volatile unsigned char* file = table + 0x80;
    return file[0]=='S' && file[1]=='T' && file[2]=='E' && file[3]=='X' &&
        table[0]==init[18] && table[1]==init[19] && !(file[0x15]&0x28) &&
        (!file[0x16] || file[0x16]==0xff);
}
}
