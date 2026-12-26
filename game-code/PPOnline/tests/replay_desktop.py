"""Offline comparison of Sarahkittyy's original and confirmed-input pass logs.

Only use locally captured states from isolated staging. Never publish a
Dolphin state or a raw recording. Output is counts and frame numbers only.
"""
from pathlib import Path
import argparse
import json
import os
import subprocess
import sys
import tempfile
import time


def moves(c,port):
    # P+ 3.2.1 ftOwner data + 0xcc8 passed into 808e006c by
    # 808e0ff4. Only observe while paused in the private replay.
    def valid(a,n):
        return not a%4 and (0x80004000<=a<=0x81800000-n or 0x90000000<=a<=0x93400000-n)
    entries=c.read_u32(0x80624780)
    if not valid(entries,4*0x244):
        return
    owner=0
    ident=None
    for i in range(min(c.read_u32(0x80624784),4)):
        entry=entries+i*0x244
        if c.read_u32(entry+0x58)==port and c.read_u32(entry+4)!=0xffffffff:
            fighter=c.read_u32(entry+0x34+8*(c.read_u8(entry+10)&3))
            if valid(fighter,0x2c):
                ident=(c.read_u32(entry+4),c.read_u32(fighter+0x28))
            owner=c.read_u32(entry+0x28)
            break
    if not valid(owner,4):
        return
    data=c.read_u32(owner)
    if not valid(data,0xd41) or c.read_u32(data+0xcc8)!=0x80b23930:
        return
    index=c.read_u16(data+0xcd0)
    head=(index>>11)%9
    return f"{index:04x}",c.read_mem(data+0xcd4+head*12,8).hex(" ",4),c.read_u8(data+0xd40),ident


