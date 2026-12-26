"""Measure changes across adjacent emulated fields in a private offline P+ match.

Sarahkittyy's gameplay region configuration guides this estimate. The result
includes named heaps and static ranges only, without dynamically discovered
REL and audio sections. Never persist RAM, per-page hashes or account data.
"""
from pathlib import Path
import argparse
import json
import os
import subprocess
import sys
import tempfile
import time


def coverage(heaps, spec, chunk):
    selected = set()
    for heap in heaps:
        if heap.name in spec["heaps"] and heap.name not in spec.get("remove_heaps", []):
            selected.update(range(heap.start // chunk, (heap.end + chunk - 1) // chunk))
    for key in ("add", "remove"):
        for address, size, *_ in spec[key]:
            lo, length = int(address, 16), int(size, 16)
            blocks = range(lo // chunk, (lo + length + chunk - 1) // chunk)
            if key == "add":
                selected.update(blocks)
            else:
                selected.difference_update(blocks)
    return selected


def measure(c, brawl, spec, chunk, samples):
    c.pause()
    heaps = brawl.read_heap_table(c.read_mem)
    if not heaps or not any(h.name == "Fighter1Instance" for h in heaps):
        raise RuntimeError("not in a match")
    selected = coverage(heaps, spec, chunk)
    fighters = [h for h in heaps if h.name in ("Fighter1Instance","Fighter2Instance")]
    if len(fighters)!=2 or sum(h.size for h in fighters)>16*1024*1024:
        raise ValueError("expected two bounded fighter instances")
    captures = []
    prev = None
    frames, counts, union, window = [], [], set(), []
    for i in range(samples + 1):
        if i:
            c.frame_advance()
        frame = brawl.read_frame_counters(c.read_mem)["game_frame"]
        if i<=7:
            captures.append(b"".join(c.read_mem(h.start,h.size) for h in fighters))
        data = c.call("mem_chunk_hashes", chunk=chunk, timeout=30)
        if prev is not None:
            changed = set()
            all_count = 0
            for bank, base in (("mem1", 0x80000000), ("mem2", 0x90000000)):
                if len(data[bank]) != len(prev[bank]) or not data[bank]:
                    raise ValueError("bank size changed")
                for index, (old, new) in enumerate(zip(prev[bank], data[bank])):
                    if old != new:
                        all_count += 1
                        page = base // chunk + index
                        if page in selected:
                            changed.add(page)
            counts.append(dict(gameFrameStep=frame-frames[-1], allBlocks=all_count,
                               selectedBlocks=len(changed)))
            union.update(changed)
            window.append(len(changed))
        frames.append(frame)
        prev = data
    if frames[-1] <= frames[0] or not union:
        raise ValueError("no simulation observed")
    if any(t["gameFrameStep"]!=1 for t in counts):
        raise ValueError("expected adjacent simulation frames")
    with tempfile.TemporaryDirectory() as tmp:
        exe=Path(tmp)/"journal.exe"
        subprocess.run(["g++","-std=c++17","-O2","-Iinclude",
                        Path(__file__).with_name("journal_probe.cpp"),"-o",exe],check=True)
        total=int(subprocess.run([exe,str(len(captures[0]))],input=b"".join(captures),
                                 stdout=subprocess.PIPE,timeout=15,check=True).stdout)
    return dict(fighterBytes=len(captures[0]), restoredFrames=7, restored64ByteBlocks=total,
                granule=chunk, firstFrame=frames[0], lastFrame=frames[-1],
                regionEstimateBytes=chunk*len(selected), changedUnionBytes=chunk*len(union),
                peakSevenFieldsBytes=chunk*max(sum(window[k:k+7]) for k in range(len(window)-6)),
                transitions=counts)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    parser.add_argument("--versus", nargs=3, metavar=("P1","P2","STAGE"),
                        help="alternate offline replay fixture using harness names")
    parser.add_argument("--chunk", type=int, choices=(64,128,256,512,1024,4096), default=256)
    parser.add_argument("--samples", type=int, default=24)
    parser.add_argument("--regions",action="store_true",help="Validate the full gp-v29 byte ranges offline")
    parser.add_argument("--countdown",type=Path,
                        help="Load a private staging countdown.sav with its installed desktop plugin")
    parser.add_argument("--offline-replay",type=int,choices=range(2,8))
    parser.add_argument("--pending",action="store_true",
                        help="receive the correction before the last transition is committed")
    parser.add_argument("--held",action="store_true",
                        help="hold incorrect input through correction, including long windows")
    parser.add_argument("--small-journal",action="store_true")
    parser.add_argument("--powerpc",action="store_true")
    parser.add_argument("--sliced-resources",action="store_true",help="Use the mixed PowerPC probe schedule and parity map")
    parser.add_argument("--trim-resources",action="store_true")
    parser.add_argument("--second-port",action="store_true")
    variants=parser.add_mutually_exclusive_group()
    variants.add_argument("--attack",action="store_true")
    variants.add_argument("--sweep",action="store_true")
    args = parser.parse_args()
    if args.sliced_resources and (not args.trim_resources or args.small_journal):
        parser.error("--sliced-resources requires --trim-resources and its own journal configuration")
    if args.powerpc and (not args.trim_resources or not args.offline_replay):
        parser.error("PowerPC probe requires --trim-resources --offline-replay DEPTH")
    if (args.attack or args.sweep or args.second_port or args.trim_resources) and not args.offline_replay:
        parser.error("attack and sweep require --offline-replay")
    if (args.versus or args.small_journal or args.held or args.pending) and not args.offline_replay:
        parser.error("--versus, --held, --pending and --small-journal require --offline-replay")
    if args.offline_replay and (args.regions or args.countdown):
        parser.error("replay requires a fresh offline game")
    if args.countdown and not args.regions:
        parser.error("--countdown requires --regions")
    if args.regions and (args.samples>32 or args.chunk!=64):
        parser.error("use --chunk 64 and 7..32 samples for the region audit")
    if args.samples < 7 or args.output.exists():
        parser.error("use at least seven samples and a new output file")
    root = Path(__file__).resolve().parents[3]
    sys.path[:0] = [str(root/"harness"), str(root/"harness/tools")]
    exe = Path(os.environ["APPDATA"])/"Brawl Online/netplay/Dolphin.exe"
    os.environ["PPHARNESS_DOLPHIN"] = str(exe)
    import gameplay_rollback as G
    import gprb_synctest as T
    from ppharness.client import HarnessClient
    from ppharness.instance import find_free_port
    from ppharness import brawl as B
    p1,p2,stage=args.versus or ("fox","samus","battlefield")
    if stage not in B.STAGE_KIND or any(name not in B.CSS_ID or B.CSS_ID[name] not in B.CSS_TO_CHAR_KIND
                                        for name in (p1,p2)):
        parser.error("unknown harness character or stage")
    spec = json.loads((root/"dolphin/Data/Sys/Rollback/gp-v29.json").read_text())
    inst = G.make_instance("wii-pressure", video="D3D", cpu_thread=False,
        config=["Dolphin.Core.EmulationSpeed=0"] if args.countdown else [],
        dolphin_ini={"Online":{"UseDevServer":True,"DevAccountsUrl":"http://127.0.0.1:18184",
                              "MatchmakingPort":43314,"SaveReplays":False,"StreamGames":False},
                     "Interface":{"UsePanicHandlers":False}})
    child = c = None
    with tempfile.TemporaryDirectory() as tmp:
        stop = Path(tmp)/"finished"
        try:
            if (inst.user_dir/"Online/user.json").exists():
                raise ValueError("expected disposable offline profile")
            inst.port = find_free_port()
            inst.boot = "netplay" if args.countdown else "offline"
            if args.countdown:
                from prepare_dolphin_wii import fat32,patch_sd
                card=inst.user_dir/"Wii/sd.raw"
                if card.is_symlink() or card.stat().st_nlink!=1:
                    raise ValueError("expected isolated SD image")
                plugin="/Project+/pf/plugins/PPOnline.rel"
                with (exe.parent/"pponline-sd/sd.raw").open("rb") as f:
                    data=fat32.Fat32(f).read_file(plugin)
                if not data or b"bo-test.bin" in data:
                    raise ValueError("expected desktop plugin")
                patch_sd.patch_image(card,[(data,plugin)])
            argv = inst.build_args()
            if Path(argv[0]).resolve() != exe.resolve():
                raise ValueError("unexpected desktop client")
            position = argv.index("-p")
            argv[position:position+2] = ["-b"]
            child = subprocess.Popen(["powershell.exe","-NoProfile","-File",
                Path(__file__).with_name("scene_hidden.ps1"),"-Exe",exe,
                "-Args",subprocess.list2cmdline(argv[1:]),"-Seconds","480" if args.regions or args.sweep else "210",
                "-ShotDir",tmp,"-ShotEvery","30","-StopFile",stop])
            c = HarnessClient.connect_with_retry(inst.port,total_timeout=45,
                is_alive=lambda:child.poll() is None, timeout=15)
            if args.countdown:
                G.load_fixture(c,args.countdown.resolve(strict=True),timeout=45)
            else:
                c.wait_state("running",timeout=45)
                T.setup_match(c,p1,p2,stage,False)
                # The stage select can still report the previous scene counter.
                B.wait_scene(c, [B.Scene.IN_MATCH], 60 * 60)
                deadline = time.monotonic()+45
                while not (320 <= (B.read_frame_counters(c.read_mem).get("game_frame") or 0) < 1500 and
                           any(h.name=="Fighter1Instance" for h in B.read_heap_table(c.read_mem))):
                    if time.monotonic()>deadline:
                        raise RuntimeError("match start timeout")
                    time.sleep(.1)
                if args.offline_replay:
                    if args.versus:
                        errors=T.check_setup(c,T.Scenario((p1,p2),stage,False))
                        if errors:
                            raise RuntimeError(f"unexpected fixture {errors}")
                    import offline_replay
                    result=offline_replay.measure(c,B,tmp,args.offline_replay,args.attack,args.sweep,int(args.second_port),args.trim_resources,args.powerpc,args.small_journal,args.held,args.pending,args.sliced_resources)
                    result["fixture"]=[p1,p2,stage]
                    result["smallJournal"]=args.small_journal
                    args.output.write_text(json.dumps(result,indent=2)+"\n")
                    if not result["matched"]:
                        raise RuntimeError("corrected branch differed from clean play")
                    return
                for port in (0,1):
                    c.pad_script(port,[{"buttons":["A"],"hold":4},{"hold":7},
                                       {"buttons":["X"],"hold":2},{"hold":6}]*20)
            if args.regions:
                import region_audit
                result=region_audit.measure(c,B,spec,args.samples)
                if args.countdown and not result["mailboxExcluded"]:
                    raise RuntimeError("missing desktop mailbox exclusion")
            else:
                result = measure(c,B,spec,args.chunk,args.samples)
            args.output.write_text(json.dumps(result,indent=2)+"\n")
            print({k:v for k,v in result.items() if k!="transitions"})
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
    main()
