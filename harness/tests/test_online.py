"""Online play end to end: user.json login, Direct matchmaking against our own server, the hand-off
to a rollback session, and Slippi's disconnect timeout.

Needs the real Dolphin build (``dolphin``) and the server binaries plus a Postgres (``server``,
see ``ppharness/backend.py``): ``cargo build --workspace`` in ``server/``, then
``pytest -m "dolphin and server" tests/test_online.py``.
"""

from __future__ import annotations

import json
import os
import re
import socket
import sys
import time
from pathlib import Path
from typing import Any, Callable, Iterator

import pytest

from ppharness.backend import BackendError, OnlineBackend, OnlineUser, server_binary
from ppharness.fake_igd import Call, FakeIGD
from ppharness.instance import DolphinInstance, InstanceConfig
from ppharness.netsim import NetSim

pytestmark = [pytest.mark.dolphin, pytest.mark.server]


def _wait(pred: Callable[[], Any], timeout: float, what: str, interval: float = 0.2) -> Any:
    # PPHARNESS_TIMEOUT_SCALE: a game that runs slowly (a recomp in WSL renders in software) gets longer.
    timeout *= float(os.environ.get("PPHARNESS_TIMEOUT_SCALE") or 1)
    deadline = time.monotonic() + timeout
    while True:
        v = pred()
        if v:
            return v
        if time.monotonic() > deadline:
            raise AssertionError(f"timed out after {timeout:.0f}s waiting for {what}")
        time.sleep(interval)


def _make_backend(**kw: Any) -> OnlineBackend:
    for b in ("accounts", "mm", "admin"):
        if not server_binary(b).exists():
            pytest.skip(f"{server_binary(b)} not built (cargo build --workspace in server/)")
    try:
        return OnlineBackend(**kw).start()
    except BackendError as e:
        pytest.skip(f"no local backend: {e}")


@pytest.fixture(scope="module")
def backend() -> Iterator[OnlineBackend]:
    # PPHARNESS_KEEP_BACKEND=1: keep the servers' logs (run/backends/be-*) after a passing module too.
    be = _make_backend(keep=bool(os.environ.get("PPHARNESS_KEEP_BACKEND")))
    try:
        yield be
    finally:
        be.stop()


def _online_config(be: OnlineBackend, mm_port: int | None = None, **kw: Any) -> InstanceConfig:
    return InstanceConfig(dolphin_ini={"Online": {
        "UseDevServer": True,
        "MatchmakingPort": mm_port or be.mm_port,
        "DevAccountsUrl": be.accounts_url,
    }}, **kw)


def _launch(dolphin: Callable[..., DolphinInstance], name: str, cfg: InstanceConfig,
            user: OnlineUser | None) -> DolphinInstance:
    inst = dolphin(name, config=cfg, boot=None)
    inst.create()
    if user is not None:
        user.write_user_json(inst.user_dir)
    inst.launch()
    inst.connect()
    return inst


def _logged_in(inst: DolphinInstance, user: OnlineUser) -> dict[str, Any]:
    st = _wait(lambda: (lambda s: s if s["logged_in"] and s["user_fetch"] == "fetched" else None)(
        inst.client.online_status()), 20, "the login")
    assert st["uid"] == user.uid
    assert st["connect_code"] == user.connect_code
    assert st["display_name"] == user.display_name
    assert st["app_state_name"] == "logged_in"
    assert st["has_play_key"] and "playKey" not in st and "play_key" not in st
    # The game names it as it sees it (a recomp in WSL: /mnt/<drive>/..., RecompInstance.game_path).
    expected = Path(inst.user_dir) / "Online" / "user.json"
    assert Path(st["user_json_path"]) == Path(getattr(inst, "game_path", str)(expected))
    return st


def _search_both(a: DolphinInstance, b: DolphinInstance, ua: OnlineUser, ub: OnlineUser,
                 **kw: Any) -> list[dict[str, Any]]:
    a.client.mm_search_direct(ub.connect_code, **kw)
    b.client.mm_search_direct(ua.connect_code, **kw)

    def done() -> list[dict[str, Any]] | None:
        st = [i.client.mm_status() for i in (a, b)]
        if any(s["state"] == "error" for s in st):
            raise AssertionError(f"matchmaking error: {[(s['error'], s['error_source']) for s in st]}")
        return st if all(s["state"] == "connection_success" for s in st) else None

    return _wait(done, 60, "both instances to match and connect")


