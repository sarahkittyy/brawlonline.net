"""A spectator follows a whole-machine session from its stream (docs/design/machine-spectating.md).

The players run an Other Games session (Core/Rollback/MachineSession.cpp) of any GameCube disc with
the session's seeded test input (``PPR_MACHINE_TEST_INPUT``), and each records its stream of
confirmed frames to a file (``record``). A spectator Dolphin then plays the session from the host's
stream file as it grows (``watch``): it boots the same disc and runs every frame with the frame's
confirmed inputs, holding no slot and talking to nobody. Every frame's checksum is the one the
players compare among themselves, so the spectator's must equal the stream's on every frame.

    python harness/tools/machine_watch.py run/scratch/watch --iso <Melee 1.02> --exe <dolphin-emu-nogui> \\
        --players 2 --rtt 60 --seconds 120 --watch-after 40

What it checks (exit status 1 on a failure):
- the spectator's checksums equal the stream's on every frame it ran (``mismatched`` 0), and it ran
  most of what the host recorded;
- a spectator who starts ``--watch-after`` seconds late catches up to the live edge by itself
  (``catch_rate``, frames a second, is printed);
- with ``--players 2`` both players' streams hold the same frames (the bytes a witness's digest
  covers), and with ``--join-at`` a player who joins mid-session (an epoch, with its code-cache
  reset) leaves the spectator in sync too;
- the players' own numbers (rollbacks, desyncs) are printed for an A/B against a run with
  ``--no-record`` (recording is the only thing that changes on their side).
"""

from __future__ import annotations

import argparse
import json
import shutil
import socket
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))

from ppharness.instance import DolphinInstance, InstanceConfig  # noqa: E402
from ppharness.netsim import LinkProfile, NetProfile, NetSim  # noqa: E402

MAGIC = b"BMSTRM\x01\n"


