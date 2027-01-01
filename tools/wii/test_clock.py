"""The server's time from its answer (wii/app/clock.h), for a Wii whose own date is wrong.
python -m pytest tools/wii/test_clock.py   Needs g++, on Windows WSL's (BENCH_WSL, as tools/wii/bench.py)."""
import calendar
import os
import random
import subprocess
import sys
from email.utils import formatdate
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = r'''
#include <strings.h>
#include <assert.h>
#include <string>
#include "clock.h"
int main() {
    char line[200];
    while(fgets(line,sizeof line,stdin)) {       // one Date a line
        line[strcspn(line,"\n")]=0;
        printf("%lld\n",(long long)rightTime::fromHeaders((std::string("HTTP/1.1 301 Moved\r\nX: 1\r\n")+line+"\r\nServer: a\r\n\r\n").c_str()));
    }
    assert(!rightTime::fromHeaders("") && !rightTime::fromHeaders("HTTP/1.1 200 OK\r\n\r\nDate: Fri, 01 Jan 2027 07:20:22 GMT\r\n"));
    assert(!rightTime::set(rightTime::Oldest-1) && !rightTime::ahead);
    const int64_t right=rightTime::Oldest+86400*400;
    assert(rightTime::set(right) && rightTime::now()-right<=2 && rightTime::now()>=right);
    uint32_t days,seconds;
    rightTime::parts(951782400+5,days,seconds); assert(days==719528+11016 && seconds==5);   // 2000-02-29
    rightTime::parts(-9,days,seconds); assert(days==719528 && !seconds);
}
'''
BAD = ["Date: yesterday", "Date: Fri, 01 Jan 2027", "Date: Fri, 01 anF 2027 07:20:22 GMT", "Date: Fri, 41 Jan 2027 07:20:22 GMT",
       "Date: Fri, 01 Jan 2027 27:20:22 GMT", "Date: Fri, 01 Jan 9999 07:20:22 GMT", "Date: Fri, 01 Jan 2027 07:20:22 +0100", "Dated: x"]


def test_dates(tmp_path: Path) -> None:
    some = random.Random(1)
    times = [some.randrange(0, 4_070_908_800) for _ in range(3000)]
    times += [calendar.timegm((y, m, d, 23, 59, 59)) for y in (2000, 2027, 2028, 2096) for m, d in ((1, 1), (2, 28), (3, 1), (12, 31))]
    dates = [("Date: ", "date:  ")[t & 1] + formatdate(t, usegmt=True) for t in times]
    (tmp_path / "clock.cpp").write_text(SOURCE)
    build = 'g++ -std=gnu++17 -Wall -fsanitize=address,undefined -I"$1" clock.cpp -o "$2" && "$2"'
    if sys.platform == "win32":
        def unix(p: Path) -> str:
            return "/mnt/" + p.drive[0].lower() + p.as_posix()[2:]
        command = ["wsl", "-d", os.environ.get("BENCH_WSL", "Arch"), "--cd", unix(tmp_path), "-e", "bash", "-c", build, "-",
                   unix(ROOT / "wii/app"), f"/tmp/bo-clock-{os.getpid()}"]
    else:
        command = ["bash", "-c", build, "-", str(ROOT / "wii/app"), str(tmp_path / "clock")]
    run = subprocess.run(command, cwd=tmp_path, input="\n".join(dates + BAD).encode() + b"\n", capture_output=True)
    assert run.returncode == 0, run.stderr.decode(errors="replace")[-3000:]
    assert [int(x) for x in run.stdout.split()] == times + [0] * len(BAD)