def _check_match(sa: dict[str, Any], sb: dict[str, Any], ua: OnlineUser, ub: OnlineUser) -> None:
    ma, mb = sa["match"], sb["match"]
    assert ma["match_id"] == mb["match_id"] and ma["match_id"].startswith("mode.direct-")
    # Exactly one decider, and it is port 1 on both sides.
    assert ma["is_host"] != mb["is_host"]
    assert [p["uid"] for p in ma["players"]] == [p["uid"] for p in mb["players"]]
    host_uid = ua.uid if ma["is_host"] else ub.uid
    assert ma["players"][0]["uid"] == host_uid and ma["players"][0]["port"] == 1
    for st, me, other in ((sa, ua, ub), (sb, ub, ua)):
        m = st["match"]
        local = [p for p in m["players"] if p["is_local"]]
        remote = [p for p in m["players"] if not p["is_local"]]
        assert len(local) == 1 and len(remote) == 1
        assert (local[0]["uid"], local[0]["connect_code"], local[0]["display_name"]) == \
            (me.uid, me.connect_code, me.display_name)
        assert (remote[0]["uid"], remote[0]["connect_code"], remote[0]["display_name"]) == \
            (other.uid, other.connect_code, other.display_name)
        assert m["local_player_index"] == local[0]["port"] - 1
        assert m["local_port"] == st["local_port"]
        assert st["lan_address"].endswith(f":{st['local_port']}")
        assert st["tickets"] == 1 and st["connect_attempts"] == 1
    # Peer endpoints: each side reached the other's punched port (both share 127.0.0.1 as their
    # external address, so Slippi's rule picks the LAN address).
    for st, other in ((sa, sb), (sb, sa)):
        remote = [p for p in st["match"]["players"] if not p["is_local"]][0]
        assert st["match"]["remote_addresses"] == [remote["ip_address_lan"]]
        assert st["match"]["remote_addresses"] == [other["lan_address"]]
        assert st["match"]["connected_addresses"] == [f"127.0.0.1:{other['local_port']}"]


def test_online_status_logged_out_then_login(backend: OnlineBackend,
                                             dolphin: Callable[..., DolphinInstance]) -> None:
    """No user.json: logged out. Writing it (as the launcher does on Play) logs in within the
    500 ms watch interval, without a restart."""
    user = backend.create_user("carol", "CARO")
    inst = _launch(dolphin, "online-login", _online_config(backend), None)
    st = inst.client.online_status()
    assert not st["logged_in"] and st["app_state_name"] == "logged_out" and st["watching"]
    user.write_user_json(inst.user_dir)
    _logged_in(inst, user)
    assert not inst.client.online_status()["watching"]  # Slippi stops watching once logged in


def test_direct_match(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance]) -> None:
    """Two instances search Direct for each other's code: both match, with one host, the right
    peer info and a working P2P connection on the punched ports."""
    ua, ub = backend.create_user("alice", "ALIC"), backend.create_user("bob", "BOB")
    cfg = _online_config(backend)
    a = _launch(dolphin, "online-a", cfg, ua)
    b = _launch(dolphin, "online-b", cfg, ub)
    _logged_in(a, ua)
    _logged_in(b, ub)
    sa, sb = _search_both(a, b, ua, ub, session="none")
    _check_match(sa, sb, ua, ub)
    assert sa["handoff"] == sb["handoff"] == "kept"
    for i, s in ((a, sa), (b, sb)):
        st = i.client.mm_cancel()
        assert st["state"] == "idle" and not st["searching"]
        # A server on 127.0.0.1 gets no UPnP mapping (it would only add mappings to the router).
        log_text = i.log_path.read_text(errors="replace")
        assert "UPnP: mapped" not in log_text
        port = s["local_port"]
        assert f"The server sees us at 127.0.0.1:{port} (port {port})" in log_text


