"""Serial mixed-game tests using disposable accounts and controlled opponents.

From PPOnline, after building the native staging REL and loopback services.
Set the same environment as test_wii_staging.py. Keep raw evidence local.
"""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from mixed_trace import audit, pad_checks, check_journal, OutcomeMismatch

STAGES = (1, 2, 3, 4, 5, 6, 9, 12, 13, 28, 31, 33, 35, 45, 46)


def round_totals(log):
    """Check final timing totals against all confirmed ticks, including the tail."""
    def one(pattern):
        matches=re.findall(pattern,log)
        if len(matches)!=1:
            raise ValueError("expected one timing record per completed game")
        return tuple(map(int,matches[0]))
    ticks,start,peak,slow,very,waited,ms=one(
        r"totals ticks=(\d+) startup=(\d+) peak=(\d+) over16=(\d+) over33=(\d+) waited=(\d+) ms=(\d+)")
    repeat,miss,helped,hurt,hints,sent,taken,queued=one(
        r"prediction repeat=(\d+) misses=(\d+) helped=(\d+) hurt=(\d+) hints=(\d+) sent=(\d+) taken=(\d+) queued=(\d+)")
    setting,ping,frames,lead,early=one(
        r"delay setting=(-?\d+) ping=(\d+) frames=(\d+) lead=(\d+) early=(\d+)")
    confirmed=[int(x) for x in re.findall(r"confirmed frame=(\d+) hash=",log)]
    if not ticks or len(confirmed)!=ticks or any(i!=f for i,f in enumerate(confirmed)):
        raise ValueError("incomplete input trace")
    active=waited-int(start>0)
    if not (very<=slow<=active<ticks and (peak>0)==bool(active)
            and (peak>=17)==bool(slow) and (peak>=34)==bool(very)
            and start+max(peak,active+16*slow+17*very)<=ms<=start+peak*active):
        raise ValueError("inconsistent wait totals")
    if (repeat-helped+hurt!=miss or helped>repeat or hurt>miss or repeat+hurt>ticks
            or helped+hurt>hints or taken>ticks):
        raise ValueError("inconsistent prediction totals")
    if (early>1 or frames>9 or lead!=max(0,frames-early)
            or (setting==-3)!=(frames==0) or (setting>0 and setting!=frames)
            or (not early and (taken or queued))):
        raise ValueError("inconsistent input profile")
    return dict(ticks=ticks,setting=setting,pingMs=ping,frames=frames,lead=lead,
                early=early,earlyTaken=taken,earlyQueued=queued,hints=hints,sent=sent,
                repeatMisses=repeat,misses=miss,helped=helped,hurt=hurt,
                startupMs=start,peakAfterStartMs=peak,waitedAfterStart=active,
                waitAfterStartMs=ms-start,atLeast17=slow,atLeast34=very)


