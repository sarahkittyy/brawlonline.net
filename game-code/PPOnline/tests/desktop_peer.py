"""Isolated installed Brawl Online Qt client for a native Wii opponent."""
from pathlib import Path
import json
import re
import os
import subprocess
import sys
import time

# Wall time for private emulator automation on busy hosts only. Never
# change the guest clock, network timers or the evidence requirements.
_RUN_SCALE=3 if os.environ.get("BO_SLOW_EMULATION")=="1" else 1

def refresh_sample(folder,latest):
    """Compare the same frame IDs, including the last sampled input."""
    sample_path=folder/"frames.json"
    prior=json.loads(sample_path.read_text())
    if not prior:
        raise ValueError("empty desktop sample")
    first,last=prior[0][0],prior[-1][0]
    corrected=[row for row in latest if row[0]<=last]
    expected=list(range(first,last+1))
    if ([r[0] for r in corrected]!=expected or [r[0] for r in prior]!=expected
            or not latest or latest[-1][0]<last+7):
        raise ValueError("incomplete or still speculative desktop sample")
    print("Desktop refreshed through",last,"changed rows",
          sum(a!=b for a,b in zip(prior,corrected)),flush=True)
    (folder/"frames-before-refresh.json").write_text(json.dumps(prior))
    sample_path.write_text(json.dumps(corrected))