def test_direct_match_with_a_manual_port(backend: OnlineBackend,
                                         dolphin: Callable[..., DolphinInstance]) -> None:
    """"Manual Port Forward": A's port is open (the server's packet gets through to it), so the
    match is played on it. B's is held by another program: its search says so and goes on with a
    port of its own (until 2026-12-25 it failed: "Failed to create mm client")."""
    ua, ub = backend.create_user("alice", "ALIC"), backend.create_user("bob", "BOB")
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as free, \
            socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as taken:
        free.bind(("0.0.0.0", 0))
        taken.bind(("0.0.0.0", 0))
        open_port, taken_port = (s.getsockname()[1] for s in (free, taken))
        free.close()
        insts = []
        for name, user, port in (("a", ua, open_port), ("b", ub, taken_port)):
            cfg = _online_config(backend)
            cfg.dolphin_ini["Online"].update({"ForceNetplayPort": True, "NetplayPort": port})
            insts.append(_launch(dolphin, f"manual-port-{name}", cfg, user))
        a, b = insts
        _logged_in(a, ua)
        _logged_in(b, ub)
        sa, sb = _search_both(a, b, ua, ub, session="none")
        _check_match(sa, sb, ua, ub)
        assert sa["local_port"] == open_port
        a.wait_for_log(rf"Manual port {open_port}: open from the outside, used")
        a.wait_for_log(rf"The server sees us at 127.0.0.1:{open_port} "
                       rf"\(port {open_port}, manually forwarded\)")
        assert sb["local_port"] != taken_port
        b.wait_for_log(rf"Manual port {taken_port}: set but in use")
        for i in insts:
            assert i.client.mm_cancel()["state"] == "idle"


def test_direct_match_cancelled_right_after_the_connect(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance]) -> None:
    """Bug report #831: a player whose search is cancelled just after the P2P connect (in the
    500 ms settle before the hand-off) tells the other, whose search goes on. Before, the other
    handed the match to its session, which waited 20 s on the CSS for a player it never heard
    from."""
    ua, ub = backend.create_user("dora", "DORA"), backend.create_user("erin", "ERIN")
    cfg = _online_config(backend)
    a = _launch(dolphin, "online-cancel-a", cfg, ua)
    b = _launch(dolphin, "online-cancel-b", cfg, ub)
    _logged_in(a, ua)
    _logged_in(b, ub)
    b_log = b.log_path
    a.client.mm_search_direct(ub.connect_code, session="none")
    b.client.mm_search_direct(ua.connect_code, session="none")
    # B has connected (its settle runs for 500 ms): A cancels now.
    _wait(lambda: "Online connection successful!" in b_log.read_text(errors="replace"), 60,
          "B's P2P connect", interval=0.005)
    st = a.client.mm_cancel()
    assert st["state"] == "idle" and not st["searching"]
    text = _wait(lambda: (lambda t: t if "gave the match up" in t else None)(
        b_log.read_text(errors="replace")), 5, "B to hear that A gave the match up")
    assert re.search(r"P\d DORA#\d+ gave the match up (during|after) the connect", text), text
    assert "Connection success!" not in text
    # B searches for A again (Direct), with a new ticket; nothing was handed off.
    sb = _wait(lambda: (lambda s: s if s["tickets"] >= 2 else None)(b.client.mm_status()), 10,
               "B's next ticket")
    assert sb["state"] in ("initializing", "matchmaking") and sb["searching"], sb
    assert sb["handoff"] != "kept"
    b.client.mm_cancel()


