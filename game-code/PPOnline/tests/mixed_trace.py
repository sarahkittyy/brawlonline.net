"""Compare the installed desktop's corrected trace with Wii game observations."""
import json
import re


def unique(records):
    data={}
    for k,v in records:
        if k in data and data[k]!=v:
            raise ValueError(f"conflicting frame observations at {k}")
        data[k]=v
    return data


class OutcomeMismatch(ValueError):
    def __init__(self, trace):
        self.trace=trace
        super().__init__(f"different Game Set outcomes, first fighter mismatch {trace['firstDifference']}, "
                         f"first RNG mismatch {trace['firstRngDifference']}")


def audit(evidence, *, replay_rows=None):
    rows=json.loads((evidence/"frames.json").read_text()) if replay_rows is None else replay_rows
    desktop=unique((r[0],r) for r in rows)
    log=(evidence/"0/network.log").read_text()
    # During the Game Set animation the counter freezes while poses
    # continue to change. Bound observations at the reported game result.
    results=re.findall(r"final frame=(\d+) stage=(\d+) stocks=(\d+),(\d+) damage=([a-f0-9]+),([a-f0-9]+)",log)
    final=None
    conflict=False
    deciding=None
    if results:
        (f,stage,a,b,da,db),=results
        final=int(f)
        marker=evidence/"desktop-set"
        pc_final=int(marker.read_text())+120 if marker.exists() else final
        if pc_final!=final:
            conflict=True
            deciding=dict(desktop=pc_final,wii=final)
            # Keep the overlapping evidence even if one game ends first.
            final=min(pc_final,final)
        elif final not in desktop:
            raise ValueError("missing desktop result")
        else:
            pc=desktop[final][11]
            if (pc[2],pc[8],pc[1],pc[7])!=(int(a),int(b),int(da,16),int(db,16)):
                conflict=True
    fighters=unique(((int(f),int(p)),(int(s),int(d,16))) for p,s,f,d in re.findall(
        r"fighter port=(\d+) stocks=(\d+) gameframe=(\d+) damage=([a-f0-9]+)",log) if final is None or int(f)<=final)
    poses=unique(((int(f),int(p)),(int(x,16),int(y,16),int(a))) for f,p,x,y,a in re.findall(
        r"pose frame=(\d+) port=(\d+) x=([a-f0-9]+) y=([a-f0-9]+) lr=[a-f0-9]+ action=(\d+)",log) if final is None or int(f)<=final)
    seeds=unique((int(f),[int(x,16) for x in (a,b,c)]) for f,a,b,c in re.findall(
        r"state frame=(\d+) rng=([a-f0-9]+),([a-f0-9]+),([a-f0-9]+)",log))
    # boLoopTick captures the RNG at entry to F (desktop end of F-1).
    # tickMatch captures fighters after simulation of F (desktop end of F).
    first=121
    last=min(max(desktop),max(seeds))
    if final is not None:
        if last<final: raise ValueError("incomplete Game Set trace")
        last=final
    if last<360:
        raise ValueError("insufficient mixed simulation evidence")
    mismatches=[]
    detail={}
    random=[]
    missing=[]
    checks=0
    for frame in range(first,last+1):
        row=desktop.get(frame)
        if not row or frame-1 not in desktop or frame not in seeds or len(row[11])<12:
            missing.append(frame)
            continue
        if seeds[frame]!=desktop[frame-1][4:7]:
            random.append(frame)
        for port in range(2):
            key=frame,port
            pc=row[11][6*port:6*port+6]
            if final and pc[2]==0 and key not in fighters and key not in poses:
                # Legacy captures omit a fighter after its last stock.
                # Require the independently recorded result for that slot.
                if frame>=final-1 and int((a,b)[port])==0:
                    continue
            if key not in fighters or key not in poses:
                missing.append(frame)
                continue
            checks+=1
            expected=(pc[2],pc[1],*pc[3:6])
            actual=fighters[key]+poses[key]
            if expected!=actual:
                if not mismatches:
                    fields=("stocks","damageBits","xBits","yBits","action")
                    detail={name:dict(desktop=d,wii=w)
                            for name,d,w in zip(fields,expected,actual) if d!=w}
                mismatches.append(key)
    trace=dict(first=first,last=last,fighterChecks=checks,missingFrames=len(set(missing)),
                differences=len(mismatches),firstDifference=mismatches[:1],
                rngDifferences=len(random),firstRngDifference=random[:1])
    if detail:
        trace["firstDifferenceFields"]=detail
    if deciding:
        trace["decidingFrames"]=deciding
    if conflict:
        raise OutcomeMismatch(trace)
    return trace