def search(netplay,account,opponent,runner,evidence,unranked):
    root=Path(__file__).resolve().parents[3]
    sys.path[:0]=[str(root/"harness"),str(root/"harness/tools")]
    os.environ["PPHARNESS_DOLPHIN"]=str(netplay/"Dolphin.exe")
    import gameplay_rollback as G
    from ppharness.client import HarnessClient
    from ppharness.instance import find_free_port
    cfg={"Online":{"UseDevServer":True,"MatchmakingPort":43314,"IPv6":False,
                    "DevAccountsUrl":"http://127.0.0.1:18184","SaveReplays":False,"StreamGames":False}}
    menu="--desktop-menu" in sys.argv
    if menu:
        # Desktop only. Match the Qt default and record the known Wi-Fi
        # CSS warnings (docs/game-code.md). Never change stock Wii checks.
        cfg["Interface"]={"UsePanicHandlers":False}
    inst=G.make_instance("wii-desktop-peer-"+evidence.name,dolphin_ini=cfg,cpu_thread=False,video="D3D" if menu else "Null")
    user=inst.user_dir
    inst.boot="netplay"
    profile_path=user/"Online/user.json"
    created=False
    child=c=None
    try:
        if menu:
            (user/"Config/Logger.ini").write_text(
                "[Options]\nWriteToFile = True\nVerbosity = 4\n[Logs]\nCOMMON = True\n"
                "MASTER = True\nPOWERPC = True\nMEMMAP = True\nBRAWLBACK = True\n",
                encoding="utf8")
            from prepare_dolphin_wii import fat32,patch_sd,game_key
            plugin="/Project+/pf/plugins/PPOnline.rel"
            local="--desktop-test-rel" in sys.argv
            if local:
                if "--new-accounts" not in sys.argv:
                    raise ValueError("desktop test plugin requires isolated accounts")
                from hashlib import sha256
                data=Path(os.environ["BO_DESKTOP_TEST_REL"]).read_bytes()
                print("Desktop test REL SHA256",sha256(data).hexdigest(),flush=True)
            else:
                # Current desktop distributions ship the plugin on User/Wii/sd.raw.
                # Only read this file from the installed card, never write it or
                # import any account material into the isolated test profile.
                from hashlib import sha256
                source=netplay/"User/Wii/sd.raw"
                if not source.exists(): source=netplay/"pponline-sd/sd.raw"
                with source.open("rb") as f:
                    data=fat32.Fat32(f).read_file(plugin)
                if data: print("Desktop installed REL SHA256",sha256(data).hexdigest(),flush=True)
            if not data or b"bo-test.bin" in data:
                raise ValueError("expected installed desktop plugin")
            card=user/"Wii/sd.raw"
            if card.is_symlink() or card.stat().st_nlink>1:
                raise ValueError("expected private desktop card")
            patch_sd.patch_image(card,[(data,plugin)])
            print("Desktop test REL" if local else "Desktop installed REL",len(data),"game key",game_key(inst.boot_path(),card))
        if profile_path.exists() or profile_path.parent.is_symlink() or profile_path.parent.is_junction():
            raise RuntimeError("desktop profile not isolated")
        profile_path.parent.mkdir(exist_ok=True)
        with profile_path.open("x",encoding="utf8") as f:
            created=True
            json.dump(account,f)
        inst.port=find_free_port()
        args=inst.build_args()
        pos=args.index("-p")
        args[pos:pos+2]=["-b"]
        if Path(args[0]).resolve()!=Path(os.environ["PPHARNESS_DOLPHIN"]).resolve():
            raise RuntimeError("unexpected client executable")
        shots=evidence/"desktop"
        shots.mkdir()
        env=os.environ.copy()
        if "--stream" in sys.argv:
            env["PPR_GPRB_RNG_LOG"]="1"
            env["PPR_GPRB_PASS_LOG"]=str(evidence/"pc-passes.bin")
        child=subprocess.Popen(["powershell.exe","-NoProfile","-File",runner,"-Exe",args[0],
                    "-Args",subprocess.list2cmdline(args[1:]),"-Seconds",str(_RUN_SCALE*(360 if "--rematch" in sys.argv else 180)),"-ShotDir",shots,"-ShotEvery","8",
                    "-StopFile",evidence/"finished"],env=env)
        c=HarnessClient.connect_with_retry(inst.port,total_timeout=45,is_alive=lambda:child.poll() is None,timeout=10)
        c.wait_state("running",timeout=40)
        start=time.monotonic()
        while not c.call("online_status")["logged_in"]:
            if time.monotonic()-start>25: raise RuntimeError("desktop login timeout")
            time.sleep(.2)
        print("Desktop signed in with isolated account")
        common=dict(session="auto",backend="gameplay",delay=2,region_set="gp-v29")
        if c.call("online_status").get("uid")!=account["uid"]:
            raise RuntimeError("unexpected desktop identity")
        if menu:
            sys.path.insert(0,str(root/"harness/tests"))
            from types import SimpleNamespace
            from test_online_game import Game,ppom
            from ppharness import brawl as B
            inst.client=c
            g=Game(inst,SimpleNamespace(display_name="Red" if evidence.name=="desktop-0" else "Blue"),evidence)
            g.shot=lambda name: print("Desktop menu",name,flush=True)
            c.online_session_backend("gameplay")
            if "--stream" in sys.argv:
                c.call("frame_trace_config",enabled=True)
            g.to_main_menu()
            g.to_online_page()
            g.to_css("unranked" if unranked else "direct")
            B.write_rules(c, stocks=4, minutes=1, items_off=True)
            ppom.allow_test_rules(c)
            if unranked:
                if os.environ.get("BO_TRAINING_TEST")=="1":
                    until=time.monotonic()+110
                    while not (evidence/"0/training-banner").exists():
                        if time.monotonic()>until or (evidence/"0/network.log").exists():
                            raise TimeoutError("Wii training banner absent")
                        time.sleep(.25)
                    print("Wii waiting room banner observed before desktop search",flush=True)
                    time.sleep(6)
                n=g.finds()
                g.press_until("START",lambda:g.finds()>n,"find opponent")
            else:
                g.open_keypad()
                g.type_code(opponent)
        elif unranked: c.call("mm_search",mode="unranked",**common)
        else: c.call("mm_search_direct",code=opponent,**common)
        retry="--rematch" in sys.argv
        round_dir=evidence/"game1" if retry else evidence
        round_dir.mkdir(exist_ok=True)
        locked=False
        was_connected=False
        move_test=menu and "--desktop-test-rel" in sys.argv and os.environ.get("BO_HAND_TEST")=="1"
        move_hand=move_test
        def exercise_hand():
            try:
                for v in [(200,128),(60,128),(128,200),(128,60)]:
                    c.pad_set(0,main=v)
                    time.sleep(.22)
            finally:
                c.pad_set(0)
        previous=None
        until=time.monotonic()+_RUN_SCALE*(100 if "--wii-disc" in sys.argv else 50)
        while time.monotonic()<until:
            if (evidence/"0/network.log").is_file():
                print("Wii trial exited before the match started",flush=True)
                return False
            if (evidence/"0/guest-fault.json").is_file():
                print("Wii guest fault before start",flush=True)
                return False
            mm=c.call("mm_status")
            gp=c.call("gprb_status")
            state=(mm["state"],gp.get("phase"),mm.get("match",{}).get("is_host") if mm.get("match") else None)
            ready=(gp.get("peer") or {}).get("lock",{}).get("ready")
            state+=(ready,gp.get("setup_hash"))
            if state!=previous:
                print("Desktop",state,flush=True)
                previous=state
            if move_hand and state[1]=="connected" and not locked:
                move_hand=False
                time.sleep(1.6)
                exercise_hand()
            if menu and ready and state[1]=="connected" and not locked:
                locked=True
                print("Desktop locked",flush=True)
                if os.environ.get("BO_INVITE_TEST")=="1" and not unranked and "--new-accounts" in sys.argv:
                    import online_set
                    online_set.wait(lambda: online_set.scene(c)=="scSelStage",120,"Direct friend stage select")
                    g.steps("wait 40")
                    if os.environ.get("BO_SSS_WANDER")=="1":  # lab: keep the PC cursor moving so both sides can be seen
                        g.steps("stick right 40","stick up 40","stick left 60","stick down 40","stick right 30","wait 60")
                    B.sss_pick_stage(c,B.STAGE_KIND["battlefield"],0)
                    print("Desktop picked Battlefield for Direct invite",flush=True)
            if state[1]=="connected":
                was_connected=True
            elif was_connected and state[1] in ("idle","ended"):
                print("Opponent left before the match started",flush=True)
                return False
            if menu and locked and state[1] in ("barrier","running","playing"):
                full="--full-set" in sys.argv
                deadline=time.monotonic()+_RUN_SCALE*(105 if full else 45 if "--stream" in sys.argv else 9)
                save_countdown="--save-countdown" in sys.argv
                if save_countdown and "--new-accounts" not in sys.argv:
                    raise ValueError("diagnostic capture requires isolated disposable accounts")
                advance=False
                last_game=0
                # A fast rematch can reach running before the outer poll.
                # Start scripted inputs exactly once on its first inner sample.
                phases=set()
                tie_input=False
                next_snapshot=180
                while time.monotonic()<deadline:
                    if (evidence/"native-aborted").exists():
                        return False
                    status=c.call("gprb_status")
                    phase=status.get("phase")
                    if save_countdown and phase=="countdown" and B.read_frame_counters(c.read_mem).get("game_frame",0)>=60:
                        c.pause()
                        try:
                            c.save_state(str((round_dir/"countdown.sav").resolve()))
                            save_countdown=False
                            print("Desktop captured private countdown",flush=True)
                        finally:
                            c.resume()
                    if phase=="running" and phase not in phases and "--both-pads" in sys.argv:
                        # Use the isolated harness controller. Keep the desktop
                        # fighter on stage while the Wii pad crosses the arena.
                        if "--repeat-attack" in sys.argv:
                            c.pad_script(0,[{"buttons":["A"],"hold":3},{"hold":14}]*250)
                        elif "--desktop-control" in sys.argv and evidence.name=="desktop-0":
                            c.pad_script(0,[{"main":[240,128],"hold":90},{"hold":10}]*42)
                        else:
                            approach=[]
                            if "--approach" in sys.argv:
                                seat=0 if "--pc-host" in sys.argv else 1
                                fighter=next(p for p in B.read_match_state(c.read_mem).players if p.port==seat)
                                if fighter.x is not None:
                                    toward,reverse=(240,48) if fighter.x<0 else (16,208)
                                    approach=[{"hold":128},{"main":[toward,128],"hold":38},
                                              {"hold":6},{"main":[reverse,128],"hold":2},{"hold":4}]
                                print("Desktop approach",bool(approach),flush=True)
                            c.pad_script(0,approach+([{"buttons":["A"],"hold":3},{"hold":17},
                                         {"buttons":["X"],"hold":2},{"hold":15},
                                         {"buttons":["A"],"hold":2},{"hold":35}]*50))
                    # P+ restarts the last seconds on a tied timeout. If both
                    # isolated fighters have never scored, keep moving instead
                    # of exhausting the pad script on opposite platforms.
                    if (phase=="running" and not tie_input and full and
                        (os.environ.get("BO_TRAINING_TEST")=="1" or os.environ.get("BO_INVITE_TEST")=="1")
                        and "--new-accounts" in sys.argv
                        and "--approach" in sys.argv and status.get("current_frame",0)>=3200):
                        fighters=[p for p in B.read_match_state(c.read_mem).players if p.port in (0,1)]
                        if len(fighters)==2 and all(p.stocks==4 and p.damage==0 for p in fighters):
                            c.pad_script(0,[{"main":[240,128],"hold":150},{"hold":8}]*4)
                            print("Desktop tied practice match: continued pad movement",flush=True)
                        tie_input=True
                    if status.get("desynced") or status.get("session_desyncs"):
                        print("Desktop desync",status.get("last_desync_frame"),flush=True)
                        return False
                    if phase=="running" and status.get("current_frame",0)>=next_snapshot:
                        trace=c.call("frame_trace",since=120)["rows"]
                        if trace:
                            (round_dir/"frames.json").write_text(json.dumps(trace))
                            print("Desktop trace",len(trace),trace[0][0],trace[-1][0],"rollbacks",status.get("rollbacks"),flush=True)
                        last_game=status["current_frame"]
                        view=B.read_match_state(c.read_mem)
                        print("Desktop game",status.get("current_frame"),view.frame_counters["game_frame"],
                              "players",[(p.port,p.stocks,p.damage,p.x,p.y,p.action) for p in view.players],
                              "sync",status.get("session_desyncs"),flush=True)
                        next_snapshot+=120
                    if full and "running" in phases and phase!="running":
                        if move_test and retry:
                            # Stop gameplay *before* the CSS gets the first A
                            # press. At this point the glove is over the tag list.
                            c.pad_clear(0)
                            c.pad_set(0)
                        trace=c.call("frame_trace",since=120)["rows"]
                        if trace: (round_dir/"frames.json").write_text(json.dumps(trace))
                        (round_dir/"desktop-set").write_text(str(status.get("game_set_frame",-1)))
                        print("Desktop end",phase,last_game,status.get("end_reason"),status.get("game_set_frame"),status.get("end_game_frame"),flush=True)
                        if not (move_test and retry): time.sleep(3)
                        completed=(phase in ("ended","connected") and last_game>=360 and
                                status.get("end_reason")=="game set" and status.get("game_set_frame",-1)>=0)
                        if not completed or not retry:
                            return completed
                        import online_set
                        online_set.back_on_css([g],1)
                        if move_test:
                            # Start only once the Wii is receiving the new round.
                            until_grid=time.monotonic()+4
                            while not (evidence/"0/rematch-grid").exists():
                                if time.monotonic()>=until_grid:
                                    raise TimeoutError("Wii rematch grid missing")
                                time.sleep(.05)
                            # The previous gameplay script can still be holding
                            # attacks when Game Set returns to character select.
                            # Replace its remaining polls, release the pad, then
                            # move away from the bottom edge before sweeping.
                            c.pad_clear(0)
                            c.pad_script(0,[{"hold":30},{"main":[128,235],"hold":22},
                                            {"main":[219,128],"hold":18},{"main":[128,60],"hold":15},
                                            {"main":[60,128],"hold":15},{"hold":4}])
                            until_motion=time.monotonic()+3
                            while c.pad_script_status(0).active:
                                if time.monotonic()>=until_motion:
                                    raise TimeoutError("Rematch controller stalled")
                                time.sleep(.05)
                            c.pad_set(0)
                        if unranked:
                            online_set.lock_in_next([g],2,"unranked")
                        else:
                            # A Wii host already has an explicit stage pick.
                            # The desktop should leave stage select with it.
                            g.steps("tap START 8", "wait 10")
                            if os.environ.get("BO_SSS_WANDER")=="1":  # lab: a desktop host picks the rematch stage like a player
                                online_set.wait(lambda: online_set.scene(c)=="scSelStage",120,"Direct rematch stage select")
                                g.steps("wait 60")
                                B.sss_pick_stage(c,B.STAGE_KIND["battlefield"],0)
                                print("Desktop picked Battlefield for the rematch",flush=True)
                        retry=False
                        advance=True
                        round_dir=evidence/"game2"
                        round_dir.mkdir(exist_ok=True)
                        print("Desktop rematch locked",flush=True)
                        until=time.monotonic()+50
                        break
                    if not full and phase=="running" and status.get("current_frame",0)>=720:
                        print("Desktop stream",status.get("current_frame"),"rollback",status.get("rollbacks"),
                              "desync",status.get("desynced"),flush=True)
                        if status.get("desynced"): return False
                        if "--stream" in sys.argv:
                            # The final frame in the earlier polling sample
                            # may still be speculative. Refresh its entire
                            # original span once the desktop has caught up.
                            if "--both-pads" in sys.argv and "--desktop-control" not in sys.argv:
                                refresh_sample(round_dir,c.call("frame_trace",since=120)["rows"])
                            # End the bounded native sample before announcing
                            # disconnect. Otherwise the Wii may still be in
                            # consume(), and a planned stop looks like a fault.
                            if "--desktop-control" not in sys.argv and "--both-pads" in sys.argv:
                                (evidence/"finished-native").touch()
                                limit=time.monotonic()+4
                                while not (evidence/"native-stopped").is_file():
                                    if time.monotonic()>=limit:
                                        raise RuntimeError("native sample did not close")
                                    time.sleep(.02)
                                print("Desktop observed native sample stop",flush=True)
                            # Stop the session before quitting Dolphin so the desktop
                            # flushes the last buffered GPRU controller records.
                            c.call("gprb_stop")
                            until=time.monotonic()+5
                            while c.call("gprb_status").get("phase")=="running":
                                if time.monotonic()>=until:
                                    raise RuntimeError("desktop session did not stop")
                                time.sleep(.05)
                            return True
                    if phase not in phases:
                        print("Desktop phase",phase,flush=True)
                        phases.add(phase)
                    if phase in ("idle","error","ended"): return False
                    time.sleep(.1)
                if advance:
                    continue
                if "--stream" in sys.argv:
                    print("Desktop sample deadline",phase,status.get("current_frame"),flush=True)
                    return False
                return "--countdown" not in sys.argv or "start_barrier" in phases or "running" in phases
            if not menu and state[:2]==("connection_success","connected"):
                time.sleep(4)
                gp=c.call("gprb_status")
                print("Desktop peer lock",(gp.get("peer") or {}).get("lock",{}).get("ready"),
                      "phase",gp.get("phase"))
                return True
            time.sleep(.25)
        return False
    finally:
        if c:
            try: c.quit()
            except Exception: pass
            c.close()
            inst.client=None
        (evidence/"finished").touch()
        if child: child.wait(timeout=20)
        log=user/"Logs/dolphin.log"
        if log.exists():
            lines=log.read_text(errors="replace").splitlines()
            rng=[x.split("gprb rng: ")[1] for x in lines if "gprb rng: frame " in x]
            if rng: (evidence/"desktop-rng").write_text("\n".join(rng))
            barrier_count=0
            for x in lines:
                if any(key in x for key in ("init block differs","waiting for the host","at the barrier","setup from the host")):
                    print("Desktop setup",x[:128])
                if "at the barrier" in x and "sync " in x:
                    summary=re.findall(r"(at_s|applied|sync|task order|holds) (true|false)",x)
                    if summary: print("Desktop barrier flags",summary,flush=True)
                prefix=re.search(r"at the barrier .*setup [0-9a-f]{16}: ([0-9a-f]{266,4096})\)",x)
                if prefix:
                    barrier_count+=1
                    folder=evidence/f"game{barrier_count}" if "--rematch" in sys.argv else evidence
                    folder.mkdir(exist_ok=True)
                    (folder/"desktop-key").write_text(prefix[1])
                    (folder/"desktop-hash").write_text(re.search(r"setup ([0-9a-f]{16}):",x)[1])
            warnings=[x for x in lines
                      if "Invalid write" in x or "Invalid read" in x or "Unhandled Exception" in x]
            pcs=sorted(set(re.findall(r"PC = (0x[0-9a-fA-F]+)",chr(10).join(warnings))))
            for line in warnings[:6]:
                print("Desktop memory",line[:135])
            print("Desktop diagnostic",len(warnings),"memory warnings",pcs[:12])
            if ("--desktop-test-rel" in sys.argv and warnings) or any(not re.search(r"(?:PC = 0x8014bfb8|PC = 0x800cf748|PC = 0x800cd284|PC = 0x800ccebc|PC = 0x806bf3b8|"  # lab: seen stock PC vs stock PC (0.2.48) and P+ 3.2.1 SSS return
                                 r"Invalid write to 0x00003498, PC = 0x801491e8|"
                                 r"Invalid read from 0x00000020, PC = 0x80145bb8)\.",x,re.I)
                   for x in warnings):
                (evidence/"desktop-unexpected-warning").touch()
        if created and profile_path.is_file() and not profile_path.is_symlink() and not profile_path.parent.is_junction() and not profile_path.parent.is_symlink():
            profile_path.unlink(missing_ok=True)
        inst.cleanup(True)