def _lan_address() -> str:
    """This machine's address toward the internet (no packet is sent)."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.connect(("192.0.2.1", 9))
        return s.getsockname()[0]


def test_direct_match_maps_the_port_with_upnp(dolphin: Callable[..., DolphinInstance]) -> None:
    """With mm on the LAN address (not 127.0.0.1), each search asks the router to forward its UDP
    port (external = internal, to this machine) before contacting mm (Common::UPnP::MapUdpPort),
    the match still connects, and quitting removes the mapping. The router is ppharness's fake
    IGD, which only takes permanent leases: the 2 h lease is refused (725) and the mapping is made
    again with 0. Whether a real NAT then forwards the port was checked with miniupnpd in network
    namespaces (docs/backend-design.md 1.4, "a UPnP mapping of the port")."""
    lan = _lan_address()
    if lan.startswith("127."):
        pytest.skip("no LAN address")
    try:
        igd = FakeIGD(lan, permanent_leases_only=True).start()
    except OSError as e:
        pytest.skip(f"cannot listen for SSDP on {lan}: {e}")
    be = _make_backend(mm_host=lan)
    try:
        ua, ub = be.create_user("alice", "ALIC"), be.create_user("bob", "BOB")
        cfg = InstanceConfig(dolphin_ini={"Online": {
            "MatchmakingHost": lan,
            "MatchmakingPort": be.mm_port,
            "AccountsUrl": be.accounts_url,
        }})
        a = _launch(dolphin, "upnp-a", cfg, ua)
        b = _launch(dolphin, "upnp-b", cfg, ub)
        _logged_in(a, ua)
        _logged_in(b, ub)
        sa, sb = _search_both(a, b, ua, ub, session="none")
        for i in (a, b):
            found = i.wait_for_log(r"UPnP: (router at (\S+) for (\S+?)[,;].*|no router with UPnP "
                                   r"found|discovery failed.*)", timeout=10)
            if found.group(2) != igd.control_url:
                pytest.fail(f"Dolphin did not use the fake router: {found.group(0)}")
            assert found.group(3) == lan
            assert "internet address 11.22.33.44" in found.group(0)
        ports = {sa["local_port"], sb["local_port"]}
        for i, st in ((a, sa), (b, sb)):
            port = st["local_port"]
            # Mapped before the server was contacted, and the server saw that port.
            mapped = i.wait_for_log(rf"UPnP: mapped UDP port {port} to {re.escape(lan)}")
            seen = i.wait_for_log(rf"\[Matchmaking\] The server sees us at "
                                  rf"{re.escape(lan)}:{port} \(port {port}, UPnP-mapped\)")
            assert mapped.start() < seen.start()
            i.client.mm_cancel()
        # Other programs on this machine may find the fake router too (a game-streaming host mapped
        # its TCP ports to it): only Dolphin's UDP mappings count.
        def dolphins(action: str) -> list[Call]:
            return [c for c in igd.mapping_calls() if c.action == action and
                    c.args.get("NewProtocol") == "UDP" and
                    c.args.get("NewExternalPort") in {str(p) for p in ports}]

        adds = dolphins("AddPortMapping")
        # Each port: the 2 h lease (refused), then a permanent one, for this machine's port.
        for port in ports:
            mine = [c for c in adds if c.args.get("NewExternalPort") == str(port)]
            assert [(c.args.get("NewLeaseDuration"), c.error) for c in mine] == \
                [("7200", 725), ("0", 0)], mine
            for c in mine:
                assert c.args.get("NewInternalPort") == str(port)
                assert c.args.get("NewInternalClient") == lan
                assert c.args.get("NewPortMappingDescription") == f"Brawl Online UDP {port}"
        assert len(adds) == 4
        for i, st in ((a, sa), (b, sb)):
            i.stop()
            assert re.search(rf"UPnP: removed the mapping of UDP port {st['local_port']}\b",
                             i.log_path.read_text(errors="replace"))
        assert sorted(c.args.get("NewExternalPort") for c in dolphins("DeletePortMapping")) == \
            sorted(str(p) for p in ports)
    finally:
        be.stop()
        igd.stop()


def test_router_that_loses_mappings_gets_no_more(dolphin: Callable[..., DolphinInstance]) -> None:
    """A router that lost two mappings in a row gets none from the third search on, nor after a
    restart (`[Online] UPnPLosingRouter`), as a connection can break when it drops one (bug report
    #1215). The searches still reach the server."""
    lan = _lan_address()
    if lan.startswith("127."):
        pytest.skip("no LAN address")
    try:
        igd = FakeIGD(lan, loses_mappings=True).start()
    except OSError as e:
        pytest.skip(f"cannot listen for SSDP on {lan}: {e}")
    be = _make_backend(mm_host=lan)
    try:
        user = be.create_user("alice", "ALIC")
        online = {"MatchmakingHost": lan, "MatchmakingPort": be.mm_port, "AccountsUrl": be.accounts_url}

        def mapped() -> int:
            return len([c for c in igd.mapping_calls() if c.action == "AddPortMapping" and
                        c.args.get("NewPortMappingDescription", "").startswith("Brawl Online UDP")])

        def search(i: DolphinInstance) -> None:
            i.client.mm_search_direct("NOBO#001", session="none")
            _wait(lambda: i.client.mm_status()["state"] == "matchmaking", 30, "the ticket")
            i.client.mm_cancel()

        a = _launch(dolphin, "upnp-loses", InstanceConfig(dolphin_ini={"Online": online}), user)
        _logged_in(a, user)
        for n in (1, 2, 2):
            search(a)
            a.wait_for_log(rf"UPnP: router at {re.escape(igd.control_url)} ", timeout=10)
            assert mapped() == n
        a.wait_for_log(r"UPnP: the router lost 2 mappings in a row")
        a.stop()

        known = {**online, "UPnPLosingRouter": igd.control_url}
        assert f"UPnPLosingRouter = {igd.control_url}" in \
            (a.user_dir / "Config" / "Dolphin.ini").read_text(errors="replace")
        b = _launch(dolphin, "upnp-lost", InstanceConfig(dolphin_ini={"Online": known}), user)
        _logged_in(b, user)
        search(b)
        b.wait_for_log(r"UDP port \d+ is not mapped: this router loses its mappings")
        assert mapped() == 2
    finally:
        be.stop()
        igd.stop()


def test_direct_match_through_netsim(backend: OnlineBackend,
                                     dolphin: Callable[..., DolphinInstance]) -> None:
    """The same with each client's matchmaking traffic going through a netsim proxy (`typical`:
    40 ms RTT, jitter, 0.5 % loss). The P2P connection does not: the server hands each client the
    other's real address (see docs/harness-protocol.md, Online)."""
    ua, ub = backend.create_user("dave", "DAVE"), backend.create_user("erin", "ERIN")
    sims = [NetSim(("127.0.0.1", backend.mm_port), ("127.0.0.1", 0), "typical", seed=s).start()
            for s in (1, 2)]
    try:
        a = _launch(dolphin, "online-ns-a", _online_config(backend, sims[0].listen_port), ua)
        b = _launch(dolphin, "online-ns-b", _online_config(backend, sims[1].listen_port), ub)
        _logged_in(a, ua)
        _logged_in(b, ub)
        sa, sb = _search_both(a, b, ua, ub, session="none")
        _check_match(sa, sb, ua, ub)
        for st, sim in ((sa, sims[0]), (sb, sims[1])):
            local = [p for p in st["match"]["players"] if p["is_local"]][0]
            # The server saw the proxy's upstream socket, not the client's own port.
            assert local["ip_address"] != local["ip_address_lan"]
            stats = sim.stats()
            assert stats["up"]["packets_in"] > 0 and stats["down"]["packets_in"] > 0, stats
            assert st["server"] == f"127.0.0.1:{sim.listen_port}"
        for i in (a, b):
            i.client.mm_cancel()
    finally:
        for s in sims:
            s.stop()


def _game_running(inst: DolphinInstance) -> bool:
    ns = inst.client.netplay_status()
    return bool(ns.game_running and ns.rollback and ns.rollback.get("session_started"))


def _freeze(pid: int, suspend: bool) -> None:
    if sys.platform == "win32":
        import ctypes
        ntdll, k32 = ctypes.WinDLL("ntdll"), ctypes.WinDLL("kernel32")
        h = k32.OpenProcess(0x0800, False, pid)  # PROCESS_SUSPEND_RESUME
        try:
            (ntdll.NtSuspendProcess if suspend else ntdll.NtResumeProcess)(h)
        finally:
            k32.CloseHandle(h)
    else:
        import os
        import signal
        os.kill(pid, signal.SIGSTOP if suspend else signal.SIGCONT)


@pytest.mark.slow
def test_direct_match_hands_off_to_rollback_session(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance]) -> None:
    """After the match the connected peer is handed to the whole-machine netplay backend (the
    fallback; the default is the gameplay session, tests/test_online_game.py): the decider hosts
    on its punched port, the other joins from its punched port, the game boots on both under
    GekkoNet. Then Slippi's disconnect rule: a peer silent for
    6 s stays in (GekkoNet's old 5 s would have dropped it); one silent for longer is dropped
    after ~7.2 s (Online::PeerSilenceTimeoutMs) and the game ends on both sides."""
    ua, ub = backend.create_user("frank", "FRAN"), backend.create_user("gina", "GINA")
    cfg = _online_config(backend)
    a = _launch(dolphin, "online-ho-a", cfg, ua)
    b = _launch(dolphin, "online-ho-b", cfg, ub)
    _logged_in(a, ua)
    _logged_in(b, ub)
    sa, sb = _search_both(a, b, ua, ub, session="auto", backend="netplay")
    _check_match(sa, sb, ua, ub)
    host, guest = (a, b) if sa["match"]["is_host"] else (b, a)
    hs, gs = (sa, sb) if host is a else (sb, sa)

    _wait(lambda: _game_running(host) and _game_running(guest), 120,
          "the game to start under rollback on both")
    for inst, st, role in ((host, hs, "host"), (guest, gs, "guest")):
        sess = inst.client.mm_status()["session"]
        assert sess["backend"] == "netplay" and sess["phase"] == "running", sess
        assert sess["detail"]["role"] == role
        assert sess["detail"]["local_port"] == st["local_port"]
        assert inst.client.mm_status()["handoff"] == "started"
    assert host.client.netplay_status().role == "host"
    assert guest.client.netplay_status().role == "client"
    assert len(host.client.netplay_status().players) == 2
    # The guest's netplay client connected from its punched port to the host's.
    assert guest.client.mm_status()["session"]["detail"]["peer"] == f"127.0.0.1:{hs['local_port']}"
    host.wait_for_log(r"GekkoNet: disconnect timeout 7191 ms", timeout=10)

    # Let the match run a little, then stall the guest for 6 s: no disconnect.
    f0 = host.client.netplay_status().rollback["current_frame"]
    _wait(lambda: host.client.netplay_status().rollback["current_frame"] > f0 + 120, 30, "frames")
    pid = guest.process.pid
    _freeze(pid, True)
    try:
        time.sleep(6.0)
        assert host.client.netplay_status().rollback["peer_disconnects"] == 0
    finally:
        _freeze(pid, False)
    f1 = host.client.netplay_status().rollback["current_frame"]
    _wait(lambda: host.client.netplay_status().rollback["current_frame"] > f1 + 120, 30,
          "the match to go on after a 6 s stall")
    assert host.client.netplay_status().rollback["peer_disconnects"] == 0

    # Now a peer that stays silent: dropped after Slippi's ~7.2 s, and the game ends.
    _freeze(pid, True)
    t0 = time.monotonic()
    dropped_at = None
    try:
        while time.monotonic() - t0 < 12:
            ns = host.client.netplay_status()
            if ns.rollback and ns.rollback["peer_disconnects"] > 0:
                dropped_at = time.monotonic() - t0
                break
            time.sleep(0.05)
    finally:
        _freeze(pid, False)
    assert dropped_at is not None, "the silent peer was never dropped"
    print(f"silent peer dropped after {dropped_at:.2f} s")
    assert 6.9 <= dropped_at <= 8.5, f"dropped after {dropped_at:.2f}s, expected ~7.2s"
    host.wait_for_log(r"GekkoNet: Player \d+ disconnected", timeout=5)
    _wait(lambda: not host.client.status().running and not guest.client.status().running, 30,
          "the game to stop on both sides")
    for i in (host, guest):
        i.client.mm_cancel()


