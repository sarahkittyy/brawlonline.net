"""Evaluate a controlled disc run separately from the strict release gate."""
from collections import Counter
from pathlib import Path
import json
import re

def boot_matches(stock,game):
    def warnings(text):
        return Counter(re.findall(r"Warning: Unable to resolve [^\r\n]*",text))
    if "[PPOnline]" in stock or "[Syringe] Loading Plugins" not in stock:
        return False
    if "[PPOnline]" not in game:
        return False
    before,after=game.split("[PPOnline]",1)
    if warnings(after) or warnings(stock)!=warnings(before):
        return False
    return not any(k in text for text in (stock,game) for k in
                   ("Invalid read","Invalid write","Unhandled Exception"))

def samples(row, classic):
    trace=row.get("trace",{})
    pads=row.get("pads",{})
    timing=row.get("timing",{})
    return (trace.get("fighterChecks",0)>0 and trace.get("missingFrames")==0
            and trace.get("differences")==0 and trace.get("rngDifferences")==0
            and pads.get("compared",0)>=360 and pads.get("firstMismatch",False) is None
            and timing.get("early")==int(classic)
            and (not classic or (timing.get("earlyTaken",0)>0 and timing.get("earlyQueued",0)>0)))

def corrections(row):
    # mixed_matrix records the corrections on each game, not the set.
    # A good first round must never hide a missing or failed rematch.
    if "games" in row:
        games=row["games"]
        if not games:
            return False
        required=row.get("predictionRequested") or any("liveCorrections" in g for g in games)
        if required:
            return all(not g.get("trialError") and not g.get("captureError")
                       and corrections(dict(predictionRequested=True,liveCorrections=g.get("liveCorrections")))
                       for g in games)
        if any(g.get("trialError") or g.get("captureError") for g in games):
            return False
    if not row.get("predictionRequested") and "liveCorrections" not in row:
        return True
    stats=row.get("liveCorrections") or {}
    return (0 < stats.get("replayed",0) <= stats.get("predicted",0)
            and stats.get("peakTicks",0)>0 and stats.get("port") in (0,1))

def hand_motion(log):
    """Separate network changes from HUD draws, including a fresh rematch."""
    samples=[]
    for part in log.split("[BO-Wii] rematch game=2"):
        def positions(pattern):
            return set((int(x),int(y)) for x,y in re.findall(
                r"\[BO-Wii\] CSS hand "+pattern+r" x=(-?\d+) y=(-?\d+)",part))
        received=positions(r"sample=\d+")
        drawn=positions("drawn")
        def moving(points):
            return len(points)>=4 and all(len(set(axis))>=2 for axis in zip(*points))
        samples.append(dict(received=len(received),drawn=len(drawn),
                            moved=moving(received) and moving(drawn)))
    return samples

def native_return(log,mode,count=1):
    """Require menu, mode-specific setup, each completed battle and a stable grid in order."""
    events = ["launcher "+mode.capitalize()+" requested", "screen=2 "]
    if mode=="direct":
        events.append("Direct lobby entered")
    elif mode=="unranked":
        if not re.search(r"\[BO-Wii\] training state=[0-9a-f]*[13579bdf][0-9a-f]{4} screen=",log):
            return False
        events.append("training state=")
    else:
        return False
    if count < 1 or "variant accepted=0" in log:
        return False
    if (log.count("[BO-Wii] screen=5 ") != count
            or log.count("[BO-Wii] game set frame=") != count
            or log.count("[BO-Wii] rematch game=") != count - 1):
        return False
    for game in range(1, count+1):
        if game > 1:
            events += [f"rematch game={game}", "screen=4 "]
        events += ["screen=5 ", "game set frame="]
    events.append("postgame grid stable")
    pos=0
    for event in events:
        pos=log.find("[BO-Wii] "+event,pos)
        if pos<0:
            return False
        pos+=len(event)
    return True

def check(path,baseline):
    stock=baseline.read_text(errors="replace")
    matrix=json.loads((path/"matrix.json").read_text())
    checks=[]
    for i,r in enumerate(matrix["results"]):
        raw=(path/f"local-{i}.log").read_text(encoding="utf8")
        root=Path(re.search(r"^Evidence (.*)",raw,re.M)[1])
        game=(root/"0/network.log").read_text(errors="replace")
        flags=set(r["flags"])
        count=2 if "--rematch" in flags else 1
        expected="unranked" if "--unranked" in flags else "direct"
        login=raw.count("PASS signed in via the companion for this controlled game")==2
        ready=boot_matches(stock,game)
        complete=bool({"--wii-disc","--private-bridge","--full-set","--check-companion","--new-accounts"}<=flags
              and not r["exitCode"] and r["sessions"] and r["history"] and r["gameSet"]
              and r["sampleAgreement"] and not r["taskMismatch"] and not r["aborted"]
              and not r["nativeFault"] and not r["failedStarts"] and r["starts"]==count
              and r["desktopWarningCount"]==0 and len(r["games"])==count
              and len(r["construction"])==count and all(x[0]==r["stage"] for x in r["construction"])
              and raw.count("PASS desktop barrier")==count
              and raw.count("PASS desktop submitted matching winner and stage")==count
              and "PASS verified "+expected+" stock result" in raw
              and "PASS both companion history views" in raw
              and "PASS both sessions retained" in raw
              and corrections(r)
              and all(samples(g,"--classic" in flags) for g in r["games"]))
        checks.append(dict(mode=expected,rounds=count,companionSignIn=login,
                           stockBootWarningsOnly=ready,matched=complete,
                           accountThroughResults=login and ready and complete,
                           strictMatrixPassed=r["passed"]))
        if "[BO-Wii] launcher " in game:
            checks[-1]["nativeReturn"]=native_return(game,expected,count)
        if "[BO-Wii] CSS hand " in game:
            checks[-1]["handMotion"]=hand_motion(game)
    return checks

if __name__=="__main__":
    import sys
    results=check(Path(sys.argv[1]),Path(sys.argv[2]))
    print(json.dumps(results,indent=2))
    if "--require-native" in sys.argv[3:] and not all(r.get("nativeReturn") for r in results):
        raise SystemExit("Missing native menu, battle or stable character select return")
    if "--require-hand" in sys.argv[3:]:
        for row in results:
            hands=row.get("handMotion",[])
            if len(hands)!=row["rounds"] or not all(h["moved"] for h in hands):
                raise SystemExit("Missing two-axis network or HUD motion on character select")
    if not results or not all(r["accountThroughResults"] for r in results):
        raise SystemExit(1)