def compare_setup(log,desktop):
    """Compare all load passes, including Code Menu values, with desktop."""
    peer=bytes.fromhex(desktop)
    count=0
    for part in log.split("[BO-Wii] setup prefix=")[1:]:
        prefix=bytes.fromhex(part.split()[0])
        sizes=re.findall(r"\[BO-Wii\] code bytes=(-?\d+)",part)
        if len(prefix)!=133 or len(sizes)!=1 or not 0<int(sizes[0])<=1024:
            raise ValueError("missing or invalid Wii Code Menu length")
        values=bytearray()
        for offset,data in re.findall(r"\[BO-Wii\] code offset=(\d+) data=([0-9a-f]+)",part):
            if int(offset)!=len(values):
                raise ValueError("missing or duplicated Code Menu bytes")
            values.extend(bytes.fromhex(data))
        if len(values)!=int(sizes[0]) or len(values)%4:
            raise ValueError("incomplete Wii Code Menu")
        native=prefix+values
        if native!=peer:
            positions=[i for i,(a,b) in enumerate(zip(peer,native)) if a!=b]
            raise ValueError(f"setup mismatch, desktop {len(peer)}, Wii {len(native)}, offsets {positions[:16]}")
        count+=1
    if not count:
        raise ValueError("missing Wii setup")
    return len(peer)