# --------------------------------------------------------------------------- errors


def _search_error(inst: DolphinInstance, timeout: float = 30, **search: Any) -> dict[str, Any]:
    if "mode" in search:
        inst.client.mm_search(**search)
    else:
        inst.client.mm_search_direct(**search)
    st = _wait(lambda: (lambda s: s if s["state"] == "error" else None)(inst.client.mm_status()),
               timeout, "the matchmaking error")
    assert st["state_code"] == 5
    inst.client.mm_cancel()
    return st


def test_search_errors(backend: OnlineBackend, dolphin: Callable[..., DolphinInstance]) -> None:
    """Server refusals reach the client as ERROR_ENCOUNTERED with the server's text."""
    me, other = backend.create_user("hank", "HANK"), backend.create_user("ivy", "IVY")
    inst = _launch(dolphin, "online-err", _online_config(backend), me)
    _logged_in(inst, me)

    st = _search_error(inst, mode="ranked")
    assert st["error"] == "Ranked isn't available yet."   # server/crates/mm/src/messages.rs
    assert st["error_source"] == "create_ticket"

    st = _search_error(inst, code=me.connect_code)
    assert st["error"] == "That is your own connect code."

    time.sleep(2.2)  # the server takes one ticket per account per 2 s
    # A rotated play key (password change, ban, admin): the file's key is no longer valid.
    backend.admin("user", "rotate-play-key", me.email)
    st = _search_error(inst, code=other.connect_code)
    assert st["error"] == "Login expired. Log in again."
    assert st["error_source"] == "create_ticket"


