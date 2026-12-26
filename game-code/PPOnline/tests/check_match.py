"""Compare in-game evidence without distributing profiles or game data."""
from pathlib import Path
import re

def validate_heap_audit(log, require_words=False):
    rows=re.findall(r"full heap tick=(\d+) bytes=(\d+) blocks=(\d+) peakTicks=(\d+) restores=(\d+)",log)
    if not rows or "full overflow" in log:
        raise ValueError("missing or overflowing full fighter heap audit")
    pooled=re.findall(r"costs tick=(\d+) capturePeak=\d+ restoreAll=\d+ totalBlocks=(\d+)",log)
    if pooled and len(rows)!=len(pooled):
        raise ValueError("missing pooled heap cost")
    words=re.findall(r"words tick=(\d+) staticBytes=(\d+) undoBytes=(\d+) limit=(\d+)",log)
    if (require_words or words) and (len(words)!=len(rows) or not pooled):
        raise ValueError("missing word journal evidence")
    for i,row in enumerate(rows):
        tick,size,high,ticks,restores=map(int,row)
        limit=192
        if pooled:
            sample,limit=map(int,pooled[i])
            if words:
                index,extra,used,capacity=map(int,words[i])
                if (index!=tick or extra!=15264 or capacity!=73728 or used>capacity
                        or used%4 or not 12*limit<=used<=72*limit or size<=16192):
                    raise ValueError("invalid word journal usage")
            if sample!=tick or (not words and limit>1344) or limit>7*high:
                raise ValueError("invalid pooled heap occupancy")
        if (tick!=247+i*300 or size<=0 or size%64 or size>1048576 or not 0<high<=limit
                or not ticks or restores!=7):
            raise ValueError("invalid fighter heap audit")
    print("Verified fighter heap windows",len(rows),"restores",7*len(rows),flush=True)


def validate_substage(log, index):
    loads=list(re.finditer(r"file stage=(\d+) substage=(\d+) index=(\d+)",log))
    stage=re.search(r"construct stage=(\d+) variant=(\d+) STEX=53544558 flags=([0-9a-fA-F]+) op=(\d+) range=(\d+) picked=(\d+)",log)
    if not stage:
        if loads or "desktop setup stage=5 " in log:
            raise ValueError("missing STEX construction evidence")
        return
    kind,variant,flags,operation,count,picked=stage.groups()
    random_pick=not (int(flags,16)&0x28) and int(operation) not in (0,255) and int(count)>0
    if not random_pick:
        if loads:
            raise ValueError("unexpected substage override")
        return
    if not loads or any(m.groups()!=(kind,variant,str(index)) or m.start()>stage.start() for m in loads):
        raise ValueError("missing or inconsistent file selection before stage construction")
    if variant!=picked or int(picked)>=int(count):
        raise ValueError("constructed substage disagrees with the selected file")
    print("Verified file stage",kind,"variant",variant,"index",index,flush=True)


def validate_control(log):
    controls=re.findall(r"control tick=(\d+) repeat=(\d+) helped=(\d+) hurt=(\d+) waited=(\d+) totalMs=(\d+) peakMs=(\d+)",log)
    samples=re.findall(r"samples tick=(\d+) reads=(\d+) changes=(\d+) hints=(\d+) misses=(\d+) sent=(\d+)",log)
    if not controls and not samples:
        return
    if len(samples)!=len(controls):
        raise ValueError("missing suggestion control sample")
    for i,(control,sample) in enumerate(zip(controls,samples)):
        tick,repeat,helped,hurt,waited,total,peak=map(int,control)
        t,reads,changes,hints,misses,sent=map(int,sample)
        if (tick!=t or t!=600*i or repeat-helped+hurt!=misses or helped>repeat
            or misses>tick+1 or repeat>tick+1 or peak>total or waited>tick+1
            or waited>total or changes>reads or sent>reads):
            raise ValueError("inconsistent suggestion diagnostics")
    if len(samples)<2 or min(reads,changes,hints,sent)<10:
        raise ValueError("insufficient suggestion samples")
    print("prediction through",tick,"repeat misses",repeat,"suggestion misses",misses,
          "helped",helped,"hurt",hurt,"waited",waited,"total ms",total,"peak ms",peak)

def trace(folder):
    log=(folder/"network.log").read_text(encoding="utf8")
    if any(t in log for t in ("Unhandled Exception","Invalid read","Invalid write",
                              "play session lost","play timeout","submit failed","mismatch")):
        raise ValueError("runtime fault in "+str(folder))
    passes=[int(n) for n in re.findall(r"anchor tick=\d+ passes=(\d+)",log)]
    if passes and (len(passes)<2 or passes[-1]==0 or any(a>b for a,b in zip(passes,passes[1:]))):
        raise ValueError("pad thread did not restore confirmed input")
    ends=re.findall(r"game set frame=(\d+)",log)
    if len(ends)!=1 or "screen=2 " not in log.split("game set frame=")[-1]:
        raise ValueError("expected Game Set and return to character select")
    # Ignore frozen post-match counters after Game Set. During gameplay
    # a frame may be logged twice, but must never change under lockstep.
    log=log.split("game set frame=")[0]
    def unique(samples):
        result={}
        for key,value in samples:
            if key in result and result[key]!=value:
                raise ValueError(f"conflicting samples at {key}")
            result[key]=value
        return result
    pads=unique((int(n),(int(f),h)) for n,f,h in re.findall(r"play=(\d+) game=(\d+) hash=([a-f0-9A-F]+)",log))
    fighters=unique(((int(f),int(p)),(int(s),d)) for p,s,f,d in re.findall(
        r"fighter port=(\d+) stocks=(\d+) gameframe=(\d+) damage=([a-f0-9A-F]+)",log))
    states=unique((int(f),s) for f,s in re.findall(r"state frame=(\d+) (rng=[^\r\n]+)",log))
    poses=unique(((int(f),int(p)),s) for f,p,s in re.findall(
        r"pose frame=(\d+) port=(\d+) (x=[a-fA-F0-9]+ y=[a-fA-F0-9]+ lr=[a-fA-F0-9]+ action=\d+)",log))
    return pads,fighters,int(ends[0]),states,poses

def compare(folder):
    x,y=(trace(folder/str(i)) for i in (0,1))
    if x[2]!=y[2] or x[2]<240:
        raise ValueError(f"Game Set frames differ or too early {x[2]} {y[2]}")
    print("Game Set at",x[2],"on both peers")
    for label,index in (("pad hashes",0),("fighter samples",1),("RNG and serial",3),("positions and actions",4)):
        a,b=x[index],y[index]
        if not a or not b:
            raise ValueError("no "+label)
        limit=max(max(a),max(b))
        keys=sorted(k for k in a.keys() | b.keys() if k<=limit)
        for k in keys:
            if a.get(k)!=b.get(k):
                raise ValueError(f"{label} differ at {k}: {a.get(k)} != {b.get(k)}")
        print(label,len(keys),"matching through",limit)
    pads,fighters,end,states,poses=x
    if set(pads)!=set(range(120,end-119,120)) or any(f!=119+n for n,(f,h) in pads.items()):
        raise ValueError("incomplete input run")
    if set(states)!=set(range(120,end,30)):
        raise ValueError("incomplete RNG trace")
    if fighters.keys()!=poses.keys() or any((f,p) not in fighters for f in range(120,end,30) for p in (0,1)):
        raise ValueError("incomplete fighter sample set")

if __name__=="__main__":
    import sys
    compare(Path(sys.argv[1]))
