"""Run two private, disposable emulator profiles. Requires WII_STAGING=1."""
import sys
import os
import time
import re
import struct
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
import tempfile
import subprocess
import shutil
import random
import socket
import heapq
import select
import threading
from contextlib import contextmanager

@contextmanager
def relay(enabled,mixed=False):
    """Private loopback only. Delay, reorder and discard short bursts."""
    if not enabled:
        yield
        return
    stop=threading.Event()
    stats=[0,0,0]
    sync_seen=sync_lost=0
    block="--block-sync" in sys.argv
    burst="--lose-sync" in sys.argv
    rng=random.Random(3107)
    ip="127.0.0.1"
    clients=[(ip,43321),None if mixed else (ip,43322)]
    with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as a, socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as b:
        pair=[a,b]
        for i,sock in enumerate(pair):
            sock.bind((ip,43331+i))
        def serve():
            nonlocal sync_seen,sync_lost
            pending=[]
            while not stop.is_set():
                now=time.monotonic()
                while pending and pending[0][0]<=now:
                    _,i,data=heapq.heappop(pending)
                    pair[1-i].sendto(data,clients[i])
                for sock in select.select(pair,[],[],.002)[0]:
                    i=pair.index(sock)
                    try:
                        data,source=sock.recvfrom(2048)
                    except ConnectionResetError:
                        continue
                    if mixed and i==0 and clients[1] is None and source[0]==ip and source[1]>=1024:
                        clients[1]=source
                    if clients[i] is None or source!=clients[1-i]:
                        continue
                    stats[i]+=1
                    if mixed and i==1 and len(data)==7 and data[:2]==b"G\x05" and data[4]==2:
                        sync_seen+=1
                        if block or (burst and 4<=sync_seen<=6):
                            sync_lost+=1
                            stats[2]+=1
                            continue
                    if stats[i]%101 in (75,76):
                        stats[2]+=1
                        continue
                    heapq.heappush(pending,(time.monotonic()+rng.uniform(.015,.045),i,data))
        worker=threading.Thread(target=serve)
        worker.start()
        try:
            yield
        finally:
            stop.set()
            worker.join()
            print("Relay packets to each side and dropped",stats,flush=True)
            if block or burst:
                print("Wii sync replies seen and withheld",sync_seen,sync_lost,flush=True)
        if block or burst:
            if sync_lost<3:
                raise ValueError("targeted handshake loss not exercised")
        assert min(stats)>0, "test traffic did not cross the impairment relay"


from private_bridge import bridge,tag,TEST_PC

@contextmanager
def profile():
    base=tempfile.mkdtemp(prefix="bo-sim-")
    try:
        yield base
    finally:
        # On Windows the D3D driver can retain its cache after process exit.
        # Remove the private card first, then retry only the generated folder.
        for target in (Path(base)/"user/Wii/sd.raw",Path(base)):
            for attempt in range(30):
                try:
                    if target==Path(base):
                        shutil.rmtree(target)
                    else:
                        target.unlink(missing_ok=True)
                    break
                except PermissionError:
                    if attempt==29:
                        raise
                    time.sleep(1)

def split_evidence(evidence):
    source=evidence/"0/network.log"
    if not source.is_file():
        return
    for index,part in enumerate(source.read_text().split("[BO-Wii] rematch game=2")[:2]):
        folder=evidence/f"game{index+1}"
        (folder/"0").mkdir(parents=True,exist_ok=True)
        (folder/"0/network.log").write_text(part)
        recordings=list(evidence.glob(f"pc-passes.bin*.m{index}"))
        if len(recordings)==1:
            recording=recordings[0]
            (folder/recording.name).write_bytes(recording.read_bytes())