def test_search_expires(dolphin: Callable[..., DolphinInstance]) -> None:
    """A Direct search the opponent never answers ends with the server's expiry error
    (get-ticket-resp), not silence. Server TTL shortened to 3 s for the test."""
    be = _make_backend(ticket_ttl_secs=3)
    try:
        me, other = be.create_user("jack", "JACK"), be.create_user("kim", "KIM")
        inst = _launch(dolphin, "online-exp", _online_config(be), me)
        _logged_in(inst, me)
        st = _search_error(inst, timeout=30, code=other.connect_code)
        assert st["error"] == f"{other.connect_code} didn't connect in time."
        assert st["error_source"] == "get_ticket"
    finally:
        be.stop()


def test_mm_server_unreachable(backend: OnlineBackend,
                               dolphin: Callable[..., DolphinInstance]) -> None:
    """Nobody on the configured port: Slippi's 20 x 500 ms connect, then our line (#697)."""
    from ppharness.instance import find_free_port
    import socket
    me = backend.create_user("lou", "LOU")
    dead_port = find_free_port(kind=socket.SOCK_DGRAM)
    inst = _launch(dolphin, "online-dead", _online_config(backend, dead_port), me)
    _logged_in(inst, me)
    t0 = time.monotonic()
    st = _search_error(inst, timeout=30, code="ZZ#1")
    assert st["error"] == "Can't reach the server.\nA VPN or firewall can block it."
    assert st["error_source"] == "client"
    assert 9 <= time.monotonic() - t0 <= 20


