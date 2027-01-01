"""Seeds a staging server that talks to the REAL start.gg and parry.gg test tournaments
(`staging.py server platforms real`) with two tournaments linked to them, every entrant there
matched by hand to an account here, so several staging launchers can play the brackets while
start.gg and parry.gg show the results (docs/staging.md "Linked brackets on the real test
tournaments"; docs/design/tournaments.md section 7.3).

    python tools/staging/staging.py --stage <name> server seed-linked [--reset] [--me you@staging.test]
    python tools/staging/staging.py --stage <name> server seed-linked --remove
    python tools/staging/seed_linked.py --reset-only         # the two test brackets back to the start

It makes eight accounts (`l-<name>@staging.test`, password `staging-pass`) and uses the account that
plays every part (`me@staging.test`, made when missing, or `--me`), who runs both tournaments:

    test-9197 (start.gg)   start.gg's tournament/test-9197, event project-singles: nine entrants.
                           The admin's own start.gg entrant is me; the eight added by name are the eight
                           accounts, in name order.
    test (parry.gg)        parry.gg's hidden test-01a1f586, event p-singles: eight added by name
                           (Alder ... Hazel). Alder is me; the others are the accounts of their names.

`--reset` first takes both brackets there back to the start, so they can be played again:
start.gg's with tools/startgg/testbed.py (every result taken back; the bracket stays started),
parry.gg's with its ResetBracket (not started: a TO starts it from the launcher). Only those two
tournaments are ever written to (the server's PLATFORM_WRITES_ONLY says the same).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import secrets
import subprocess
import sys
import urllib.error
import urllib.request
import uuid
from pathlib import Path

import seed_tournaments as base
from seed_tournaments import PASSWORD, api, psql, q

ROOT = Path(__file__).resolve().parents[2]
STARTGG_TOURNAMENT = "test-9197"
STARTGG_EVENT = "project-singles"
PARRY_TOURNAMENT = "test-01a1f586"
PARRY_EVENT = "p-singles"
# (key, display name, main): the parry.gg test event's eight, and start.gg's gamer1..gamer8.
PEOPLE = [
    ("alder", "Alder", "marth"), ("birch", "Birch", "fox"), ("cedar", "Cedar", "falco"),
    ("dogwood", "Dogwood", "peach"), ("elm", "Elm", "sheik"), ("fir", "Fir", "wolf"),
    ("ginkgo", "Ginkgo", "ike"), ("hazel", "Hazel", "lucario"),
]
NAMES = ["test-9197 (start.gg)", "test (parry.gg)"]


def die(msg: str) -> None:
    raise SystemExit(f"seed-linked: {msg}")


def remove() -> None:
    names = ", ".join(q(name) for name in NAMES)
    psql(f"""
