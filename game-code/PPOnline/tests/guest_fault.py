"""Local Dolphin crash record. Only numeric guest data may cross the log boundary."""
import json
import re
from pathlib import Path

def capture(log, directory):
    hit = re.search(r"Unhandled Exception|Invalid (?:read|write)", log)
    if not hit:
        return None
    # Prefer an exception register block over an earlier access warning.
    pos = log.find("Unhandled Exception")
    if pos == -1:
        pos = hit.start()
    block = log[pos:pos+5000]
    regs = {}
    for name, value in re.findall(
        r"\b(SRR0|SRR1|DAR|DSISR|LR|PC|GPR(?:[12]?\d|3[01]))\s*[:=]?\s*(?:0x)?([0-9a-fA-F]{8})\b",
        block, re.ASCII):
        regs.setdefault(name, int(value, 16))
    # Post-game scene logs can exceed 64 KiB after the last confirmed input.
    # Walk back only as far as necessary and keep numeric fields exclusively.
    frames = []
    marker = "[BO-Wii] confirmed frame="
    end = pos
    while len(frames)<8:
        end = log.rfind(marker,0,end)
        if end<0:
            break
        match = re.match(r"([0-9]{1,9})\b",log[end+len(marker):min(pos,end+len(marker)+10)])
        if match:
            frames.insert(0,match[1])
    report = dict(version=1, kind=2 if block.startswith("Unhandled") else 1,
                  registers=regs, confirmed=list(map(int,frames[-8:])))
    path = Path(directory)/"guest-fault.json"
    with path.with_suffix(".tmp").open("x", encoding="ascii") as out:
        json.dump(report,out,sort_keys=True)
    path.with_suffix(".tmp").replace(path)
    return report