def sparse_windows(log, ticks, sustained=True, stress=False, endpoint=False):
    """Check every scheduled milestone, including a partial last window."""
    rows=[]
    page_bytes=None
    for line in log.splitlines():
        if "[BO-Wii] sparse " not in line:
            continue
        match=re.fullmatch(r"tick=(\d+) depth=(\d+) image=(\d+) hot(512)?=(\d+) bytes=(\d+) "
                           r"peak=(\d+) scan=(\d+) build=(\d+) init=(\d+)",
                           line.split("[BO-Wii] sparse ",1)[1].strip())
        if not match:
            raise ValueError("sparse capture failed or malformed")
        fields=list(match.groups())
        unit=int(fields.pop(3) or 1024)
        if page_bytes is not None and unit!=page_bytes:
            raise ValueError("changed sparse page size")
        page_bytes=unit
        row=list(map(int,fields))
        tick,depth,image,hot,size,peak,scan,build,init=row
        if not (0<image<=(3072 if endpoint else 2048)*1024 and image%1024==0 and hot*unit<size<=736*1024
                and hot<=image//unit and min(peak,scan,build,init)>0):
            raise ValueError("invalid sparse counters")
        if depth!=4 and rows:
            prev=rows[-1]
            if row[2:4]!=prev[2:4] or row[6:]!=prev[6:] or size<prev[4] or peak<prev[5]:
                raise ValueError("inconsistent sparse window")
        rows.append(row)
    milestones=(4,6,7,*range(8,257 if stress else 65,8)) if sustained else (4,6,7)
    expected=[(t+d,d) for t in range(240,ticks,300) for d in milestones if t+d<ticks]
    if not any(d==milestones[-1] for _,d in expected) or [(r[0],r[1]) for r in rows]!=expected:
        raise ValueError("incomplete sparse capture")
    return rows


def endpoint_counts(log,rows):
    """Window offsets include confirmed frames. Count actual scans separately."""
    counters=re.findall(r"\[BO-Wii\] capture count=(\d+) elapsed=(\d+) tick=(\d+)",log)
    if len(counters)!=len(rows) or not rows:
        raise ValueError("missing endpoint counts")
    scans=skipped=0
    prev=offset=0
    for triple,row in zip(counters,rows):
        count,elapsed,tick=map(int,triple)
        if elapsed==4:
            prev=offset=0
        if (tick,elapsed)!=(row[0],row[1]) or not 0<=count-prev<=elapsed-offset:
            raise ValueError("invalid endpoint counts")
        scans+=count-prev
        skipped+=elapsed-offset-(count-prev)
        prev,offset=count,elapsed
    return dict(scans=scans,skipped=skipped)


def correction_trial(log):
    """One divergent tick, then a verified restore and a fresh confirmed simulation."""
    marker=r"\[BO-Wii\] trial "
    begin=list(re.finditer(marker+r"begin tick=244 game=364 port=([01])\b",log))
    end=list(re.finditer(marker+r"return game=364 ok=1 ticks=(\d+)\b",log))
    if len(begin)!=1 or len(end)!=1 or len(re.findall(marker,log))!=4:
        raise ValueError("missing or duplicate correction record")
    start,finish=begin[0],end[0]
    if start.start()>=finish.start() or not int(finish[1]):
        raise ValueError("invalid correction order")
    pose=r" port=([01]) x=([a-f0-9]{8}) y=([a-f0-9]{8}) lr=([a-f0-9]{8}) action=(\d+)\b"
    def samples(prefix,part):
        rows=re.findall(prefix+pose,part)
        if len(rows)!=2 or sorted(r[0] for r in rows)!=["0","1"]:
            raise ValueError("incomplete correction samples")
        return {r[0]:r[1:] for r in rows}
    discarded=samples(marker+"sample game=364",log[start.end():finish.start()])
    confirmed=samples(r"\[BO-Wii\] pose frame=364",log[finish.end():])
    if re.search(r"\[BO-Wii\] pose frame=364 ",log[:finish.end()]):
        raise ValueError("premature confirmed sample")
    port=start[1]
    if discarded[port]==confirmed[port]:
        raise ValueError("incorrect input did not change the observed fighter")
    return dict(frame=364,port=int(port),restoreTicks=int(finish[1]),
                discarded=discarded[port],confirmed=confirmed[port])


def live_corrections(log):
    if "[BO-Wii] trial " in log:
        raise ValueError("forced input in live test")
    pending = port = resolved = None
    last = -1
    costs = []
    for row in re.findall(r"\[BO-Wii\] ((?:speculative|resolved|confirmed) [^\r\n]*)",log):
        if row.startswith("speculative "):
            m=re.fullmatch(r"speculative tick=(\d+) received=(\d+) port=([01])",row.strip())
            if not m or pending is not None:
                raise ValueError("overlapping predictions")
            pending,received,p=map(int,m.groups())
            if pending<240 or (pending-240)%300>=64 or pending<=last or received>pending or port not in (None,p):
                raise ValueError("unexpected prediction")
            port=p
        elif row.startswith("resolved "):
            m=re.fullmatch(r"resolved tick=(\d+) replay=([01]) ticks=(\d+)",row.strip())
            if not m or pending!=int(m[1]) or resolved is not None or bool(int(m[2]))!=bool(int(m[3])):
                raise ValueError("inconsistent replay")
            resolved=int(m[3])
        elif pending is not None:
            if resolved is None or not row.startswith(f"confirmed frame={pending} "):
                raise ValueError("missing confirmation")
            costs.append(resolved)
            last=pending
            pending=resolved=None
    if pending is not None or not any(costs):
        raise ValueError("no complete late correction")
    return dict(predicted=len(costs),replayed=sum(bool(t) for t in costs),peakTicks=max(costs),port=port)


def complete_set(raw,log,starts):
    ends=re.findall(r"^Desktop end ([^\r\n]*)",raw,re.M)
    return (starts>0 and len(ends)==starts and log.count("final frame=")==starts
            and all(re.fullmatch(r"\S+ \d+ game set \d+ \d+\s*",end) for end in ends))

def summarize(code, raw, sparse=False, stress=False, trial=False, predict=False):
    rec = dict(exitCode=code, passed=False)
    found = re.search(r"^Evidence (.+)$", raw, re.M)
    if not found:
        raise RuntimeError("Staging failed before launching a pair. Inspect the local log.")
    ev = Path(found[1])
    network = ev / "0/network.log"
    rec["desktopWarningPCs"] = sorted(set(re.findall(
        r"PC = (0x[0-9a-fA-F]{8})", "\n".join(x for x in raw.splitlines() if x.startswith("Desktop memory ")))))
    # A warning need not contain a program counter. Require a complete
    # diagnostic for candidate desktop plugins even on a zero exit.
    hashes=re.findall(r"^Desktop test REL SHA256 ([a-f0-9]{64})\s*$",raw,re.M)
    diagnostic=re.findall(r"^Desktop diagnostic (\d+) memory warnings",raw,re.M)
    installed=re.findall(r"^Desktop installed REL SHA256 ([a-f0-9]{64})\s*$",raw,re.M)
    rec["desktopInstalledRel"]=installed[0] if len(installed)==1 else None
    rec["desktopTestRel"]=hashes[0] if len(hashes)==1 else None
    rec["desktopWarningCount"]=int(diagnostic[0]) if len(diagnostic)==1 else None
    if not network.is_file():
        # A process crash may take out the relay before its log is
        # collected. Preserve the failed case without certifying it.
        rec.update(missingNetworkLog=True, games=[], construction=[],
                   sampleAgreement=False, taskMismatch=None, nativeFault=None,
                   runnerError="Tk thread cleanup" if "Tcl_AsyncDelete" in raw else "missing evidence")
        return rec
    log = network.read_text()
    clean=("Desktop memory " not in raw and not any(map(int,diagnostic)))
    if "Desktop test REL" in raw:
        clean=clean and len(hashes)==1 and not installed and diagnostic==["0"]
    if "Desktop installed REL" in raw:
        clean=clean and len(installed)==1 and not hashes and diagnostic==["0"]
    rec["wiiWarnings"]=log.count("Warning: Unable to resolve")
    rec["wiiWarningPCs"]=sorted(set(re.findall(r"Warning: Unable to resolve [^\n]*? PC ([a-fA-F0-9]{8})",log)))
    rec["nativeFault"] = any(x in log for x in ("Unhandled Exception", "Invalid read", "Invalid write")) or "Wii memory fault" in raw
    rec["taskMismatch"] = "task mismatch" in log
    rec["failedStarts"] = log.count("desktop start failed")
    rec["aborted"] = "simulation aborted" in log
    rec["starts"] = log.count("desktop started ms=")
    rec["staling"] = sorted(set(re.findall(
        r"staling tick=\d+ mode=(\d+ flags=[0-9a-f]+ penalty=[0-9a-f]+)",log)))
    rec["gameSet"] = complete_set(raw,log,rec["starts"])
    rec["history"] = "four histories" in raw
    rec["sessions"] = "PC survives game logout" in raw
    rec["classic"] = "Classic tick, early used and queued" in raw
    rec["construction"] = [list(map(int,x)) for x in re.findall(r"construct stage=(\d+) variant=(\d+)", log)]
    rec["relay"] = [list(map(int,x)) for x in re.findall(
        r"Relay packets to each side and dropped \[(\d+), (\d+), (\d+)\]", raw)]
    rec["waits"] = [list(map(int,x)) for x in re.findall(
        r"control tick=(\d+) .*?waited=(\d+) totalMs=(\d+) peakMs=(\d+)", log)]
    def numbers(pattern):
        return [list(map(int,row)) for row in re.findall(pattern,log)]
    rec["fileLoads"]=numbers(r"file stage=(\d+) substage=(\d+) index=(\d+)")
    rec["capacity"]=numbers(r"capacity tick=(\d+) network=(\d+) fighter1=(\d+) fighter2=(\d+)")
    rec["fullHeapAudit"]=numbers(r"full heap tick=(\d+) bytes=(\d+) blocks=(\d+) peakTicks=(\d+) restores=(\d+)")
    rec["earlyAcks"]=numbers(r"ack tick=(\d+) early=(\d+) sent=(\d+) acked=(\d+)")
    rec["ackWaits"]=numbers(r"ack wait tick=(\d+) elapsed=(\d+) ack=(\d+)")
    rec["submitFailures"]=numbers(r"submit failed tick=(\d+) sent=(\d+) ack=(\d+) next=(\d+) received=(\d+) stopped=(\d+) conflict=(\d+)")
    rec["postStart"]=numbers(r"waits tick=(\d+) start=(\d+) peakAfterStart=(\d+) atLeast17=(\d+) atLeast34=(\d+)")
    rec["wordUsage"]=numbers(r"words tick=(\d+) staticBytes=(\d+) undoBytes=(\d+) limit=(\d+)")
    rec["heapUsage"]=numbers(r"costs tick=(\d+) capturePeak=\d+ restoreAll=\d+ totalBlocks=(\d+)")
    rec["heapCosts"]=numbers(r"costs tick=(\d+) capturePeak=(\d+) restoreAll=(\d+)")
    rec["overflow"]=numbers(r"full overflow tick=(\d+) limit=(\d+)")
    rec["delay"]=[dict(zip(("setting","pingMs","frames","lead","early"),row)) for row in
                  numbers(r"delay setting=(-?\d+) ping=(\d+) frames=(\d+) lead=(\d+) early=(\d+)")]
    rec["bookings"]=numbers(r"early tick=(\d+) used=(\d+) queued=(\d+)")
    count=2 if "[BO-Wii] rematch game=2" in log else 1
    rec["games"]=[]
    rec["sampleAgreement"]=False
    try:
        for index in range(count):
            path=ev if count==1 else ev/f"game{index+1}"
            try:
                trace=audit(path)
            except OutcomeMismatch as exc:
                rec["outcomeConflict"]=True
                trace=exc.trace
            pads=pad_checks(path,both=True)
            part=(path/"0/network.log").read_text()
            segment=dict(trace=trace,pads=pads)
            if "totals ticks=" in part or "prediction repeat=" in part:
                segment["timing"]=round_totals(part)
                if pads["compared"]!=segment["timing"]["ticks"]:
                    raise ValueError("desktop trace ended before the last confirmed input")
            endpoint="[BO-Wii] endpoint " in part
            if endpoint or sparse or stress or "[BO-Wii] sparse " in part:
                segment["sparsePageBytes"]=512 if " hot512=" in part else 1024
                try:
                    if (trial or predict) and not endpoint:
                        raise ValueError("no confirmed endpoints")
                    segment["endpoints" if endpoint else "sparse"]=sparse_windows(
                        part.replace("[BO-Wii] endpoint ","[BO-Wii] sparse "),pads["compared"],stress=stress,endpoint=endpoint)
                    if predict and endpoint:
                        segment["checkpoints"]=endpoint_counts(part,segment["endpoints"])
                except ValueError as exc:
                    segment["captureError"]=str(exc)
            if predict or "[BO-Wii] speculative " in part:
                try:
                    if trial or not endpoint:
                        raise ValueError("missing live endpoint")
                    segment["liveCorrections"]=live_corrections(part)
                except ValueError as exc:
                    segment["trialError"]=str(exc)
            elif trial or endpoint or "[BO-Wii] trial " in part:
                try:
                    segment["trial"]=correction_trial(part)
                except ValueError as exc:
                    segment["trialError"]=str(exc)
            rec["games"].append(segment)
            if count==1:
                rec.update(segment)
            segment["journal"]=check_journal(part,pads["compared"])
        rec["sampleAgreement"]=not rec.get("outcomeConflict") and all(
            not any(row["trace"][k] for k in ("differences","missingFrames","rngDifferences"))
            and row["pads"]["firstMismatch"] is None and row["pads"]["compared"]>=360
            for row in rec["games"])
    except (ValueError, KeyError, IndexError, OSError):
        pass
    rec["passed"]=bool(clean and not rec["wiiWarnings"] and code==0 and rec["sampleAgreement"] and rec["sessions"]
                        and not any("captureError" in g or "trialError" in g for g in rec["games"])
                        and not rec["nativeFault"] and not rec["desktopWarningPCs"]
                        and not rec["failedStarts"] and not rec["aborted"]
                        and rec["starts"]==count and not rec["taskMismatch"]
                        and raw.count("PASS desktop barrier")==count
                        and (count==1 or (rec["history"] and raw.count("Desktop end ")==2)))
    return rec


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("--stages", nargs="+", type=int, choices=STAGES, default=STAGES)
    parser.add_argument("--full-set", action="store_true")
    parser.add_argument("--stop-on-native-fault", action="store_true",
                        help="Keep the failing row and end before launching another Dolphin pair")
    parser.add_argument("--classic", action="store_true", help="Use Classic on every stage instead of alternating")
    parser.add_argument("--jitter", action="store_true", help="Apply the controlled loss profile to every stage")
    parser.add_argument("--correction-test",action="store_true",help="Require a divergent input and corrected replay at frame 364")
    parser.add_argument("--sparse-stress",action="store_true",help="Require 256 captures per full window")
    parser.add_argument("--sparse-audit", action="store_true",
                        help="Require native sparse capture evidence for each game")
    parser.add_argument("--heap-audit", action="store_true",
                        help="Check seven restores of both fighter heap copies per sampled window")
    parser.add_argument("--desktop-host", action="store_true", help="Use Direct for desktop host picks")
    parser.add_argument("--rematch", action="store_true",
                        help="Play two full games on each stage with one connection")
    parser.add_argument("--desktop-test-rel", type=Path,
                        help="Use this local build on the disposable desktop card only")
    parser.add_argument("--wii-delay",type=int,choices=range(-3,10))
    parser.add_argument("--approach", action="store_true")
    parser.add_argument("--check-companion", action="store_true")
    parser.add_argument("--friends", action="store_true")
    parser.add_argument("--lose-sync", action="store_true")
    parser.add_argument("--predict-test",action="store_true")
    parser.add_argument("--private-bridge",action="store_true")
    parser.add_argument("--wii-disc",action="store_true")
    args = parser.parse_args()
    if args.wii_disc and not args.private_bridge:
        parser.error("Wii disc test requires private bridge")
    if args.private_bridge and not args.jitter:
        parser.error("private bridge needs --jitter")
    if args.predict_test and (args.correction_test or args.sparse_stress):
        parser.error("choose one correction experiment")
    if args.correction_test or args.predict_test:
        args.sparse_audit=True
    if (args.sparse_audit or args.sparse_stress) and args.heap_audit:
        parser.error("choose one capture experiment")
    if args.lose_sync and not args.jitter:
        parser.error("withholding sync replies requires --jitter")
    if args.friends and not args.desktop_host:
        parser.error("Friends requires Direct with --desktop-host")
    env=dict(os.environ, PYTHONUTF8="1")
    if args.desktop_test_rel:
        path=args.desktop_test_rel.resolve(strict=True)
        desktop_hash=sha256(path.read_bytes()).hexdigest()
        env["BO_DESKTOP_TEST_REL"]=str(path)
    args.out.mkdir(parents=True, exist_ok=False)
    rel = Path(os.environ["PPHARNESS_PLUGIN"])
    digest = sha256(rel.read_bytes()).hexdigest()
    results = []
    for i, stage in enumerate(args.stages):
        if sha256(rel.read_bytes()).hexdigest() != digest:
            raise RuntimeError("Staging build changed during the matrix")
        flags = ["--stock", "--new-accounts", "--desktop", "--desktop-menu", "--stream",
                 "--both-pads", f"--stage-{stage}"]
        flags.extend(["--pc-host"] if args.desktop_host else ["--wii-host", "--unranked"])
        if args.desktop_test_rel:
            if sha256(path.read_bytes()).hexdigest()!=desktop_hash:
                raise RuntimeError("Desktop build changed during the matrix")
            flags.append("--desktop-test-rel")
        for extra in ("approach","check-companion","friends","lose-sync","private-bridge","wii-disc"):
            if getattr(args,extra.replace("-","_")):
                flags.append("--"+extra)
        if args.wii_delay is not None:
            flags.append(f"--wii-delay={args.wii_delay}")
        if args.heap_audit:
            flags.append("--heap-audit")
        if args.classic or i & 1:
            flags.append("--classic")
        if args.jitter or i & 2:
            flags.append("--jitter")
        if args.rematch:
            flags.append("--rematch")
        if args.full_set or args.rematch:
            flags.append("--full-set")
        print(f"Starting stage {stage}", flush=True)
        proc = subprocess.run([sys.executable, "-u", "tests/test_wii_staging.py", *flags],
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                              encoding="utf8", errors="replace", env=env)
        (args.out / f"local-{i}.log").write_text(proc.stdout, encoding="utf8")
        row = summarize(proc.returncode, proc.stdout, args.sparse_audit, args.sparse_stress, args.correction_test, args.predict_test)
        if args.desktop_test_rel and row["desktopTestRel"]!=desktop_hash:
            raise RuntimeError("Unexpected desktop test build")
        row.update(stage=stage, flags=flags, predictionRequested=args.predict_test)
        if (not row["construction"] or any(game[0]!=stage for game in row["construction"])
                or len(row["games"])!=(2 if args.rematch else 1)):
            row["passed"] = False
        if args.wii_delay is not None and (args.full_set or args.rematch):
            for game in row["games"]:
                timing=game.get("timing",{})
                if (timing.get("setting")!=args.wii_delay
                        or timing.get("early")!=int("--classic" in flags)):
                    row["passed"]=False
        results.append(row)
        path = args.out / "matrix.json"
        path.with_suffix(".tmp").write_text(json.dumps(dict(rel=digest, results=results), indent=2)+"\n")
        path.with_suffix(".tmp").replace(path)
        print(stage, "pass", row["passed"], "samples agree", row["sampleAgreement"],
              "native fault", row["nativeFault"], "scheduler mismatch", row["taskMismatch"], flush=True)
        if row.get("missingNetworkLog"):
            print("Stopping after missing network evidence",flush=True)
            break
        if args.stop_on_native_fault and row["nativeFault"]:
            print("Stopping after a native memory fault",flush=True)
            break
    return int(not all(x["passed"] for x in results))


if __name__ == "__main__":
    sys.exit(main())
