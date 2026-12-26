"""Offline only. Compare a corrected input branch with a clean emulated match."""
from pathlib import Path
import re
import subprocess


def resource_scan(c,ranges,snapshot,spans):
    """Mirror the PowerPC resource schedule. Return changed chunk offsets by address."""
    import struct

    def checksum(chunk):
        v=2166136261
        for words in struct.iter_unpack(">8I",chunk):
            for i,word in enumerate(words):
                v=((v+word) if i&1 else (v^word))&0xffffffff
                v=((v<<5)|(v>>27))&0xffffffff
            v=(v*16777619)&0xffffffff
        return v

    table=0x80494958
    bases={}
    pos=0
    for addr,n in ranges:
        bases[addr]=(pos,n)
        pos+=n
    chunks=[]
    changed={}
    for ident in (0x12,0x13,0x16,0x17,0x1a,0x1f):
        addr=c.read_u32(table+ident*16+4)
        n=c.read_u32(table+ident*16+8)
        if addr in changed or addr not in bases or bases[addr][1]!=n or n%32 or not 0<n<=0x800000:
            raise RuntimeError("unexpected resource heap")
        changed[addr]=set()
        for off in range(0,n,8192):
            chunks.append((addr,off,bases[addr][0]+off,min(8192,n-off)))
    prior={}
    for phase in range(8):
        if spans()!=ranges:
            raise RuntimeError("layout changed during resource scan")
        image=snapshot()
        for addr,off,begin,n in chunks[(phase//4)*2+phase%2::4]:
            key=(addr,off)
            chunk=image[begin:begin+n]
            if phase&2:
                old=prior.pop(key)
                if old!=chunk:
                    if checksum(old)==checksum(chunk):
                        raise RuntimeError("resource chunk hash collision")
                    changed[addr].add(off)
            else:
                prior[key]=chunk
        c.frame_advance(1)
    if prior or spans()!=ranges:
        raise RuntimeError("incomplete resource scan")
    return changed


def measure(c,brawl,tmp,max_depth,attack,sweep=False,port=0,trim=False,powerpc=False,small=False,held=False,pending=False,sliced=False):
    c.pause()
    for p in range(2):
        c.pad_set(p)
    c.frame_advance(2 if sliced else 10)
    state=Path(tmp)/"private.sav"

    # Upstream spelling of the P+ 3.2.1 heap names.
    selected={"System","Fighter1Resoruce","Fighter2Resoruce","Fighter1Resoruce2",
              "Fighter2Resoruce2","FighterTechqniq","FighterEffect"}

    def melee_data():
        # Follow the same OS module list as Sarahkittyy's ReadModuleSections.
        # Accept only this build's non-executable module 27 BSS. Validate
        # the live section again whenever checking the heap layout.
        import struct
        seen=set()
        mod=c.read_u32(0x800030c8)
        while mod and len(seen)<64 and mod not in seen and brawl.is_mem_addr(mod,0x34):
            seen.add(mod)
            raw=c.read_mem(mod,0x34)
            mid,mod,_,count,table=struct.unpack_from(">5I",raw)
            if mid!=27:
                continue
            if not (raw[0x33]==6 and 6<count<=64 and brawl.is_mem_addr(table,count*8)):
                break
            addr,size=struct.unpack(">II",c.read_mem(table+6*8,8))
            if (addr,size)==(0x80b84dc0,36072):
                return addr,size
            break
        raise RuntimeError("unexpected sora_melee BSS")

    def spans():
        items=[(h.start,h.size) for h in brawl.read_heap_table(c.read_mem)
               if h.name in ("Fighter1Instance","Fighter2Instance")]
        if len(items)!=2 or any(n!=335872 or not brawl.is_mem_addr(a,n) for a,n in items):
            raise RuntimeError("unexpected fighter layout")
        src=(Path(__file__).resolve().parents[1]/"include/wii/static_regions.h").read_text()
        static=[(int(a,16),int(n,16)) for a,n in re.findall(r"\{(0x\w+),(0x\w+)\}",src)]
        # Leave the code-embedded P+ variable alone.
        static.remove((0x807824d4,4))
        if len(static)!=45 or any(a<0x80494000 or a+n>0x805bd000 for a,n in static):
            raise RuntimeError("unexpected static layout")
        pad=c.read_u32(brawl.PAD_SYSTEM_PTR)
        if pad!=0x805bacc0:
            raise RuntimeError(f"unexpected pad base {pad:x}")
        others={h.name:(h.start,h.size) for h in brawl.read_heap_table(c.read_mem)
                if h.name in selected and h.size>0 and brawl.is_mem_addr(h.start,h.size)}
        if set(others)!=selected:
            raise RuntimeError("missing game state")
        static.append(melee_data())
        regions=sorted(items+static+[(brawl.GAME_FRAME,0x18),(pad+0x40,0x200)]+list(others.values()))
        if any(a+n>x for (a,n),(x,_) in zip(regions,regions[1:])):
            raise RuntimeError("overlapping regions")
        return regions

    def observe():
        players=brawl.read_players(c.read_mem)
        if len(players)!=2 or any(p.x is None or p.action is None for p in players):
            raise RuntimeError("expected two active fighters")
        row={f"p{i}.{k}":v for i,p in enumerate(players) for k,v in vars(p).items()}
        # Compare converted in-game GC pads, not just the pad-thread
        # samples. A held button can survive one poll after a rewind.
        game_pads=c.read_mem(0x805bacc0+0x444,128)
        if len(game_pads)!=128:
            raise RuntimeError("incomplete game pads")
        for p in range(2):
            row[f"p{p}.gamePad"]=game_pads[p*64:(p+1)*64]
        counters=brawl.read_frame_counters(c.read_mem)
        for k in ("game_frame","persistent"):
            row[k]=counters[k]
        row["rng"]=tuple(c.read_u32(a) for a in (0x805a00bc,0x805a0424,0x8059ff58,0x8059c668))
        return row

    def advance(correct,count,capture=None,branch_start=None):
        if action:
            c.pad_set(port,buttons=["X" if correct else "A"],main=(250 if correct else 8,128))
        else:
            c.pad_set(port,main=(185 if correct else 71,128))
        c.pad_set(1-port)
        rows=[]
        for i in range(count):
            if not correct and not held and count>=5 and i==count-2:
                c.pad_set(port)
            counters=brawl.read_frame_counters(c.read_mem)
            prior=counters["game_frame"]
            for _ in range(20):
                c.frame_advance()
                if brawl.read_frame_counters(c.read_mem)["game_frame"]!=prior:
                    break
            rows.append(observe())
            if capture is not None:
                capture.append(snapshot())
            elif branch_start is not None and i<depth:
                current=snapshot()
                if expand(project(current),branch_start)!=current:
                    raise RuntimeError(f"missed a corrected branch change at step {i+1}")
            if rows[-1]["game_frame"]!=prior+1:
                print("counters",counters,brawl.read_frame_counters(c.read_mem),flush=True)
                raise RuntimeError(f"nonadjacent game ticks at {i}: {prior} to {rows[-1]['game_frame']}")
        return rows

    def compare(a,b):
        return [sorted(k for k in x if x[k]!=y[k]) for x,y in zip(a,b)]


    ranges=spans()
    size=sum(n for _,n in ranges)
    aligned=(size+1023)&~1023
    if aligned>0x1400000:
        raise ValueError("unexpected rollback size")

    def snapshot():
        data=b"".join(c.read_mem(a+j,min(n-j,0x100000))
                      for a,n in ranges for j in range(0,n,0x100000))
        return data+bytes(aligned-size)

    changes_by_heap=resource_scan(c,ranges,snapshot,spans) if sliced else None
    warm=snapshot()
    c.frame_advance(2)
    if spans()!=ranges:
        raise RuntimeError("allocations changed during warmup")
    baseline=snapshot()
    # Plan from neutral pre-input samples only. The full oracle is
    # never used to decide what to include in the plan. Reject even
    # transient changes outside the selection before writing anything.
    plan=[]
    pos=0
    resource={h.start for h in brawl.read_heap_table(c.read_mem)
              if h.name in selected and h.name!="System"}
    if sliced and set(changes_by_heap)!=resource:
        raise RuntimeError("resource names disagree with heap IDs")
    for addr,n in ranges:
        if trim and addr in resource:
            for begin in range(pos,pos+n,8192):
                end=min(begin+8192,pos+n)
                lo,hi=max(pos,begin-32768),min(pos+n,end+32768)
                if (any(lo-pos<=j<hi-pos for j in changes_by_heap[addr]) if sliced
                        else warm[lo:hi]!=baseline[lo:hi]):
                    if begin>pos and plan and plan[-1][1]==begin:
                        plan[-1]=(plan[-1][0],end)
                    else:
                        plan.append((begin,end))
        else:
            plan.append((pos,pos+n))
        pos+=n
    count=sum(j-i for i,j in plan)
    pad=bytes(-count%1024)

    def project(frame):
        return b"".join(frame[i:j] for i,j in plan)+pad

    def expand(image,base):
        result=bytearray(base)
        off=0
        for i,j in plan:
            result[i:j]=image[off:off+j-i]
            off+=j-i
        return result

    before=observe()
    c.save_state(state)
    def reset():
        c.load_state(state)
        if before!=observe() or spans()!=ranges:
            raise RuntimeError("fixture reload failed")

    exe=Path(tmp)/"replay.exe"
    subprocess.run(["g++","-std=c++17","-O2","-Iinclude",*(["-DBO_SPARSE_SMALL"] if small else ["-DWII_SPARSE_AUDIT"] if sliced else []),
                    Path(__file__).with_name("sparse_probe.cpp"),"-o",exe],check=True)
    def sample_inputs(correct,count):
        # The only calibration data retained are four 64-byte controller
        # slots per frame. Do not feed any fighter or RNG data into replay.
        reset()
        c.call("game_pads",clear=True,record=True,anchor=0)
        advance(correct,count)
        first=before["game_frame"]+1
        rows=c.call("game_pads",record=False,since=first)["rows"]
        if ([f for f,_ in rows]!=list(range(first,first+count)) or
                any(len(bytes.fromhex(data))!=256 for _,data in rows)):
            raise RuntimeError("incomplete controller samples")
        return rows

    def drive(slots,correct,capture=None,branch_start=None):
        # As in Brawl Online's PadsOnLoopTop, select inputs at the game
        # loop boundary, independent of the asynchronous physical queue.
        c.call("game_pads",clear=True,anchor=0,inject=slots,ports=3,record=True)
        try:
            rows=advance(correct,len(slots),capture,branch_start)
            seen=c.call("game_pads",record=False,since=slots[0][0])
            if seen["injected"]!=len(slots) or seen["rows"]!=slots:
                raise RuntimeError("controller slots differ at consumption")
            return rows
        finally:
            c.call("game_pads",record=False,clear=True)

    def attempt():
        slots=sample_inputs(True,depth+8)
        predicted=sample_inputs(False,depth)
        # gc::A in the selected port's last 64-byte raw slot. Verify the
        # *sample* as well as the requested button in held-attack tests.
        def down(sample,mask):
            raw=bytes.fromhex(sample[1])
            return bool(int.from_bytes(raw[64*port:64*port+4],"big")&mask)
        if held and action and (not down(predicted[-1],0x100) or
                                down(slots[-1],0x100) or not down(slots[-1],0x400)):
            raise RuntimeError("held A versus corrected X not present in captured inputs")
        if slots[:depth]==predicted:
            raise RuntimeError("indistinguishable controller samples")
        reset()
        clean=drive(slots,True,branch_start=snapshot() if sliced else None)
        reset()
        control=drive(slots,True)
        if clean!=control:
            raise RuntimeError(f"fixture nondeterminism {compare(clean,control)}")
        reset()
        captures=[snapshot()]
        wrong=drive(predicted,False,captures)
        changes=compare(clean,wrong)
        if not any(k.startswith(f"p{port}.") and not k.endswith(".gamePad") for fields in changes for k in fields):
            raise RuntimeError("wrong pad did not change the observed fighter state")
        if spans()!=ranges:
            raise RuntimeError("game allocations changed")
        if trim:
            for k,frame in enumerate(captures):
                if expand(project(frame),captures[0])!=frame:
                    raise RuntimeError(f"missed a change outside resource plan at step {k}")
        extent=count+len(pad)
        limit=736*1024
        output=subprocess.run([exe,str(extent),str(depth),str(limit),*(["pending"] if pending else [])],
                              input=b"".join(map(project,[warm]+captures)),
                              stdout=subprocess.PIPE,check=True,timeout=30).stdout
        metadata,restored=output.split(b"\n",1)
        hot,cold,undo,total=map(int,metadata.split())
        if len(restored)!=extent:
            raise RuntimeError("truncated rewind")
        timings=None
        if powerpc and depth==max_depth:
            import sparse_timing
            ppc,timings=sparse_timing.main(list(map(project,[warm]+captures)),
                                             [j-i for i,j in plan]+([len(pad)] if pad else []),small,pending,sliced)
            if timings["storageBytes"]>limit:
                raise RuntimeError("PowerPC storage over budget")
            if ppc!=restored:
                raise RuntimeError("PowerPC and host disagree")
            restored=ppc
        restored=expand(restored,captures[-1])
        if restored!=captures[0]:
            raise RuntimeError("journal failed byte verification")

        # The emulator stays on the wrong branch. Restore only the changed
        # pages from SparseUndo. No savestate load occurs during correction.
        offset=pages=written=0
        for addr,n in ranges:
            for j in range(0,n,4096):
                i=offset+j
                end=i+min(n-j,4096)
                if captures[-1][i:end]!=restored[i:end]:
                    c.write_mem(addr+j,restored[i:end])
                    pages+=1
                    written+=end-i
            offset+=n
        if snapshot()!=restored:
            raise RuntimeError("game restore failed byte verification")
        initial=compare([before],[observe()])[0]
        replay=drive(slots,True)
        differences=compare(clean,replay)
        result=dict(port=port,depth=depth,action=action,frames=len(clean),imageBytes=aligned,captureBytes=extent,limitBytes=limit,
                    hotPages=hot,coldChanges=cold,undoBytes=undo,totalBytes=total,writes=pages,writtenBytes=written,
                    wrongTicks=sum(bool(d) for d in changes),initial=initial,
                    different=[dict(tick=i+1,fields=d) for i,d in enumerate(differences) if d],
                    matched=not initial and not any(differences))
        result["pendingCorrection"]=pending
        result["resourceGroups"]=4 if sliced else 1
        result["pageBytes"]=512 if sliced else 1024
        if sliced:
            result["coverageChecks"]=2*depth
        result["injectedFrames"]=3*len(slots)+len(predicted)
        result["moduleBytes"]=melee_data()[1]
        result["gamePadChecks"]=len(clean)*2
        result["releaseTicks"]=2 if not held and depth>=5 else 0
        if held and action:
            result["heldAttackVerified"]=True
        if timings:
            result["powerpc"]=timings
        print(result,flush=True)
        return result

    cases=[]
    for action in ((False,True) if sweep else (attack,)):
        for depth in (range(2,max_depth+1) if sweep else (max_depth,)):
            cases.append(attempt())
    return dict(cases=cases,matched=all(case["matched"] for case in cases))
