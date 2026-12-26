"""Offline gp-v29 region audit. Reads a disposable Dolphin instance only.

Mirror Sarahkittyy's ResolveRegionSet and PreparePlaybackKeyframes. A
desktop full mirror is an oracle for the native undo format, not an
allocation plan for the Wii. Persist counts only.
"""
from pathlib import Path
import struct
import subprocess
import tempfile


def combine(intervals, holes=()):
    union=[]
    for lo,hi in sorted(intervals):
        if hi<=lo:
            raise ValueError("empty region")
        if union and lo<=union[-1][1]:
            union[-1]=(union[-1][0],max(hi,union[-1][1]))
        else:
            union.append((lo,hi))
    for start,end in holes:
        if end<=start:
            raise ValueError("empty exclusion")
        kept=[]
        for lo,hi in union:
            if hi<=start or lo>=end:
                kept.append((lo,hi))
                continue
            if lo<start:
                kept.append((lo,start))
            if end<hi:
                kept.append((end,hi))
        union=kept
    return union


def mailbox(section):
    # Header offsets and version-specific LOCAL sizes in GameBridge.cpp.
    sizes=[0x80]*5+[0xc8,0xf0,0xf4,0xf8,0x180,0x1a0,0x1a4]
    for i in range(0,len(section)-0x23,4):
        if section[i:i+4]!=b"PPOM":
            continue
        v,size,mb,mn,session,sn,local,ln=struct.unpack_from(">8H",section,i+4)
        if (4<=v<=15 and ln==sizes[v-4] and mn==0x410 and mb>=0x24
                and mb+mn==local and local+ln<=size and session>=0x24
                and sn and session+sn<=size and i+size<=len(section)):
            return i+mb,i+local+ln
    return None


def resolve(c,brawl,spec):
    if spec["name"]!="gp-v29":
        raise ValueError("review region rules for this version")
    read=c.read_mem
    valid=brawl.is_mem_addr
    def u32(p):
        if not valid(p,4):
            raise ValueError("region pointer is outside guest RAM")
        return int.from_bytes(read(p,4),"big")
    def pair(p,n):
        if n<=0 or not valid(p,n):
            raise ValueError("invalid guest range")
        return (p,p+n)
    regions,holes=[],[]
    heaps=brawl.read_heap_table(read)
    for h in heaps:
        if h.name in spec["heaps"]:
            regions.append(pair(h.start,h.size))
        if h.name in spec.get("remove_heaps",[]):
            holes.append(pair(h.start,h.size))
    if not {"Fighter1Instance","Fighter2Instance"}<={h.name for h in heaps}:
        raise ValueError("expected two live fighters")
    seen=set()
    modules=0
    plugin=False
    excluded=False
    m=u32(0x800030c8) if spec["rel_data"] else 0
    while m:
        if m in seen or len(seen)>=64 or not valid(m,0x34):
            raise ValueError("invalid module chain")
        seen.add(m)
        kind,m,_,count,base=struct.unpack(">5I",read(m,20))
        if not 0<count<=64 or not valid(base,count*8):
            raise ValueError("invalid module section table")
        plugin|=kind==20560
        for addr,size in struct.iter_unpack(">II",read(base,count*8)):
            if not size or addr&1 or not valid(addr,size):
                continue
            regions.append(pair(addr,size))
            modules+=1
            if kind==20560 and size>=0x410 and not excluded:
                if size>0x200000:
                    raise ValueError("unexpected PPOM data size")
                result=mailbox(read(addr,size))
                if result:
                    holes.append(tuple(addr+x for x in result))
                    excluded=True
    if not modules or (plugin and not excluded):
        raise ValueError("missing module sections or mailbox boundary")
    snd=u32(0x805a01d0)
    sounds=groups=0
    if spec["sound_heaps"]:
        hs=u32(snd+0x2d0)
        pair(hs,0x504)
        regions.append(pair(hs,0x258))
        arrays=hs+0x258+0x2c*12
        regions.append(pair(arrays,hs+0x504-arrays))
        tables=struct.unpack(">24I",read(hs+0x474,96))
        for i in range(12):
            regions.append(pair(hs+0x258+0x2c*i+0x1c,0x10))
            p,n=tables[i],tables[i+12]
            if n and n<=0x1000000 and valid(p,n):
                regions.append(pair(p,n))
                sounds+=1
        if not sounds:
            raise ValueError("missing sound heap")
    if spec["sound_group_table"]:
        table=u32(snd+0x18c+0x14)
        groups=u32(table)
        if not 0<groups<=0x10000:
            raise ValueError("invalid group table")
        regions.append(pair(table,4+groups*8))
    for name,dest in (("add",regions),("remove",holes),("exclude",holes)):
        for p,n,*_ in spec[name]:
            dest.append(pair(int(p,16),int(n,16)))
    result=combine(regions,holes)
    return result,dict(moduleSections=modules,soundHeaps=sounds,groups=groups,
                       plugin=plugin,mailboxExcluded=excluded,regions=len(result),
                       bytes=sum(hi-lo for lo,hi in result))


def measure(c,brawl,spec,samples):
    c.pause()
    ranges,info=resolve(c,brawl,spec)
    aligned=(info["bytes"]+63)&~63
    print("Resolved",info,flush=True)
    with tempfile.TemporaryDirectory() as tmp:
        exe=Path(tmp)/"regions.exe"
        subprocess.run(["g++","-std=c++17","-O2","-Iinclude",
                        Path(__file__).with_name("region_probe.cpp"),"-o",exe],check=True)
        frames=[]
        with subprocess.Popen([exe,str(aligned),str(samples)],stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE) as proc:
            try:
                for step in range(samples+1):
                    if step:
                        c.frame_advance()
                    frame=brawl.read_frame_counters(c.read_mem)["game_frame"]
                    # A video field can repeat a game tick. Never count it
                    # as a new sample or advance past a skipped game tick.
                    for _ in range(8):
                        if not frames or frame!=frames[-1]:
                            break
                        info["repeatedFields"]=info.get("repeatedFields",0)+1
                        c.frame_advance()
                        frame=brawl.read_frame_counters(c.read_mem)["game_frame"]
                    if frames and frame!=frames[-1]+1:
                        raise RuntimeError(f"nonadjacent simulation frames {frames[-1]} -> {frame}")
                    frames.append(frame)
                    for lo,hi in ranges:
                        for p in range(lo,hi,0x400000):
                            proc.stdin.write(c.read_mem(p,min(hi-p,0x400000)))
                    proc.stdin.write(bytes(aligned-info["bytes"]))
                    proc.stdin.flush()
                    if brawl.read_frame_counters(c.read_mem)["game_frame"]!=frame:
                        raise RuntimeError("game advanced during capture")
                    print("Captured",step,"frame",frame,flush=True)
                if resolve(c,brawl,spec)[0]!=ranges:
                    raise RuntimeError("dynamic regions changed")
                output,_=proc.communicate(timeout=20)
            finally:
                if proc.poll() is None:
                    proc.kill()
        rows=[list(map(int,row.split())) for row in output.splitlines()]
        if proc.returncode or len(rows)!=samples or any(len(r)!=3 or not r[0] for r in rows):
            raise RuntimeError("region restore check failed")
        info.update(firstFrame=frames[0],lastFrame=frames[-1],restoredFrames=7,
                    mirrorBytes=aligned,peakUndoBytes=max(r[2] for r in rows),
                    transitions=[dict(blocks=a,deltaBytes=b,windowBytes=d) for a,b,d in rows])
        return info