def test_failed_dns_uses_the_kept_server_address(
        backend: OnlineBackend, dolphin: Callable[..., DolphinInstance]) -> None:
    """The server's name cannot be looked up (.invalid never can), as on a player's PC whose DNS
    fails for a while (bug #1047): a search goes to the address an earlier run kept
    (Online/ServerAddress.h). Without one it says so at once, as before."""
    host = "mm.brawlonline.invalid"
    cfg = InstanceConfig(dolphin_ini={"Online": {
        "MatchmakingHost": host,
        "MatchmakingPort": backend.mm_port,
        "AccountsUrl": backend.accounts_url,
    }})
    me = backend.create_user("nora", "NORA")

    first = _launch(dolphin, "online-dns-first", cfg, me)
    _logged_in(first, me)
    st = _search_error(first, code=me.connect_code)
    assert st["error"].startswith("Can't reach the server.")
    assert st["error_source"] == "client"
    first.stop()

    inst = dolphin("online-dns-kept", config=cfg, boot=None)
    inst.create()
    me.write_user_json(inst.user_dir)
    (Path(inst.user_dir) / "Online" / "server-address.json").write_text(
        json.dumps({"host": host, "address": "127.0.0.1"}), encoding="utf-8")
    inst.launch()
    inst.connect()
    _logged_in(inst, me)
    st = _search_error(inst, code=me.connect_code)
    assert st["error"] == "That is your own connect code."  # the server's own answer
    inst.wait_for_log(rf"the lookup of {re.escape(host)} failed \(this PC's DNS\); "
                      r"using 127\.0\.0\.1 from before")