def run_pair(red,blue,unranked=False,jitter=False,scene=False,game=False,controllers=False,classic=False,desktop=False):
    from prepare_dolphin_wii import prepare,patch_sd,game_key
    forced={"--pc-host","--wii-host"}.intersection(sys.argv)
    if forced:
        if not desktop or len(forced)!=1:
            raise ValueError("choose one desktop fixture host")
        # Sarahkittyy's mm engine sorts entrants by SHA256(UUID bytes).
        # Assign our two private profiles to the seats before either joins.
        import uuid,hashlib
        red,blue=sorted((red,blue),key=lambda p:hashlib.sha256(uuid.UUID(p["uid"]).bytes).digest(),
                        reverse="--pc-host" in forced)
    if desktop and (game or scene or controllers): raise ValueError("unsupported desktop fixture")
    bridged="--private-bridge" in sys.argv
    if bridged and not (desktop and jitter and "--new-accounts" in sys.argv and forced):
        raise ValueError("Private bridge requires a disposable mixed relay pair")
    rematch="--rematch" in sys.argv
    if rematch and not (desktop and forced and
                        {"--desktop-menu","--full-set","--stream"} <= set(sys.argv)):
        raise ValueError("rematch requires a full desktop pair with an assigned host")
    stages=[arg[8:] for arg in sys.argv if arg.startswith("--stage-")]
    fixed=0
    if stages:
        value,=stages
        fixed=int(value)
        if fixed not in (1,2,3,4,5,6,9,12,13,28,31,33,35,45,46):
            raise ValueError("not a legal Project+ fixture stage")
    sixth="--variant-6" in sys.argv
    if sixth and (fixed!=33 or "--wii-host" not in forced): raise ValueError("variant 6 requires stage 33")
    if fixed and (not desktop or not forced):
        raise ValueError("stage fixture requires an assigned host")
    if "--block-sync" in sys.argv or "--lose-sync" in sys.argv:
        if not (desktop and jitter and "--desktop-menu" in sys.argv and "--new-accounts" in sys.argv):
            raise ValueError("handshake loss requires disposable mixed relay accounts")
        if "--block-sync" in sys.argv and ("--lose-sync" in sys.argv or rematch):
            raise ValueError("use block only with one game")
    delays=[int(x.split("=",1)[1]) for x in sys.argv if x.startswith("--wii-delay=")]
    if delays and (not desktop or len(delays)!=1 or not -3<=delays[0]<=9):
        raise ValueError("one Wii delay setting required in range -3..9 for desktop pairs")
    setting=delays[0] if delays else 0
    delay_tag=(setting if setting>=0 else 9-setting)<<16
    if "--heap-audit" in sys.argv:
        if not desktop:
            raise ValueError("heap audit needs a desktop pair")
        delay_tag|=1<<24
    mixed_classic=desktop and classic
    if mixed_classic:
        if "--stream" not in sys.argv or "--pc-pad-only" in sys.argv:
            raise ValueError("Classic mixed mode needs active streaming")
        classic=False
    controllers=controllers or classic
    if controllers and not game: raise ValueError("controller sampling requires --game")
    scene=scene or game
    if scene and jitter and not game: raise ValueError("Use one fixture at a time")
    dolphin=Path(os.environ["BO_STOCK_DOLPHIN"]).resolve(strict=True)
    runner=Path(os.environ.get("BO_HIDDEN_RUNNER") or Path(__file__).with_name("scene_hidden.ps1")).resolve(strict=True)
    iso=Path(os.environ["PPHARNESS_ISO"]).resolve(strict=True)
    rel=Path(os.environ["PPHARNESS_PLUGIN"]).resolve(strict=True)
    netplay=Path(os.environ["APPDATA"])/"Brawl Online/netplay"
    evidence=Path(tempfile.mkdtemp(prefix="bo-evidence-"))
    print("Evidence",evidence,flush=True)
    identities=[None,None]
    # desktop_peer owns "finished" for its own hidden desktop.
    # The two processes must be free to stop independently.
    stop=evidence/("finished-native" if desktop else "finished")
    control="--desktop-control" in sys.argv
    if control and (not desktop or "--desktop-menu" not in sys.argv or forced or jitter):
        raise ValueError("desktop control requires two automatic desktop seats")
    def seat(i):
        if control:
            from desktop_peer import search
            folder=evidence/f"desktop-{i}"
            folder.mkdir()
            return search(netplay,(red,blue)[i],(blue,red)[i]["connectCode"],runner,folder,unranked)
        if desktop and i:
            from desktop_peer import search
            try:
                return search(netplay,blue,red["connectCode"],runner,evidence,unranked)
            finally:
                stop.touch()
        auth=[red,blue][i]
        codes=[player["connectCode"].encode("ascii") for player in (auth,[red,blue][1-i])]
        assert all(0<len(code)<9 for code in codes)
        uid,key=auth["uid"].encode(),auth["playKey"].encode()
        assert 0<len(uid)<64 and 0<len(key)<256
        with profile() as base:
            user=Path(base)/"user"
            wii_image=None
            if "--wii-disc" in sys.argv:
                if not bridged:
                    raise ValueError("Wii disc trial requires private staging")
                wii_image=Path(os.environ["BO_WII_DISC_IMAGE"]).resolve(strict=True)
            prepare(netplay,iso,rel,user,wii_image)
            if scene or desktop:
                ini=user/"Config/Dolphin.ini"
                if wii_image:
                    # The disc launcher emits modal MMU alerts before the
                    # plugin loads. Log and fail these in the matrix instead.
                    ini.write_text(ini.read_text().replace("[Interface]", "[Interface]\nUsePanicHandlers = False"))
                ini.write_text(ini.read_text(encoding="utf8").replace("[Core]", "[Core]\nMMU = True"),encoding="utf8")
            if controllers or (desktop and "--stream" in sys.argv and "--pc-pad-only" not in sys.argv):
                # The test desktop has no focus. Only the two time expressions
                # below are bound. No keyboard, mouse or user pad bindings.
                with ini.open("a",encoding="utf8") as config:
                    config.write("\n[Input]\nBackgroundInput = True\n")
                # Stock Dolphin polls this emulated GC controller on its own clock.
                side="Right" if i==0 else "Left"
                (user/"Config/GCPadNew.ini").write_text(
                    "[GCPad1]\nDevice = DInput/0/Keyboard Mouse\n"
                    f"Main Stick/{side} = timer({2+i})\nC-Stick/Up = timer({3+i})\n",encoding="utf8")
                if desktop and ((unranked and os.environ.get("BO_TRAINING_TEST")=="1")
                                or (not unranked and os.environ.get("BO_INVITE_TEST")=="1")):
                    if "--new-accounts" not in sys.argv or mixed_classic:
                        raise ValueError("training trial requires private GC accounts")
                    (user/"Config/GCPadNew.ini").write_text(
                        "[GCPad1]\nDevice = DInput/0/Keyboard Mouse\n"
                        "Buttons/A = (timer(1800) < 0.004) & (timer(1.5) > 0.85)\n"
                        "Main Stick/Up = (timer(180) > 0.1) & (timer(2.5) > 0.90)\n",encoding="utf8")
                if mixed_classic or (classic and i):
                    (user/"Config/WiimoteNew.ini").write_text(
                        "[Wiimote1]\nSource = 1\nDevice = DInput/0/Keyboard Mouse\nExtension = Classic\n"
                        # A Wii launcher transition can disconnect the remote.
                        # A Wii Remote button requests reconnect in Dolphin.
                        + ("Buttons/1 = timer(2)\n" if wii_image else "") +
                        "Classic/Left Stick/Left = timer(3)\nClassic/Right Stick/Up = timer(4)\n",
                        encoding="utf8")
            if desktop: print("Wii game key",game_key(user/"boot.dol",user/"Wii/sd.raw"))
            patch_sd.patch_image(user/"Wii/sd.raw",[(struct.pack(">II64s256s9s9s64sBB",(21 if mixed_classic else 19 if desktop else 1)+int(unranked)+(4 if desktop else 2)*int(jitter)+4*int(scene)+2*int(game)+4*int(controllers)+4*int(classic)+256*int(rematch)+delay_tag,i,uid,key,*codes,game_key(user/"boot.dol",user/"Wii/sd.raw").encode(),fixed,6 if sixth else 0)+(tag(TEST_PC) if bridged else b""),"/Project+/pf/plugins/bo-test.bin")])
            (user/"Config/Logger.ini").write_text("[Options]\nWriteToFile = True\nVerbosity = 4\n[Logs]\nOSREPORT = True\nOSREPORT_HLE = True\nIOS_NET = False\nMASTER = True\nMEMMAP = True\nPOWERPC = True\nCOMMON = True\n")
            out=evidence/str(i)
            out.mkdir()
            process=subprocess.run(["powershell.exe","-NoProfile","-File",runner,"-Exe",dolphin,
                            "-Args",f'-b -u "{user}" -e "{user / "boot.dol"}"',
                            "-StopFile",stop,"-Seconds",str((360 if game or rematch else 185 if desktop else 60)*(3 if os.environ.get("BO_SLOW_EMULATION")=="1" else 1)),"-ShotEvery","20","-ShotDir",out,*(["-Rematch"] if rematch else [])],check=False)
            if desktop and not i and stop.is_file():
                (evidence/"native-stopped").touch()
            time.sleep(2)  # Allow the stopped process to release shader files.
            log=(user/"Logs/dolphin.log").read_text(errors="replace")
            from guest_fault import capture
            capture(log,out)
            process.check_returncode()
            if game or (desktop and "--full-set" in sys.argv):
                found=re.findall(r"\[BO-Result\] id=([^\s]{1,127}) port=([12])",log)
                if len(found)==(2 if rematch else 1) and len(set(found))==1:
                    identities[i]=found[0]
            relevant=[l for l in log.splitlines() if any(w in l for w in
                     ("[BO-Wii]","[PPOnline]","SO_BIND","SO_SOCKET","SO_SENDTO","Invalid","invalid","Exception","Access","Warning")) and auth["playKey"] not in l]
            (out/"network.log").write_text("\n".join([l for l in relevant if "[BO-Wii]" in l or "[PPOnline]" in l or "Exception" in l or "Warning" in l]),encoding="utf8")
            print(i,[l for l in relevant if "[BO-Wii]" in l][:20],flush=True)
            if any(any(w in line for w in ("Invalid read","Invalid write","Unhandled Exception")) for line in relevant):
                addresses=re.findall(r"(?:SRR0|DAR|DSISR|PC)\s*[:=]?\s*(?:0x)?([0-9a-fA-F]{8})",log)
                print("Wii fault addresses",addresses[-12:])
                # Keep only the numeric guest exception registers, never raw RAM or credentials.
                block=log.partition("Unhandled Exception")[2][:5000]
                regs=re.findall(r"\b(SRR0|SRR1|DAR|DSISR|LR|PC|GPR\d{1,2})\s*[:=]?\s*(?:0x)?([0-9a-fA-F]{8})\b",block)
                print("Guest exception registers",regs[:40])
                raise ValueError("Wii memory fault")
            if "desktop start failed" in log or "simulation aborted" in log:
                (evidence/"native-aborted").touch()
                if "--block-sync" in sys.argv and "desktop start failed" in log and "simulation aborted" in log:
                    if any(k in log for k in ("[BO-Result]", "final frame=", "desktop started ", "confirmed frame=")):
                        raise ValueError("gameplay or results after failed handshake")
                    return True
                raise ValueError("native simulation aborted, inspect the barrier and gameplay log")
            if "[BO-Wii] journal mismatch" in log:
                raise ValueError("PowerPC undo journal mismatch")
            if controllers or mixed_classic:
                from check_match import validate_control, validate_substage
                rounds=log.split("[BO-Wii] rematch game=2")
                if len(rounds)!=(2 if rematch else 1):
                    raise ValueError("unexpected game count")
                for index,part in enumerate(rounds):
                    if desktop:
                        validate_substage(part,index)
                        if "--heap-audit" in sys.argv:
                            from check_match import validate_heap_audit
                            validate_heap_audit(part, require_words=True)
                    if "control tick=600 " not in part: raise ValueError("missing controlled prediction data")
                    validate_control(part)
                    if (mixed_classic or (classic and i)) and "device tick=600 type=1 error=0" not in part:
                        raise ValueError("Classic Controller not connected")
                    if mixed_classic or (classic and i):
                        commits=re.findall(r"early tick=(\d+) used=(\d+) queued=(\d+)",part)
                        if not commits or min(map(int,commits[-1]))<1:
                            raise ValueError("no early Classic Controller input confirmed")
                        print("Classic tick, early used and queued",commits[-1])
            if desktop:
                print("Wii states",[line.split("[BO-Wii] ")[-1] for line in relevant
                     if "[BO-Wii] ticket=" in line or "desktop lobby" in line])
                if "--desktop-menu" in sys.argv and "desktop match frame=" not in log:
                    raise ValueError("Wii gameplay entry missing")
                if forced and f"desktop lobby host={int('--wii-host' in forced)} " not in log:
                    raise ValueError("matchmaker assigned unexpected role")
                if "--stream" in sys.argv and ("play=240 " not in log or "desktop started " not in log):
                    raise ValueError("native input stream missing")
                if ("--full-set" in sys.argv and
                    (os.environ.get("BO_TRAINING_TEST")=="1" or os.environ.get("BO_INVITE_TEST")=="1")):
                    after=log.rpartition("[BO-Wii] game set frame=")
                    if not after[1] or "[BO-Wii] postgame grid stable" not in after[2] or "[BO-Wii] screen=5 " in after[2]:
                        raise ValueError("native character grid did not recover after Game Set")
                if "variant accepted=0" in log:
                    raise ValueError("host initialization mismatch")
                return any("[BO-Wii] desktop lobby " in l for l in relevant)
            if game and not any("anchor tick=600 " in l for l in relevant):
                raise ValueError("pad restore diagnostics missing")
            if game and not any("play=600 " in l for l in relevant):
                return False
            if scene and any("Invalid read" in line or "Invalid write" in line or "Unhandled Exception" in line for line in relevant):
                return False
            if scene and not all(any(f"fighter port={port} " in line and "gameframe=240" in line for line in relevant) for port in (0,1)):
                return False
            # An on-time peer can consume every pad without a correction.
            return any("verified=600" in l and " hints=0" not in l for l in relevant)
    try:
        with relay(jitter,desktop), bridge(bridged), ThreadPoolExecutor(2) as pool:
            ok=list(pool.map(seat,(0,1)))
    finally:
        # Both processes have closed. Preserve partial evidence even
        # when one side ended before the other or the barrier timed out.
        if desktop and not control and rematch:
            split_evidence(evidence)
    if control:
        if not all(ok):
            raise RuntimeError(f"Desktop control incomplete {ok}")
        warnings=[i for i in (0,1) if (evidence/f"desktop-{i}/desktop-unexpected-warning").exists()]
        if warnings: raise ValueError(f"desktop-only baseline memory warning at seats {warnings}")
        print("PASS desktop-only control")
        return None
    if "--block-sync" in sys.argv:
        if ok!=[True,False] or not (evidence/"native-aborted").is_file():
            raise ValueError("did not observe a controlled handshake abort")
        print("PASS isolated start failure without gameplay or native results")
        return None
    if not all(ok):
        raise RuntimeError(f"Native P2P not confirmed {ok}")
    if desktop:
        if "--desktop-menu" in sys.argv:
            log=(evidence/"0/network.log").read_text()
            if rematch:
                first,second=log.split("[BO-Wii] rematch game=2")
                # Retain both games for diagnosis even if the first disagrees.
                for index,part in enumerate((first,second)):
                    check_desktop_game(evidence/f"game{index+1}",part,fixed,sixth)
            else:
                check_desktop_game(evidence,log,fixed,sixth)
        if "--full-set" in sys.argv and "--stream" in sys.argv:
            return evidence,identities,red["uid"]
        if (evidence/"desktop-unexpected-warning").exists():
            raise ValueError("unexpected desktop memory warning")
        if "--desktop-menu" not in sys.argv:
            print("PASS desktop gameplay backend and native Wii lobby connected")
        return
    if game:
        from check_match import compare
        compare(evidence)
    print("PASS native stock Dolphin and 600 synthetic frames on both sides")
    if game:
        print("PASS two stock clients, scripted lockstep through Game Set and character select")
        return evidence,identities