BEGIN;
DELETE FROM tournaments WHERE name IN ({names}) AND platform IS NOT NULL;
DELETE FROM users WHERE email LIKE 'l-%@staging.test';
COMMIT;
""")


def reset_platforms() -> None:
    """Both test brackets back to the start (never any other tournament)."""
    testbed = ROOT / "tools" / "startgg" / "testbed.py"
    token = ROOT / "run" / "secrets" / "startgg-token.txt"
    print("start.gg: taking test-9197's results back (tools/startgg/testbed.py reset --go)")
    subprocess.run([sys.executable, "-I", str(testbed), "reset", "--go", "--token-file", str(token)], check=True)
    key = (ROOT / "run" / "secrets" / "parry-key.txt").read_text(encoding="utf-8").strip()

    def parry(method: str, body: dict) -> dict:
        req = urllib.request.Request(
            f"https://grpcweb.parry.gg/parrygg.services.{method}", data=json.dumps(body).encode(),
            headers={"Content-Type": "application/json", "X-API-KEY": key, "User-Agent": "brawlonline-staging/1"},
            method="POST")
        with urllib.request.urlopen(req, timeout=30) as resp:
            return json.loads(resp.read() or b"{}")

    found = parry("EventService/GetEvent", {
        "identifier": {"eventSlugPath": {"tournamentSlug": PARRY_TOURNAMENT, "eventSlug": PARRY_EVENT}},
        "options": {"eventView": "EVENT_VIEW_BRACKET_SUMMARY"}})
    event = found.get("event") or die("parry.gg: the test event is not there")
    if event.get("tournamentId") != "01a1f586-9ae0-7e0f-b68f-7b99c841573d":
        die("parry.gg: not the test tournament")
    for phase in event.get("phases", []):
        for bracket in phase.get("brackets", []):
            print(f"parry.gg: taking the test bracket back ({bracket.get('state')})")
            parry("BracketService/ResetBracket", {"id": bracket["id"]})


class People:
    def __init__(self) -> None:
        self.uid: dict[str, str] = {}
        self.token: dict[str, str] = {}
        self.name: dict[str, str] = {}
        self.code: dict[str, str] = {}
        self.email: dict[str, str] = {}


def make_accounts(me_email: str) -> People:
    people = People()
    pw = base.password_hash()
    lines = ["BEGIN;"]
    for i, (key, name, main) in enumerate(PEOPLE):
        uid, email = str(uuid.uuid4()), f"l-{key}@staging.test"
        code = f"{name.upper()[:4]}#{800 + i}"
        people.uid[key], people.name[key], people.code[key], people.email[key] = uid, name, code, email
        lines.append(
            "INSERT INTO users (uid, email, email_verified_at, pw_hash, display_name, connect_code) VALUES "
            f"({q(uid)}, {q(email)}, now(), {q(pw)}, {q(name)}, {q(code)});")
        lines.append(f"INSERT INTO profiles (uid, mains, country) VALUES ({q(uid)}, ARRAY[{q(main)}], 'us');")
    row = psql(f"SELECT uid, display_name, connect_code FROM users WHERE email = {q(me_email)};").strip()
    if row:
        uid, name, code = row.split("|")
        if not code:
            die(f"{me_email} has no connect code yet: set up online play in the launcher first")
    elif me_email == base.ME_EMAIL:
        uid, name, code = str(uuid.uuid4()), "sarah", "SARA#001"
        if psql(f"SELECT 1 FROM users WHERE connect_code = {q(code)};").strip():
            code = f"SARA#{secrets.randbelow(900) + 100}"
        lines.append(
            "INSERT INTO users (uid, email, email_verified_at, pw_hash, display_name, connect_code) VALUES "
            f"({q(uid)}, {q(me_email)}, now(), {q(pw)}, {q(name)}, {q(code)});")
        lines.append(f"INSERT INTO profiles (uid, mains, country) VALUES ({q(uid)}, ARRAY['peach'], 'se') "
                     "ON CONFLICT (uid) DO NOTHING;")
    else:
        die(f"no account {me_email}: sign it up in a staging launcher first, or leave --me out")
    people.uid["me"], people.name["me"], people.code["me"], people.email["me"] = uid, name, code, me_email
    for key, uid in people.uid.items():
        token = secrets.token_urlsafe(32)
        people.token[key] = token
        digest = hashlib.sha256(token.encode()).hexdigest()
        lines.append("INSERT INTO sessions (token_hash, uid, expires_at, user_agent) VALUES "
                     f"(decode('{digest}', 'hex'), {q(uid)}, now() + interval '30 days', 'seed-linked');")
    lines.append("COMMIT;")
    psql("\n".join(lines) + "\n")
    return people


def linked(p: People, name: str, platform: str, address: str, event: str) -> tuple[str, dict]:
    made = api("POST", "/v1/tournaments", p.token["me"], {"name": name})
    code = made["code"]
    api("POST", f"/v1/tournaments/{code}/state", p.token["me"], {"to": "open"})
    view = api("PUT", f"/v1/tournaments/{code}/platform", p.token["me"], {"platform": platform, "address": address})
    problem = (view.get("platform") or {}).get("alerts") or []
    if any(alert.get("kind") in ("key", "token", "missing", "down") for alert in problem):
        die(f"{name}: the platform cannot be read ({problem}): is the server on the real platforms "
            "(`server platforms real`, then `server restart`)?")
    view = api("PUT", f"/v1/tournaments/{code}/events/1/platform", p.token["me"], {"event": event})
    return code, view


def seed(me_email: str) -> None:
    if not base.PSQL:
        die("run it through `staging.py --stage <name> server seed-linked`")
    p = make_accounts(me_email)
    accounts = [{"email": p.email["me"], "name": p.name["me"], "code": p.code["me"], "note": "TO of both; kitty on start.gg, Alder on parry.gg"}]
    for key, name, _main in PEOPLE:
        accounts.append({"email": p.email[key], "name": name, "code": p.code[key], "note": ""})

    # start.gg: the admin's own entrant is me; gamer1..gamer8 the accounts in order.
    sgg, view = linked(p, NAMES[0], "startgg", f"https://www.start.gg/tournament/{STARTGG_TOURNAMENT}",
                       STARTGG_EVENT)
    people = (view.get("platform") or {}).get("people") or []
    named = sorted((x for x in people if x["id"].startswith("p:")), key=lambda x: x["name"])
    own = [x for x in people if not x["id"].startswith("p:")]
    for person, (key, _name, _main) in zip(named, PEOPLE):
        api("PUT", f"/v1/tournaments/{sgg}/platform/match", p.token["me"], {"id": person["id"], "player": p.uid[key]})
    for person in own[:1]:
        api("PUT", f"/v1/tournaments/{sgg}/platform/match", p.token["me"], {"id": person["id"], "player": p.uid["me"]})

    # parry.gg: the eight by name, Alder being me.
    pgg, view = linked(p, NAMES[1], "parry", f"https://parry.gg/{PARRY_TOURNAMENT}", PARRY_EVENT)
    people = (view.get("platform") or {}).get("people") or []
    by_name = {key_name: key for key, key_name, _main in PEOPLE}
    for person in people:
        key = by_name.get(person["name"])
        if not key:
            continue
        player = p.uid["me"] if key == "alder" else p.uid[key]
        api("PUT", f"/v1/tournaments/{pgg}/platform/match", p.token["me"], {"id": person["id"], "player": player})

    if base.ACCOUNTS_FILE:
        kept = {"password": PASSWORD, "accounts": [], "tournaments": []}
        if os.path.exists(base.ACCOUNTS_FILE):
            with open(base.ACCOUNTS_FILE, encoding="utf-8") as f:
                kept = json.load(f)
        mine = {a["email"] for a in accounts}
        kept["accounts"] = [a for a in kept.get("accounts", []) if a["email"] not in mine
                            and not a["email"].startswith("l-")] + accounts
        with open(base.ACCOUNTS_FILE, "w", encoding="utf-8", newline="\n") as f:
            json.dump(kept, f, indent=2)
            f.write("\n")
    print(f"accounts (password {PASSWORD}):")
    for a in accounts:
        print(f"  {a['email']:<26} {a['name']:<8} {a['code']:<10} {a['note']}")
    print("tournaments:")
    print(f"  {sgg}  {NAMES[0]}  https://www.start.gg/admin/tournament/{STARTGG_TOURNAMENT}/brackets")
    print(f"  {pgg}  {NAMES[1]}  https://parry.gg/{PARRY_TOURNAMENT}/{PARRY_EVENT}")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--remove", action="store_true")
    ap.add_argument("--reset", action="store_true", help="take both test brackets there back to the start first")
    ap.add_argument("--reset-only", action="store_true", help="only take both test brackets there back to the start")
    ap.add_argument("--me", default="")
    args = ap.parse_args()
    if args.reset_only:
        reset_platforms()
        return
    if args.remove:
        remove()
        print("seeded linked tournaments removed")
        return
    if args.reset:
        reset_platforms()
    psql("""
UPDATE tournament_access SET testers_only = false, admins_create = false,
                             updated_at = now(), updated_by = 'seed-linked';
""")
    remove()
    seed(args.me or base.ME_EMAIL)


if __name__ == "__main__":
    main()
