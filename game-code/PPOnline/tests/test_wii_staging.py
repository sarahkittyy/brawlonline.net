"""Start an isolated loopback instance of upstream accounts, mm and PostgreSQL.
Run from PPOnline under Windows after building the server debug binaries.
"""
import json
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import time
import urllib.request

root=Path("../..").resolve()
sys.path[:0]=[str(root/"tools/staging"),str(Path("tests").resolve())]
import staging as s
from test_wii_ticket import staging_pair,two_peers

(root/"run").mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=root/"run",prefix="wii-",ignore_cleanup_errors=True) as base:
    s.STAGE=Path(base)
    s.LOGS=s.STAGE/"logs"
    s.LOGS.mkdir()
    (s.STAGE/'pgdata').mkdir()
    cfg=dict(s.DEFAULTS,lan_ip="127.0.0.1",pg_password=secrets.token_hex(16),
             play_key_secret=secrets.token_hex(32),pg_port=55479,accounts_port=18184,
             mm_port=43314,mm_status_port=43315,games_store=False)
    services=[]
    s.say=lambda msg:None
    def launch(name,**params):
        with (s.LOGS/(name+".log")).open("wb") as f:
            proc=subprocess.Popen([root/"server/target/debug"/(name+".exe")],cwd=root/"server",
                env=dict(s.server_env(cfg),**params),stdout=f,stderr=subprocess.STDOUT,
                creationflags=subprocess.CREATE_NO_WINDOW)
        services.append(proc)
        for _ in range(150):
            time.sleep(.1)
            if proc.poll() is not None: raise RuntimeError(name+" exited: "+str(proc.returncode))
            if name=="accounts" and s.accounts_healthy(cfg): return
            if name=="mm" and b"mm listening" in (s.LOGS/"mm.log").read_bytes(): return
        raise RuntimeError(name+" did not start")
    sessions={}
    def read(auth,route):
        req=urllib.request.Request("http://127.0.0.1:18184/v1/me/"+route,
            headers={"Authorization":"Bearer "+auth["token"]})
        with urllib.request.urlopen(req,timeout=5) as response:
            return json.load(response)
    def identity(name):
        auth=s.account_login(cfg,name)
        assert auth, "staging login failed"
        sessions[name]=auth
        return read(auth,"user-json")
    try:
        pw=s.STAGE/"pgpass.tmp"
        pw.write_text(cfg["pg_password"])
        s.run([str(s.PG_BIN/"initdb.exe"),"-D",str(s.STAGE/"pgdata"),"-U","pp","-A","scram-sha-256",
               "--pwfile="+str(pw),"-E","UTF8","--locale=C"],log=s.LOGS/"initdb.log")
        pw.unlink()
        with (s.LOGS/"pg.log").open("wb") as log:
            pg=subprocess.Popen([s.PG_BIN/"postgres.exe","-D",s.STAGE/"pgdata","-p","55479",
                "-c","listen_addresses=127.0.0.1"],stdout=log,stderr=subprocess.STDOUT,
                creationflags=subprocess.CREATE_NO_WINDOW)
        for _ in range(100):
            time.sleep(.1)
            if pg.poll() is not None: raise RuntimeError((s.LOGS/"pg.log").read_text(errors="replace")[-400:])
            if subprocess.call([s.PG_BIN/"pg_isready.exe","-h","127.0.0.1","-p","55479","-U","pp",
                "-d","postgres","-q"])==0: break
        else: raise RuntimeError("Postgres startup timeout")
        s.ensure_database(cfg)
        # Use the upstream test setting only in the disposable local matrix.
        args={"DISABLE_RATE_LIMITS":"true"} if "--menu-matrix" in sys.argv else {}
        launch("accounts",ACCOUNTS_LISTEN="127.0.0.1:18184",**args)
        launch("mm",MM_LISTEN="127.0.0.1:43314",MM_STATUS_LISTEN="127.0.0.1:43315")
        if "--player-login" in sys.argv:
            import os
            sys.path.insert(0,str(Path(os.environ["BO_COMPANION_DIR"]).resolve(strict=True)))
            import local_player_login
            local_player_login.run(s.STAGE)
            raise SystemExit(0)
        if "--companion-test" in sys.argv or "--check-companion" in sys.argv:
            import os
            sys.path.insert(0,str(Path(os.environ["BO_COMPANION_DIR"]).resolve(strict=True)))
            from test_account_window import exercise,check_history
        if "--companion-test" in sys.argv:
            exercise(s.STAGE/"mail.jsonl")
            raise SystemExit(0)
        if "--signup" in sys.argv:
            from signup_flow import test_signup
            test_signup(s.STAGE/"mail.jsonl")
            if "--signup-only" in sys.argv: raise SystemExit(0)
        if "--menu-matrix" in sys.argv:
            from signup_flow import register,request
            count=int(sys.argv[sys.argv.index("--menu-matrix")+1])
            if not 1<=count<=200: raise ValueError("Choose 1 to 200 loopback sessions")
            pairs=[]
            for i in range(min(count,10)):
                users=[]
                for name,prefix in (("Red","FIRE"),("Blue","WAVE")):
                    auth,pc=register(s.STAGE/"mail.jsonl",name+str(i),prefix)
                    game=request("auth/login",auth)["sessionToken"]
                    profile=request("me/user-json",token=game)
                    assert pc!=game and profile==request("me/user-json",token=pc)
                    users.append((pc,game,profile,request("me/matches",token=pc)))
                pairs.append(users)
            last=[0.0]*len(pairs)
            for i in range(count):
                slot=i%len(pairs)
                # Respect the upstream requeue delay for each account.
                time.sleep(max(0,last[slot]+12.5-time.monotonic()))
                users=pairs[slot]
                unranked=bool((i+i//len(pairs))%2)
                two_peers(users[0][2],users[1][2],cfg["mm_port"],unranked)
                last[slot]=time.monotonic()
                for pc,game,profile,prior in users:
                    assert profile==request("me/user-json",token=pc)==request("me/user-json",token=game)
                    assert request("me/matches",token=pc)==request("me/matches",token=game)==prior
                print("PASS menu session",i+1,"of",count,flush=True)
            raise SystemExit(0)
        paired=[]
        companion_test_users=[]
        if "--friends" in sys.argv and not {"--stock","--new-accounts","--desktop","--desktop-menu"}<=set(sys.argv):
            raise ValueError("Friends requires a disposable desktop menu pair")
        if "--stock" in sys.argv and "--new-accounts" in sys.argv:
            from signup_flow import register, request
            for name,prefix in (("Red","FIRE"),("Blue","WAVE")):
                auth,pc=register(s.STAGE/"mail.jsonl",name,prefix)
                if "--check-companion" in sys.argv: companion_test_users.append(auth)
                if "--check-companion" in sys.argv:
                    from test_account_window import game_login
                    console,identity_ui=game_login(auth)
                    profile=request("me/user-json",token=console)
                    if any(identity_ui[k]!=profile[k] for k in identity_ui):
                        raise ValueError("Companion identity mismatch")
                    profile=dict(profile,**identity_ui)
                    print("PASS signed in via the companion for this controlled game")
                else:
                    console=request("auth/login",auth)["sessionToken"]
                    profile=request("me/user-json",token=console)
                assert pc!=console
                assert profile==request("me/user-json",token=pc)
                paired.append((pc,console,profile))
            red,blue=[entry[2] for entry in paired]
            if "--friends" in sys.argv:
                if "--check-companion" not in sys.argv or "--unranked" in sys.argv:
                    raise ValueError("Friends needs companion Direct")
                from test_account_window import make_friends
                if "--decline-only" in sys.argv:
                    make_friends(companion_test_users,[red,blue],decline_only=True)
                    raise SystemExit(0)
                codes=make_friends(companion_test_users,[red,blue])
                red,blue=[dict(p,connectCode=code) for p,code in zip((red,blue),codes)]
                if "--friends-only" in sys.argv:
                    raise SystemExit(0)
            print("PASS two new accounts, verified email and independent PC and game sessions")
        else:
            red,blue=identity("Red"),identity("Blue")
        if "--stock" in sys.argv:
            from stock_pair import run_pair
            result=run_pair(red,blue,"--unranked" in sys.argv,"--jitter" in sys.argv,"--scene" in sys.argv,"--game" in sys.argv,"--controllers" in sys.argv,"--classic" in sys.argv,"--desktop" in sys.argv)
            if "--block-sync" in sys.argv:
                if result or not paired or s.psql(cfg,"SELECT match_id FROM game_reports"):
                    raise ValueError("report stored after failed start")
                print("PASS no game reports after handshake failure")
            if result and len(result)==3:
                if not paired: raise RuntimeError("mixed history requires --new-accounts")
                evidence,ids,native_uid=result
                from stock_stats import report
                wins={}
                games=2 if "--rematch" in sys.argv else 1
                for index in range(1,games+1):
                    reports=s.psql(cfg,f"SELECT match_id,reporter,winner,stage_id FROM game_reports WHERE game_index={index}")
                    folder=evidence/f"game{index}" if "--rematch" in sys.argv else evidence
                    wins=report(folder,ids,paired,"unranked" if "--unranked" in sys.argv else "direct",
                                native_uid=native_uid,desktop_reports=reports,index=index,previous=wins,games=games)
                if "--check-companion" in sys.argv:
                    who,=[p["displayName"] for _,_,p in paired if p["uid"]==native_uid]
                    check_history(companion_test_users,"unranked" if "--unranked" in sys.argv else "direct",who,wins)
            elif paired and result:
                from stock_stats import report
                report(*result,paired,"unranked" if "--unranked" in sys.argv else "direct")
            for pc,console,profile in paired:
                assert profile==request("me/user-json",token=pc)==request("me/user-json",token=console)
                assert request("me/matches",token=pc)==request("me/matches",token=console)
                request("auth/logout",{},console,204)
                request("me",token=console,expect=401)
                assert profile==request("me/user-json",token=pc)
            if paired: print("PASS both sessions retained and PC survives game logout")
            if result and len(result)==3 and (evidence/"desktop-unexpected-warning").exists():
                raise ValueError("unexpected desktop memory warning")
            raise SystemExit(0)
        pc=sessions["Red"]
        second=identity("Red")
        wii=sessions["Red"]
        assert pc["token"]!=wii["token"] and second==red==read(pc,"user-json")
        prior=read(pc,"matches")
        assert prior==read(wii,"matches")
        print("PASS two independent login sessions, same play identity and history")
        direct=staging_pair(red,blue,cfg["mm_port"],2)
        time.sleep(12.5)  # engine.rs FAILED_REQUEUE treats earlier searches as failed P2P
        unranked=staging_pair(red,blue,cfg["mm_port"],1)
        time.sleep(12.5)
        two_peers(red,blue,cfg["mm_port"])
        # Searching and exchanging setup must never manufacture a result.
        assert read(pc,"matches")==prior==read(wii,"matches")
        assert read(pc,"user-json")==red==read(wii,"user-json")
        print("PASS both logins retained, no phantom match results")
        # These are fixtures on the disposable loopback DB only. Upstream uses
        # this same endpoint for Direct and Unranked. No ranked tickets.
        for mid,mode in ((direct,"direct"),(unranked,"unranked")):
            for index,winner in enumerate((red,blue,red),1):
                for player in (red,blue,red):  # duplicate delivery after retry
                    body=dict(uid=player["uid"],playKey=player["playKey"],matchId=mid,
                              winner=winner["uid"],gameIndex=index,stageId=65,
                              durationFrames=5400,engine="wii-native" if player is red else "dolphin")
                    req=urllib.request.Request("http://127.0.0.1:18184/v1/ranked/report-game",
                        data=json.dumps(body).encode(),headers={"Content-Type":"application/json"})
                    with urllib.request.urlopen(req,timeout=5) as response:
                        assert response.status==200
            history=read(pc,"matches")
            assert history==read(wii,"matches")
            for page in (history,read(sessions["Blue"],"matches")):
                row,=[m for m in page["matches"] if m["matchId"]==mid]
                assert row["mode"]==mode and not row["ranked"]
                if "--check-badge" in sys.argv:
                    tagged=[p["uid"] for p in row["players"] if p.get("platform")=="wii"]
                    assert tagged==[red["uid"]], "apply the optional Wii history patch and rebuild accounts"
                assert {p["uid"]:p["wins"] for p in row["players"]}=={red["uid"]:2,blue["uid"]:1}
            print("PASS synthetic",mode,"2-1 score, both accounts, both sessions, retry deduplication")
    finally:
        for proc in reversed(services):
            if proc.poll() is None: proc.terminate()
            proc.wait(timeout=10)
        if "pg" in locals() and pg.poll() is None:
            if s.pg_ctl("-m","fast","-w","stop",check=False): pg.terminate()
            pg.wait(timeout=10)