def check_desktop_game(evidence,log,fixed,sixth):
    if "--stream" in sys.argv:
        from mixed_trace import check_lookups
        check_lookups(log)
    if fixed and f"desktop setup stage={fixed} " not in log:
        raise ValueError("fixture stage was not selected")
    if sixth and "construct stage=33 variant=6 " not in log:
        raise ValueError("requested variant did not load")
    from desktop_peer import compare_setup
    size=compare_setup(log,(evidence/"desktop-key").read_text())
    hashes=set(re.findall(r"setup hash=([0-9a-f]{16})",log))
    if hashes!={(evidence/"desktop-hash").read_text()}:
        raise ValueError("Wii hash disagrees with the desktop")
    print("PASS desktop barrier and native setup",size,"bytes")
    if "--stream" in sys.argv:
        from mixed_trace import audit,pad_checks,check_journal
        trace=audit(evidence)
        print("Desktop fighter comparison",trace,flush=True)
        pads=pad_checks(evidence,both="--both-pads" in sys.argv)
        print("Desktop controller comparison",pads,flush=True)
        print("Wii journal",check_journal(log,pads["compared"]),flush=True)
        if "--full-set" in sys.argv:
            deciding=int((evidence/"desktop-set").read_text())
            if deciding<360 or pads["compared"]<=deciding:
                raise ValueError("missing deciding frame inputs")
        if pads["compared"]<360 or pads["firstMismatch"] is not None:
            raise ValueError("controller parity failed")
        if trace["missingFrames"] or trace["differences"] or trace["rngDifferences"]:
            raise ValueError("game state parity failed")
    if "--full-set" in sys.argv and "[BO-Wii] final frame=" not in log:
        raise ValueError("no native Game Set")