def check_lookups(log):
    """A damage event must resolve the ID to the fighter that hit."""
    pairs=re.findall(r"lookup p=([01]) entry=([0-9a-f]{8}) object=([0-9a-f]{8}) same=([01]) ",log)
    if len(pairs)!=2 or {p for p,_,_,_ in pairs}!={"0","1"}:
        raise ValueError("missing or duplicate fighter lookup")
    if any(s!="1" or e=="ffffffff" for _,e,_,s in pairs):
        raise ValueError("fighter ID resolves to a different object")
    if len({o for _,_,o,_ in pairs})!=2 or len({e for _,e,_,_ in pairs})!=2:
        raise ValueError("fighter identifiers overlap")


def pad_checks(evidence,export=None,*,both=False):
    import struct
    path,=evidence.glob("pc-passes.bin*")
    data=path.read_bytes()
    if data[:4]!=b"GPRH": raise ValueError("missing desktop pass header")
    confirmed={}
    corrections=0
    offset=44
    while offset<len(data):
        if data[offset:offset+4]!=b"GPRU": raise ValueError("malformed pass")
        n=data[offset+9]
        offset+=10
        for j in range(n):
            frame=struct.unpack_from("<i",data,offset)[0]
            if frame in confirmed: corrections+=1
            confirmed[frame]=data[offset+5:offset+133]
            offset+=261
    if offset!=len(data): raise ValueError("short pass")
    log=(evidence/"0/network.log").read_text()
    native=unique((int(f),int(h,16)) for f,h in re.findall(r"confirmed frame=(\d+) hash=([0-9a-f]{8})",log))
    count=min(max(confirmed),max(native))+1
    hash_=2166136261
    for i in range(count):
        if i not in confirmed or i not in native:
            raise ValueError("input gap")
        for x in confirmed[i]:
            hash_=((hash_^x)*16777619)&0xffffffff
        if hash_!=native[i]:
            return dict(compared=i+1,firstMismatch=i,resimulated=corrections)
    if both:
        for port in (0,64):
            if len({confirmed[i][port:port+64] for i in range(count)})<2:
                raise ValueError(f"no controller changes on port {port//64+1}")
    if export is not None:
        export.write_bytes(b"".join(confirmed[i] for i in range(count)))
    return dict(compared=count,firstMismatch=None,resimulated=corrections)


def check_journal(log, inputs):
    """Verify every complete 240-tick audit interval in one game."""
    rows=[tuple(map(int,row)) for row in re.findall(
        r"\[BO-Wii\] journal windows=(\d+) blocks=(\d+) peakTicks=(\d+)",log)]
    expected=(inputs-120)//240
    if ("journal mismatch" in log or expected<1 or len(rows)<expected or
        any(w!=(i+1)*30 or peak<=0 for i,(w,blocks,peak) in enumerate(rows)) or
        any(a[1]>b[1] or a[2]>b[2] for a,b in zip(rows,rows[1:])) or rows[-1][1]==0):
        raise ValueError("missing or inconsistent fighter journal observations")
    return dict(windows=rows[-1][0],blocks=rows[-1][1],peakTicks=rows[-1][2])
