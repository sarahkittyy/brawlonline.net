"""Run the independent PowerPC timing probe on a disposable Dolphin profile."""
from pathlib import Path
import os
import struct
import subprocess
import sys
import tempfile
import time

root=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(root/"harness"))
from ppharness.client import HarnessClient
from ppharness.instance import find_free_port


def main(images=None, spans=None, small=False, pending=False, sliced=False):
    exe=Path(os.environ["APPDATA"])/"Brawl Online/netplay/Dolphin.exe"
    tools=Path(os.environ["BO_LLVM_BIN"])
    with tempfile.TemporaryDirectory() as tmp:
        d=Path(tmp)
        link=d/"probe.ld"
        link.write_text("ENTRY(_start)\nSECTIONS { . = 0x80010000; .text : { *(.text*) } .rodata : { *(.rodata*) } }\n")
        subprocess.run([tools/"clang.exe","-target","powerpc-gekko-ibm-kuribo-eabi",
            "-std=c++17","-O3","-fno-exceptions","-fno-rtti","-ffreestanding","-fno-builtin",
            "-Iinclude",*(["-DBO_PENDING"] if pending else []),*(["-DBO_SPARSE_SMALL"] if small else ["-DWII_SPARSE_AUDIT"] if sliced else []),*(["-DFROM_MATCH"] if images else []),"-c","tests/sparse_timing.cpp","-o",d/"probe.o"],check=True)
        subprocess.run([tools/"ld.lld.exe","-T",link,d/"probe.o","-o",d/"probe.elf"],check=True)
        port=find_free_port()
        stop=d/"stop"
        args=["-b","-u",str(d/"probe user"),"-v","Null","-C","Dolphin.DSP.Muted=True",
              "-C","Dolphin.Core.EmulationSpeed=0","-C","Dolphin.Core.CPUThread=False",
              "-e",str(d/"probe.elf"),"--harness-port",str(port)]
        child=subprocess.Popen(["powershell.exe","-NoProfile","-File",
            Path(__file__).with_name("scene_hidden.ps1"),"-Exe",exe,
            "-Args",subprocess.list2cmdline(args),"-Seconds","65","-StopFile",stop])
        c=None
        try:
            c=HarnessClient.connect_with_retry(port,total_timeout=25,
                is_alive=lambda:child.poll() is None,timeout=10)
            c.wait_state("running",timeout=20)
            if images:
                size=len(images[0])
                if not 0<size<=1536*1024 or size%1024 or not 3<=len(images)<=9 or any(len(i)!=size for i in images):
                    raise ValueError("expected warmup, initial and one to seven equally sized frames")
                if not spans or len(spans)>72 or sum(spans)!=size or any(n<=0 or n%4 for n in spans):
                    raise ValueError("expected aligned regions covering the image")
                layout=[len(spans)]+[n//4 for n in spans]
                def scatter(frame):
                    offset=0
                    data=bytearray()
                    for n in spans:
                        data.extend(frame[offset:offset+n])
                        data.extend(b"\xa5"*256)
                        offset+=n
                    return data
                for seq,frame in enumerate(images,1):
                    deadline=time.monotonic()+7
                    while c.read_u32(0x80080000)!=10+seq:
                        if time.monotonic()>deadline:
                            raise RuntimeError(f"probe stalled at step {seq}, status {c.read_u32(0x80080000)}, depth {c.read_u32(0x800801c8)}")
                        time.sleep(.025)
                    if seq==1:
                        c.write_mem(0x800801c8,struct.pack(">I",len(images)-2))
                        c.write_mem(0x8008003c,struct.pack(f">{len(layout)}I",*layout))
                    frame=bytes(scatter(frame))
                    for off in range(0,len(frame),0x10000):
                        c.write_mem(0x80200000+off,frame[off:off+0x10000])
                    c.write_mem(0x80080038,struct.pack(">I",size//4))
                    c.write_mem(0x80080034,struct.pack(">I",seq))
            deadline=time.monotonic()+12
            while time.monotonic()<deadline:
                values=struct.unpack(">13I",c.read_mem(0x80080000,52))
                if values[0]==10:
                    break
                time.sleep(.15)
            print("Stage, warm, init, capture slots, restore, storage, bus",values)
            if values[0]!=10 or values[12]!=243000000:
                raise RuntimeError(f"incomplete probe or unexpected time base, layout bytes {c.read_u32(0x800801c4)}")
            print("Emulated milliseconds",[round(v/60750,3) for v in values[1:11]])
            if images:
                expected=scatter(images[1])
                result=c.read_mem(0x80200000,len(expected))
                if result!=expected:
                    raise RuntimeError("PowerPC restore failed byte verification")
                offset=0
                joined=bytearray()
                for n in spans:
                    joined.extend(result[offset:offset+n])
                    offset+=n+256
                return bytes(joined),dict(spans=len(spans),edgeCopies=c.read_u32(0x800801c0),
                                   layoutBytes=c.read_u32(0x800801c4),captureTicks=list(values[3:len(images)+1-int(pending)]),restoreTicks=values[10],
                                   storageBytes=values[11],busHz=values[12])
        finally:
            if c:
                try:
                    c.quit()
                finally:
                    c.close()
            stop.touch()
            child.wait(timeout=20)


if __name__=="__main__":
    main()
