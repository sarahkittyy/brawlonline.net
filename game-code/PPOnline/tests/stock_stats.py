"""Submit only matching 1v1 stock results to the disposable local service."""
import math
import re
import struct
from signup_flow import request

def outcome(log):
    rows=re.findall(r"final frame=(\d+) stage=(\d+) stocks=(\d+),(\d+) damage=([0-9a-fA-F]{8}),([0-9a-fA-F]{8})",log)
    if len(rows)!=1:
        raise ValueError("expected one completed stock game")
    frame,stage,a,b,da,db=rows[0]
    if re.findall(r"game set frame=(\d+)",log)!=[frame] or int(frame)<240 or not 1<=int(stage)<=127:
        raise ValueError("unexpected match settings or end frame")
    stocks=(int(a),int(b))
    damage=struct.unpack(">ff",bytes.fromhex(da+db))
    if max(stocks)>4 or not all(math.isfinite(x) and x>=0 for x in damage):
        raise ValueError("invalid fighter result")
    # Sarahkittyy's GameplaySession::ReadGameResult for two-player stock.
    draw=max(stocks)==0 or (stocks[0]==stocks[1] and damage[0]==damage[1])
    winner=None if draw else int(stocks[1]>stocks[0] or (stocks[0]==stocks[1] and damage[1]<damage[0]))
    return int(frame),int(stage),stocks,damage,winner

def report(evidence,identities,paired,mode,*,native_uid=None,desktop_reports=None,index=1,previous=None,games=1):
    if mode not in ("direct","unranked") or len(identities)!=2 or (native_uid is None and None in identities):
        raise ValueError("missing match assignment")
    mixed=native_uid is not None
    if mixed:
        paired=sorted(paired,key=lambda pair:pair[2]["uid"]!=native_uid)
        if paired[0][2]["uid"]!=native_uid or identities[0] is None or identities[1] is not None:
            raise ValueError("missing native result identity")
        mid,a=identities[0]
        other,b=mid,str(3-int(a))
    else:
        (mid,a),(other,b)=identities
    if mid!=other or not mid or {a,b}!={"1","2"}:
        raise ValueError("conflicting match assignments")
    results=[outcome((evidence/str(i)/"network.log").read_text(encoding="utf8")) for i in range(1 if mixed else 2)]
    if not mixed and results[0]!=results[1]:
        raise ValueError("conflicting end states")
    frames,stage,stocks,damage,port=results[0]
    winner=None if port is None else paired[[a,b].index(str(port+1))][2]["uid"]
    previous=previous or {}
    if index not in (1,2) or (index==1 and previous) or (index==2 and
            (not mixed or set(previous)!={p["uid"] for _,_,p in paired} or sum(previous.values())>1)):
        raise ValueError("invalid prior result")
    wins={profile["uid"]:previous.get(profile["uid"],0)+int(profile["uid"]==winner) for _,_,profile in paired}
    if len(wins)!=2:
        raise ValueError("expected two different accounts")
    players=[dict(uid=paired[i][2]["uid"],stocksRemaining=stocks[int(slot)-1],
                  damage=damage[int(slot)-1]) for i,slot in enumerate((a,b))]
    if mixed:
        # Only submit the Wii result. The desktop client must report for
        # itself to the disposable local service before checking history.
        rows=[r.split("|") for r in desktop_reports.splitlines() if r]
        if len(rows)!=1 or rows[0][:4]!=[mid,paired[1][2]["uid"],winner or "",str(stage)]:
            raise ValueError("missing or conflicting independent desktop game report")
        print("PASS desktop submitted matching winner and stage",flush=True)
    for i in ((0,0) if mixed else (0,1,0)):
        player=paired[i][2]
        request("ranked/report-game",dict(uid=player["uid"],playKey=player["playKey"],
            matchId=mid,winner=winner,gameIndex=index,stageId=stage,durationFrames=frames,players=players,engine="wii-native"))
    # The desktop reports each game live. The native fixture posts after
    # both emulators exit, so history already includes the whole set.
    if index<games:
        return wins
    for pc,console,_ in paired:
        for token in (pc,console):
            page=request("me/matches",token=token)
            row,=[m for m in page["matches"] if m["matchId"]==mid]
            assert row["mode"]==mode and not row["ranked"]
            assert {p["uid"]:p["wins"] for p in row["players"]}==wins
            assert {p["uid"] for p in row["players"] if p.get("platform")=="wii"}==(
                {native_uid} if mixed else set(wins))
    print("PASS verified",mode,"stock result, winner port",port+1 if port is not None else "draw","stocks",stocks,
          "damage",damage,"four histories, Wii badges, retry deduplication")
    return wins
