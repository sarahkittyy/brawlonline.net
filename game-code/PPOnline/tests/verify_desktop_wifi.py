"""Exercise the six desktop Wi-Fi guards in a compiled PPOnlineMain.elf.

Run from the upstream root with Unicorn 2.1.4. Low memory is unmapped.
"""
from pathlib import Path
import random
import struct
import sys

from unicorn import Uc, UC_ARCH_PPC, UC_MODE_BIG_ENDIAN, UC_MODE_PPC32
from unicorn.ppc_const import UC_PPC_REG_0, UC_PPC_REG_PC, UC_PPC_REG_LR

sys.path.insert(0,str(Path.cwd()/"tools/gamecode"))
from reltool import Elf

# Symbol, base register, original displacement, value register, width, next PC
sites = [
    ("storeWifiResult",4,0x3498,30,4,0x801491ec),
    ("readWifiStatus",3,0x20,0,4,0x80145bbc),
    ("wifiFlag",3,0x33f6,3,1,None),
    ("updateWifiRecord",3,0,1,4,0x8014bf6c),
    ("storeWifiState",22,0x3430,31,4,0x800cf74c),
    ("storeWifiFlag",5,0x33f4,24,1,0x800cd288),
]


def verify(path):
    blob=path.read_bytes()
    elf=Elf(blob)
    shoff,=struct.unpack_from(">I",blob,0x20)
    stride,=struct.unpack_from(">H",blob,0x2e)
    rng=random.Random(0x504f)
    code,base,stack,lr=0x100000,0x200000,0x204800,0x80010000
    for name,reg,offset,value,width,pc in sites:
        sym,=[s for s in elf.symbols if s.name==name+"__7NetMenuFv"]
        addr,start,size=struct.unpack_from(">3I",blob,shoff+stride*sym.shndx+12)
        i=sym.value-addr
        assert 0<=i<i+sym.size<=size
        cpu=Uc(UC_ARCH_PPC,UC_MODE_PPC32|UC_MODE_BIG_ENDIAN)
        cpu.mem_map(code,0x1000)
        cpu.mem_map(base,0x5000)
        cpu.mem_map(0x80000000,0x200000)
        cpu.mem_write(code,blob[start+i:start+i+sym.size])
        for present in (False,True):
            for trial in range(256):
                initial=rng.randbytes(0x5000)
                cpu.mem_write(base,initial)
                expected=bytearray(initial)
                regs=[rng.getrandbits(32) for _ in range(32)]
                regs[1]=stack
                regs[reg]=base if present else 0
                for j,v in enumerate(regs):
                    cpu.reg_write(UC_PPC_REG_0+j,v)
                cpu.reg_write(UC_PPC_REG_LR,lr)
                end=pc or lr
                if name=="updateWifiRecord":
                    if present:
                        regs[1]-=16
                        expected[stack-base-16:stack-base-12]=stack.to_bytes(4,"big")
                    else:
                        end=lr
                elif name.startswith("store"):
                    if present:
                        expected[offset:offset+width]=regs[value].to_bytes(4,"big")[-width:]
                else:
                    regs[value]=int.from_bytes(initial[offset:offset+width],"big") if present else 0
                cpu.emu_start(code,end,count=12)
                assert cpu.reg_read(UC_PPC_REG_PC)==end, name
                assert cpu.reg_read(UC_PPC_REG_LR)==lr
                assert cpu.mem_read(base,len(expected))==expected,name
                for j,v in enumerate(regs):
                    if j!=12:
                        assert cpu.reg_read(UC_PPC_REG_0+j)==v,(name,j)
        print(name,"512 present/absent cases passed")


if __name__=="__main__":
    verify(Path(sys.argv[1]))
