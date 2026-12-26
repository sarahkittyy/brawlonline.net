"""chat_timing.py [-Oz|-O2]: what chat's cryptography costs on an emulated Wii CPU. Hidden, muted, its own profile."""
from pathlib import Path
import os,struct,subprocess,sys,tempfile,time
HARNESS=os.environ.get("BO_HARNESS","C:/BrawlLab/native/harness"); sys.path.insert(0,HARNESS)
from ppharness.client import HarnessClient
from ppharness.instance import find_free_port
ROOT=Path(__file__).resolve().parents[1]; BIN=next((ROOT/"../../toolchains").resolve().glob("kuribo-llvm-*/bin"))
NAMES=["identity key","group key","sign group key","verify group key","pair key","sign message","seal one box","open one box","verify message"]
def main(opt="-Oz"):
    exe=Path(os.environ["APPDATA"])/"Brawl Online/netplay/Dolphin.exe"
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        d=Path(tmp); (d/"p.ld").write_text("ENTRY(_start)\nSECTIONS { . = 0x80010000; .text : { *(.text*) } .rodata : { *(.rodata*) } .data : { *(.data*) } .bss : { *(.bss*) } }\n")
        subprocess.run([BIN/"clang.exe","-target","powerpc-gekko-ibm-kuribo-eabi","-std=c++17",opt,"-fno-exceptions","-fno-rtti","-ffreestanding","-fno-builtin",*(["-I"+os.environ["CHAT_INC"]] if os.environ.get("CHAT_INC") else []),"-Iinclude","-c","tests/chat_timing.cpp","-o",d/"p.o"],check=True,cwd=ROOT)
        subprocess.run([BIN/"ld.lld.exe","-T",d/"p.ld",d/"p.o","-o",d/"p.elf"],check=True)
        port=find_free_port(); stop=d/"stop"
        args=["-b","-u",str(d/"u"),"-v","Null","-C","Dolphin.DSP.Muted=True","-C","Dolphin.Core.EmulationSpeed=0","-C","Dolphin.Core.CPUThread=False","-e",str(d/"p.elf"),"--harness-port",str(port)]
        child=subprocess.Popen(["powershell.exe","-NoProfile","-File",ROOT/"tests/scene_hidden.ps1","-Exe",exe,"-Args",subprocess.list2cmdline(args),"-Seconds","60","-StopFile",stop],creationflags=0x08000000)
        c=None
        try:
            c=HarnessClient.connect_with_retry(port,total_timeout=30,is_alive=lambda:child.poll() is None,timeout=10)
            c.wait_state("running",timeout=20)
            end=time.monotonic()+20
            while (v:=struct.unpack(">30I",c.read_mem(0x80080000,120)))[0]!=10 and time.monotonic()<end: time.sleep(.1)
            assert v[0]==10,("did not finish",v[:11])
            key=struct.pack(">8I",*v[11:19]).hex(); pub=struct.pack(">8I",*v[19:27]).hex()
            assert pub=="03a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8",pub
            assert key=="b58346539534a6603561da2c02479171669efd69a12ccc8114ba6d570ec54fc5",key
            assert v[27]==1 and v[28]==243000000,v[27:29]
            for n,t in zip(NAMES,v[1:10]): print(f"{opt} {n:17} {t/60750:7.2f} ms  {t*12:9} cycles")
            print(f"{opt} deepest stack {v[10]} bytes; keys and round trip correct on PowerPC")
        finally:
            if c:
                try: c.quit()
                except Exception: pass
            stop.write_text("x")
            try: child.wait(25)
            except subprocess.TimeoutExpired: child.kill()
if __name__=="__main__": main(*sys.argv[1:])