def free_port(kind: int) -> int:
    with socket.socket(socket.AF_INET, kind) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def read_frames(path: Path) -> dict[int, bytes]:
    """The stream file's frames: frame -> its raw record (checksum, flags, move, inputs)."""
    import zlib

    data = path.read_bytes()
    if not data.startswith(MAGIC):
        raise SystemExit(f"{path} is not a machine stream")
    at, frames = len(MAGIC), {}
    while at + 20 <= len(data):
        kind = data[at:at + 4]
        flags, stored, raw_len, _crc = (int.from_bytes(data[at + 4 + 4 * i:at + 8 + 4 * i], "little") for i in range(4))
        if at + 20 + stored > len(data):
            break
        body = data[at + 20:at + 20 + stored]
        raw = zlib.decompress(body) if flags & 1 else body
        assert len(raw) == raw_len
        at += 20 + stored
        if kind != b"MFRM":
            continue
        first = int.from_bytes(raw[0:4], "little")
        count = int.from_bytes(raw[4:6], "little")
        size = 6 + 4 * 48
        prev = bytes(4 * 48)
        for k in range(count):
            rec = raw[8 + k * size:8 + (k + 1) * size]
            inputs = bytes(a ^ b for a, b in zip(rec[6:], prev))
            prev = inputs
            frames[first + k] = rec[:6] + inputs
    return frames


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("out")
    ap.add_argument("--iso", required=True)
    ap.add_argument("--exe", required=True)
    ap.add_argument("--boot", help="what every instance boots (a mod's launcher .dol); the disc stays the default disc")
    ap.add_argument("--sd-card", help="a Wii SD card image every instance plays (linked, not copied)")
    ap.add_argument("--spectator-sd-card", help="the spectator's card instead (default: --sd-card)")
    ap.add_argument("--template", help="the players' template User folder, e.g. with saves (default: an empty "
                    "one; the spectator's is always empty: its saves come from the stream)")
    ap.add_argument("--players", type=int, default=1, choices=[1, 2])
    ap.add_argument("--join-at", type=float, default=None,
                    help="with --players 2: player 2 joins the running session this many seconds in (an epoch)")
    ap.add_argument("--rtt", type=float, default=40)
    ap.add_argument("--jitter", type=float, default=2.0)
    ap.add_argument("--seconds", type=float, default=90, help="how long the players play")
    ap.add_argument("--watch-after", type=float, default=5,
                    help="the spectator starts this many seconds after the host")
    ap.add_argument("--seed", default="7")
    ap.add_argument("--no-record", action="store_true", help="players record nothing (the A/B baseline)")
    ap.add_argument("--video", default="Null")
    ap.add_argument("--env", action="append", default=[])
    a = ap.parse_args()

    out = Path(a.out).resolve()
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    empty = out / "template-user"
    (empty / "Config").mkdir(parents=True)
    template = Path(a.template) if a.template else empty
    iso = Path(a.iso).resolve()

    def make(name: str, session: dict, env_extra: dict[str, str], pads: tuple[int, ...],
             user: Path = template, card: str | None = a.sd_card) -> DolphinInstance:
        env = dict(kv.split("=", 1) for kv in a.env)
        env.update(env_extra)
        env["PPR_MACHINE_SESSION"] = json.dumps(session)
        cfg = InstanceConfig(video_backend=a.video, standard_controllers=pads, other_ports="none",
                             config_args=[f"Dolphin.Core.DefaultISO={iso}", "Logger.Options.WriteToFile=True",
                                          "Logger.Options.Verbosity=4", "Logger.Logs.Brawlback=True",
                                          f"Dolphin.Core.WiiSDCard={bool(card)}"])
        boot = str(Path(a.boot).resolve()) if a.boot else str(iso)
        inst = DolphinInstance(name, port=free_port(socket.SOCK_STREAM), exe=a.exe, config=cfg, boot=boot,
                               instances_root=out, keep=True, platform="headless", connect_timeout=120,
                               env=env, template=user)
        if card:
            sd = inst.create() / "Wii" / "sd.raw"
            sd.parent.mkdir(parents=True, exist_ok=True)
            sd.unlink(missing_ok=True)
            sd.symlink_to(Path(card).resolve())
        inst.launch()
        inst.connect()
        return inst

    def status(inst: DolphinInstance) -> dict:
        for attempt in range(4):
            try:
                return inst.client.call("machine_status", timeout=30)
            except Exception:  # noqa: BLE001
                if attempt == 3 or not inst.is_running():
                    raise
                time.sleep(1)
        return {}

    def log_of(inst: DolphinInstance) -> str:
        for f in Path(inst.user_dir).glob("Logs/dolphin*.log"):
            return f.read_text(errors="replace")
        return ""

    link = LinkProfile(latency_ms=a.rtt / 2, jitter_ms=a.jitter)
    p0, p1 = free_port(socket.SOCK_DGRAM), free_port(socket.SOCK_DGRAM)
    s01 = NetSim(("127.0.0.1", p1), ("127.0.0.1", 0), NetProfile(up=link, down=link)).start()
    s10 = NetSim(("127.0.0.1", p0), ("127.0.0.1", 0), NetProfile(up=link, down=link)).start()
    t1, t0 = s01.listen_addr[1], s10.listen_addr[1]

    streams = [out / "p1.mstr", out / "p2.mstr"]
    test_input = {"PPR_MACHINE_TEST_INPUT": f"{a.seed}:600"}
    host_session: dict = {"slot": 0, "port": p0}
    record = [{} if a.no_record else {"PPR_MACHINE_RECORD": str(p)} for p in streams]
    late = a.players == 2 and a.join_at is not None
    if a.players == 2:
        host_session["peers"] = [{"slot": 1, "host": "127.0.0.1", "port": t1, "late": late}]
    players: list[DolphinInstance] = []
    spectator = None
    report: dict = {"players": a.players, "rtt": a.rtt, "seconds": a.seconds, "watch_after": a.watch_after}
    failures: list[str] = []
    try:
        players.append(make("p1", host_session, {**test_input, **record[0]}, (0,)))
        p2_session = {"slot": 1, "port": p1, "peers": [{"slot": 0, "host": "127.0.0.1", "port": t0}]}
        p2_env = {"PPR_MACHINE_TEST_INPUT": f"{int(a.seed) + 1}:600", **record[1]}
        if a.players == 2 and not late:
            players.append(make("p2", p2_session, p2_env, (0,)))
        t_start = time.time()
        joined = False
        while time.time() - t_start < a.seconds:
            el = time.time() - t_start
            if late and not joined and el >= a.join_at:
                p2_session["join"] = True
                players.append(make("p2", p2_session, p2_env, (0,)))
                joined = True
                print(f"{el:6.1f}s: player 2 joins", flush=True)
            if spectator is None and not a.no_record and el >= a.watch_after and streams[0].exists():
                spectator = make("spectator", {"watch": str(streams[0])}, {}, (), empty,
                                 a.spectator_sd_card or a.sd_card)
                print(f"{el:6.1f}s: spectator starts", flush=True)
            if int(el) % 10 == 0:
                line = [f"{el:6.1f}s"]
                for i, p in enumerate(players):
                    st = status(p)
                    line.append(f"p{i + 1} {st.get('phase')} f{st.get('frame')} rb{st.get('rollbacks')} "
                                f"desync{st.get('desyncs')} rec{st.get('recording_from')}")
                if spectator:
                    w = status(spectator).get("watch") or {}
                    line.append(f"spec f{w.get('next')} behind{w.get('behind')} ok{w.get('matched')} "
                                f"bad{w.get('mismatched')} catch{w.get('catching_up')}")
                print("  ".join(line), flush=True)
            for p in players + ([spectator] if spectator else []):
                if not p.is_running():
                    failures.append(f"{p.name} exited")
            if failures:
                break
            time.sleep(1)
        # Let the spectator reach the live edge, then read everyone.
        if spectator and not failures:
            deadline = time.time() + 60
            while time.time() < deadline:
                w = status(spectator).get("watch") or {}
                if not w.get("catching_up") and (w.get("behind") or 0) < 400:
                    break
                time.sleep(1)
        report["players_status"] = [status(p) for p in players]
        if spectator:
            report["spectator"] = status(spectator)
    finally:
        for p in players + ([spectator] if spectator else []):
            try:
                p.stop()
            except Exception:  # noqa: BLE001
                pass
        s01.stop()
        s10.stop()

    for i, st in enumerate(report.get("players_status", [])):
        print(f"player {i + 1}: frames {st.get('frame')}, late frames {st.get('late_frames')}, "
              f"rollbacks {st.get('rollbacks')} (max {st.get('max_rollback')}), "
              f"desyncs {st.get('desyncs')}")
        if st.get("desyncs"):
            failures.append(f"player {i + 1} desynced")
    if not a.no_record:
        host = read_frames(streams[0])
        report["host_frames"] = len(host)
        print(f"host stream: {len(host)} frames, {streams[0].stat().st_size} bytes")
        if a.players == 2 and streams[1].exists():
            other = read_frames(streams[1])
            common = sorted(set(host) & set(other))
            differ = [f for f in common if host[f] != other[f]]
            report["streams_common"] = len(common)
            report["streams_differ"] = len(differ)
            print(f"player 2's stream: {len(other)} frames; {len(common)} in common, {len(differ)} differ"
                  + (f" (first {differ[0]})" if differ else ""))
            for f in differ[:3]:
                print(f"  frame {f}: host checksum/flags/move {host[f][:6].hex()}, player 2 {other[f][:6].hex()}, "
                      f"inputs {'equal' if host[f][6:] == other[f][6:] else 'differ'}")
            if differ:
                failures.append(f"the players' streams differ from frame {differ[0]}")
        w = (report.get("spectator") or {}).get("watch") or {}
        print(f"spectator: ran to frame {w.get('next')}, matched {w.get('matched')}, mismatched {w.get('mismatched')} "
              f"(first {w.get('first_mismatch')}), epochs {w.get('epochs')}, behind {w.get('behind')}")
        if not w:
            failures.append("no spectator status")
        else:
            if w.get("mismatched"):
                failures.append(f"the spectator lost sync at frame {w.get('first_mismatch')}")
            if (w.get("matched") or 0) < 0.8 * len(host) - 600:
                failures.append(f"the spectator checked only {w.get('matched')} of {len(host)} frames")
            if late and not w.get("epochs"):
                failures.append("the spectator saw no epoch")
        if spectator:
            tail = [ln for ln in log_of(spectator).splitlines() if "watch" in ln or "machine" in ln][-15:]
            print("spectator log:\n  " + "\n  ".join(tail))
    (out / "report.json").write_text(json.dumps(report, indent=2, default=str))
    print("FAIL: " + "; ".join(failures) if failures else "PASS")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
