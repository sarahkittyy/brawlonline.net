/* IOS starts a title's boot program at physical 0x3400 with address translation off (the PPC bootstub).
 * Set the same BATs as the Wii's own NAND loaders, turn translation on, then enter libogc's __app_start.
 * libogc's rvl.ld keeps .stub at this address. Without it the tile stops on its first instruction. */

    .section .stub, "ax", @progbits
    .globl _realmode
_realmode:
    lis 1,0x0011
    ori 1,1,0xcc64
    isync
    mtspr 1008,1
    isync
    li 4,0x2000
    mtmsr 4
    isync
    li 0,0
    .irp n,528,530,532,534,560,562,536,538,540,542,568,570
    mtspr \n,0
    .endr
    isync
    lis 4,0x8000
    .irp n,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15
    mtsr \n,4
    .endr
    isync
    /* BAT0: 80000000 cached MEM1 */
    li 4,2
    lis 3,0x8000
    ori 3,3,0x1fff
    mtspr 537,4
    mtspr 536,3
    isync
    mtspr 529,4
    mtspr 528,3
    isync
    /* BAT4: 90000000 cached MEM2 */
    lis 4,0x1000
    ori 4,4,2
    lis 3,0x9000
    ori 3,3,0x1fff
    mtspr 569,4
    mtspr 568,3
    isync
    mtspr 561,4
    mtspr 560,3
    isync
    /* BAT1: C0000000 uncached MEM1 and registers */
    li 4,0x2a
    lis 3,0xc000
    ori 3,3,0x1fff
    mtspr 539,4
    mtspr 538,3
    isync
    mtspr 531,4
    mtspr 530,3
    isync
    /* BAT2: D0000000 uncached MEM2 */
    lis 4,0x1000
    ori 4,4,0x2a
    lis 3,0xd000
    ori 3,3,0x1fff
    mtspr 541,4
    mtspr 540,3
    isync
    mtspr 533,4
    mtspr 532,3
    isync
    mfmsr 3
    ori 3,3,0x30
    mtspr 27,3
    lis 3,__app_start@h
    ori 3,3,__app_start@l
    mtspr 26,3
    rfi
    .balign 32,0