def run(folder, flat, raw, disable_staling=False, trace_moves=False):
    root=Path(__file__).resolve().parents[3]
    sys.path[:0]=[str(root/"harness"),str(root/"harness/tools")]
    exe=Path(os.environ["APPDATA"])/"Brawl Online/netplay/Dolphin.exe"
    os.environ["PPHARNESS_DOLPHIN"]=str(exe)
    import gameplay_rollback as G
    import gprb_passlog as PL
    from ppharness.instance import find_free_port
    from ppharness.client import HarnessClient
    from prepare_dolphin_wii import fat32,patch_sd
    state=(folder/"countdown.sav").resolve(strict=True)
    log,=folder.glob("pc-passes.bin*.m*")
    rows=json.loads((folder/"frames.json").read_text())
    final=int((folder/"desktop-set").read_text())+120
    baseline={r[0]:r for r in rows}
    inst=G.make_instance("wii-audit",video="D3D",cpu_thread=False,
        config=["Dolphin.Core.EmulationSpeed=0"],dolphin_ini={
        "Online":{"UseDevServer":True,"DevAccountsUrl":"http://127.0.0.1:18184",
                  "MatchmakingPort":43314,"SaveReplays":False,"StreamGames":False},
        "Interface":{"UsePanicHandlers":False}})
    c=child=None
    with tempfile.TemporaryDirectory() as tmp:
        stop=Path(tmp)/"finished"
        try:
            header,updates=PL.read(str(log))
            # The live network handshake may already own frame zero. Offline
            # playback needs its own save before a load targeting that frame.
            first=updates[0]
            needs_zero=not first[1] and any(
                depth and passes and passes[0][0]==0 for depth,_,passes in updates)
            if flat or (needs_zero and not raw):
                if flat:
                    confirmed=PL.final_inputs(updates)
                    for update in updates:
                        update[0]=0
                        update[2]=[[f,keep,confirmed[f]] for f,keep,_ in update[2][-1:]]
                else:
                    if first[0] or not first[2] or first[2][0][0]!=0:
                        raise ValueError("Invalid initial pass")
                    first[1]=1
                    print("Restoring frame-zero save flag in private replay copy",flush=True)
                log=Path(tmp)/"local.bin"
                PL.write(str(log),header,updates)
            expected=sum(int(u[0]>0) for u in updates)
            inst.boot="netplay"
            inst.port=find_free_port()
            if (inst.user_dir/"Online/user.json").exists():
                raise RuntimeError("Expected an isolated offline instance")
            card=inst.user_dir/"Wii/sd.raw"
            if card.is_symlink() or card.stat().st_nlink!=1:
                raise RuntimeError("Expected a disposable card")
            plugin="/Project+/pf/plugins/PPOnline.rel"
            with (exe.parent/"pponline-sd/sd.raw").open("rb") as f:
                data=fat32.Fat32(f).read_file(plugin)
            if not data or b"bo-test.bin" in data:
                raise RuntimeError("Desktop plugin unavailable")
            patch_sd.patch_image(card,[(data,plugin)])
            args=inst.build_args()
            pos=args.index("-p")
            args[pos:pos+2]=["-b"]
            if Path(args[0]).resolve()!=exe.resolve():
                raise RuntimeError("Unexpected executable")
            child=subprocess.Popen(["powershell.exe","-NoProfile","-File",
                Path(__file__).with_name("scene_hidden.ps1"),"-Exe",exe,
                "-Args",subprocess.list2cmdline(args[1:]),"-Seconds","175",
                "-ShotDir",tmp,"-ShotEvery","0","-StopFile",stop])
            c=HarnessClient.connect_with_retry(inst.port,total_timeout=45,
                is_alive=lambda:child.poll() is None,timeout=15)
            G.load_fixture(c,state,timeout=45)
            # Controlled P+ 3.2.1 counterfactual only. Never change the
            # source state, live match, or acceptance criteria.
            if disable_staling:
                manager=c.read_u32(0x80b87c28)
                if not (0x80000000<=manager<0x817fff90 or 0x90000000<=manager<0x93ffff90):
                    raise RuntimeError("Unknown fighter manager")
                flags=c.read_u8(manager+0x6e)
                if c.read_u32(0x804e2194)!=0 or not flags&8:
                    raise RuntimeError("Expected standard Versus staling")
                print("Diagnostic only. Versus staling disabled for this replay",flush=True)
                c.write_mem(0x804e2194,(2).to_bytes(4,"big"))
            c.call("frame_trace_config",enabled=True)
            c.call("gprb_synctest",distance=7,region_set="gp-v29",hash_regions=False,
                   start_frame=120,replay_path=str(log.resolve()),ports=3)
            c.resume()
            prior=[None,None]
            until=time.monotonic()+95
            while time.monotonic()<until:
                time.sleep(.12 if trace_moves else .25)
                if trace_moves:
                    c.pause()
                    try:
                        for port in (0,1):
                            observed=moves(c,port)
                            if observed and observed!=prior[port]:
                                print("Desktop queue",c.read_u32(0x901812a4),port,*observed,flush=True)
                                prior[port]=observed
                    finally:
                        c.resume()
                s=c.call("gprb_status")
                if s["phase"] in ("ended","error","idle"):
                    break
            trace=c.call("frame_trace",since=120)["rows"]
            actual={r[0]:r for r in trace}
            print("Replay", "confirmed" if flat else "raw" if raw else "replay",s["phase"],
                  len(trace),s.get("current_frame"),s.get("rollbacks"),flush=True)
            if not trace or s["phase"]!="ended":
                raise RuntimeError("Replay incomplete")
            frames=range(121,final+1)
            if any(f not in actual or f not in baseline for f in frames):
                raise RuntimeError("Missing replay frames")
            poses=[f for f in frames if actual[f][11][:12]!=baseline[f][11][:12]]
            rng=[f for f in frames if actual[f][4:7]!=baseline[f][4:7]]
            print("Compared",len(frames),"fighter differences",len(poses),poses[:1],
                  "RNG differences",len(rng),rng[:1],flush=True)
            if disable_staling:
                from mixed_trace import audit
                print("Diagnostic against original Wii trace",audit(folder, replay_rows=trace))
                return False  # altered simulation cannot certify the match
            return not poses and not rng and s.get("rollbacks")==expected
        finally:
            if c:
                try:
                    c.quit()
                except Exception:
                    pass
                c.close()
            stop.touch()
            if child:
                child.wait(timeout=20)
            inst.cleanup(True)


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("folder",type=Path)
    modes=parser.add_mutually_exclusive_group()
    modes.add_argument("--flat",action="store_true")
    modes.add_argument("--raw",action="store_true",help="Replay unmodified, even without the initial save")
    modes.add_argument("--disable-staling",action="store_true",
                       help="Diagnostic only. Exit nonzero even if the modified replay agrees.")
    parser.add_argument("--trace-moves",action="store_true",
                        help="Sample repeated move history in a local 3.2.1 replay")
    args=parser.parse_args()
    sys.exit(int(not run(args.folder,args.flat,args.raw,args.disable_staling,args.trace_moves)))
