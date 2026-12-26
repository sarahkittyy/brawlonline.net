# Syringe's boot codes, for a build whose codeset has BrawlEx and no Syringe (Brawl Minus 5.1.5; docs/design/brawl-minus.md).
# What P+Ex's codeset has as Source/Community/Syringe.asm (Sammi Husky's Syringe, MIT), written from what its hooks do, with
# sy_core.rel read as a file of the mod's own folder instead of out of common2.pac.
# Each section is one Gecko C2 code and its name is the address it hooks (build.py).

# gfModule's loads of a module: Syringe's callback at 0x800018A8 after the game's own.
    .section .hook80016c30,"ax"
    lis 12,0x8000
    ori 12,12,0x443c
    mtctr 12
    bctrl
    lis 12,0x8000
    ori 12,12,0x18a8
    mtctr 12
    bctrl

    .section .hook800272b8,"ax"
    stwu 1,-0x80(1)
    mflr 0
    stw 0,0x84(1)
    stmw 3,8(1)
    lis 12,0x8000
    ori 12,12,0x18a8
    mtctr 12
    bctrl
    lmw 3,8(1)
    lwz 0,0x84(1)
    mtlr 0
    addi 1,1,0x80
    lwz 4,0(30)

# The boot, once the heaps are made: heap 60 "Syringe" (0x10000 bytes at 0x817AA5A0, below BrawlEx's own heap; the
# MenuInstance heaps end below it), then sy_core.rel into it, linked, and its _prolog called.
    .section .hook800180a0,"ax"
    stwu 1,-0xa0(1)
    mflr 0
    stw 0,0xa4(1)
    stmw 3,0x20(1)
    bl 1f
    .long 0x817aa5a0,0x69b00,0x4bb900,0x383400   # the heap; the three MenuInstance sizes
    .ascii "Syringe\0"
    .ascii "dvd:/module/sy_core.rel\0"           # (the File Patch Code serves it from the mod's pf folder)
1:  mflr 31
    lwz 3,0(31)
    lwz 4,4(31)
    lwz 5,8(31)
    lwz 6,12(31)
    lis 7,0x8042
    stw 4,0x1D84(7)
    stw 5,0x2254(7)
    stw 6,0x2394(7)
    lis 4,1
    addi 5,31,0x10
    lis 6,0x8049
    ori 6,6,0x4D18
    stw 5,0(6)
    stw 3,4(6)
    stw 4,8(6)
    lis 12,0x8002        # gfHeapManager's own create
    ori 12,12,0x59A4
    mtctr 12
    bctrl
    li 6,0
    stw 6,8(1)
    addi 3,1,8
    addi 4,31,0x18
    li 5,0x3c
    lis 12,0x8002        # gfFileIO: read the file into heap 60
    ori 12,12,0x19e0
    mtctr 12
    bctrl
    li 3,0x3c
    lis 12,0x8002
    ori 12,12,0x49cc
    mtctr 12
    bctrl
    mr 28,3
    addi 3,1,8
    lis 12,0x8002
    ori 12,12,0x1f94
    mtctr 12
    bctrl
    mr 27,3
    addi 3,1,8
    lis 12,0x8002
    ori 12,12,0x1f88
    mtctr 12
    bctrl
    mr 26,3
    mr 3,28
    mr 4,27
    mr 5,26
    lis 12,0x8002        # gfModule::create
    ori 12,12,0x64d8
    mtctr 12
    bctrl
    lwz 3,0(3)
    lwz 12,0x34(3)
    mtctr 12
    bctrl
    addi 3,1,8
    lis 12,0x8002
    ori 12,12,0x1fac
    mtctr 12
    bctrl
    lmw 3,0x20(1)
    lwz 0,0xa4(1)
    mtlr 0
    addi 1,1,0xa0
    li 5,0x32            # the instruction hooked
