"""Seeds a staging server with tournaments played from the stand-in start.gg and parry.gg
(fake_platforms.py), with people in every link state, so one person can see every side of the
connections alone (docs/staging.md "Connections"; docs/design/tournaments.md section 21).

    python tools/staging/staging.py --stage <name> server seed-connections [--me you@staging.test]
    python tools/staging/staging.py --stage <name> server seed-connections --remove

It makes eight accounts (`c-<name>@staging.test`, password `staging-pass`) and uses the account that
plays every part (`me@staging.test`, made when missing, or `--me`). Then, through the API as those
accounts, and by writing what the stand-in platforms answer:

    Parry Weekly 7     parry.gg, run by Marlo (c-marlo). The bot is a manager and the sign-up has the
                       connect code question. Nine signed up: me (my code typed loosely: a request
                       waits for me, "Is this you?"), Ember (said Yes: linked), Rook (typed a name: no
                       such code), Vex (said No: declined), Juno (typed Ember's code: a conflict), Pip
                       (no answer; Marlo matched them by hand), Moss (no answer: not linked), Quill
                       (their own request waits) and a player added by name.
    Parry Setup Night  parry.gg, run by me. Hidden there and the bot not in it: the staff's alert.
                       Make the bot a manager in <stage>/fake-platforms.json ("bot": 2) and the next
                       alert is the missing question, with Add.
    Start.gg Open      start.gg, run by Marlo, who linked start.gg as an organizer. Five signed up: me
                       (not linked: the Link button), Ember (linked), Rook and Vex (not linked), and
                       one added by name.
    Start.gg Setup     start.gg, run by me, who has not linked: the staff's alert, and the words for
                       the sign-up with the address players link at.

The stand-in's start.gg users are the same people (`<stage>/fake-platforms.json`): its consent page
lists them, so a browser sent there by the launcher's Link, or by the website's /link/ page, links
whoever is clicked.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import secrets
import urllib.error
import urllib.request
import uuid

import seed_tournaments as base
from seed_tournaments import PASSWORD, api, psql, q

FAKE_FILE = os.environ.get("STAGING_FAKE_PLATFORMS", "")

# (key, display name, main, country, start.gg user id).
PEOPLE = [
    ("marlo", "Marlo", "marth", "us", 9100), ("ember", "Ember", "roy", "ca", 9101), ("rook", "Rook", "ike", "us", 9102),
    ("vex", "Vexa", "wolf", "se", 9103), ("juno", "Juno", "peach", "mx", 9104), ("pip", "Pip", "pikachu", "gb", 9105),
    ("moss", "Moss", "ivysaur", "de", 9106), ("quill", "Quill", "falco", "fr", 9107),
]
ME_STARTGG = 9001
NAMES = ["Parry Weekly 7", "Parry Setup Night", "Start.gg Open", "Start.gg Setup"]


def die(msg: str) -> None:
    raise SystemExit(f"seed-connections: {msg}")


def remove() -> None:
    names = ", ".join(q(name) for name in NAMES)
    psql(f"""
BEGIN;
DELETE FROM tournaments WHERE created_by IN (SELECT uid FROM users WHERE email LIKE 'c-%@staging.test');
DELETE FROM tournaments WHERE name IN ({names}) AND platform IS NOT NULL;
DELETE FROM platform_link_requests WHERE platform_user_id LIKE 'p-%';
DELETE FROM platform_links WHERE platform_user_id LIKE 'p-%' OR platform_user_id IN ('{ME_STARTGG}');
DELETE FROM users WHERE email LIKE 'c-%@staging.test';
COMMIT;
""")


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
    for i, (key, name, main, country, _startgg) in enumerate(PEOPLE):
        uid, email = str(uuid.uuid4()), f"c-{key}@staging.test"
        code = f"{''.join(c for c in name.upper() if c.isalpha())[:4]}#{700 + i}"
        people.uid[key], people.name[key], people.code[key], people.email[key] = uid, name, code, email
        lines.append(
            "INSERT INTO users (uid, email, email_verified_at, pw_hash, display_name, connect_code) VALUES "
            f"({q(uid)}, {q(email)}, now(), {q(pw)}, {q(name)}, {q(code)});")
        lines.append(f"INSERT INTO profiles (uid, mains, country) VALUES ({q(uid)}, ARRAY[{q(main)}], {q(country)});")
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
                     f"(decode('{digest}', 'hex'), {q(uid)}, now() + interval '30 days', 'seed-connections');")
    lines.append("COMMIT;")
    psql("\n".join(lines) + "\n")
    return people


class Stay(urllib.request.HTTPRedirectHandler):
    """Keeps to the answer that redirects: its cookie is what is wanted."""

    def http_error_303(self, req, fp, code, msg, headers):  # noqa: ANN001, ANN201
        return fp

    http_error_302 = http_error_307 = http_error_303


def link_startgg(p: People, who: str, manage: bool = False) -> None:
    """Links `who`'s account to their stand-in start.gg user, as the launcher's Link does, without
    a browser: the ticket from the server, the return start.gg would send the browser on, and the
    page's Approve, with the cookie that return gave."""
    url = api("POST", "/v1/me/links/startgg", p.token[who], {"manage": manage})["url"]
    ticket = url.rsplit("t=", 1)[-1]
    back = f"{base.BASE}/v1/link/startgg/callback?code={who}&state={ticket}"
    agent = {"User-Agent": "seed-connections"}
    try:
        with urllib.request.build_opener(Stay).open(urllib.request.Request(back, headers=agent), timeout=30) as r:
            cookies = r.headers.get_all("Set-Cookie") or []
        key = next((c.split(";")[0] for c in cookies if c.startswith("pp_link_key=")), None)
        if key is None:
            die(f"linking start.gg for {who}: nothing waits for Approve")
        approve = urllib.request.Request(f"{base.BASE}/v1/link/startgg/pending", data=b"", method="POST",
                                         headers={**agent, "Cookie": key})
        with urllib.request.urlopen(approve, timeout=30):
            pass
    except urllib.error.HTTPError as e:
        die(f"linking start.gg for {who}: {e.code} {e.read().decode(errors='replace')[:300]}")


def answer(p: People, who: str, parry_user: str, yes: bool) -> None:
    links = api("GET", "/v1/me/links", p.token[who])
    request = next((r for r in links["requests"] if r["userId"] == parry_user), None)
    if request is None:
        die(f"{who} has no request from {parry_user}: {links['requests']}")
    api("POST", f"/v1/me/links/requests/{request['id']}", p.token[who], {"yes": yes})


def tournament(p: People, owner: str, name: str, platform: str, address: str) -> str:
    made = api("POST", "/v1/tournaments", p.token[owner], {"name": name})
    code = made["code"]
    api("POST", f"/v1/tournaments/{code}/state", p.token[owner], {"to": "open"})
    api("PUT", f"/v1/tournaments/{code}/platform", p.token[owner], {"platform": platform, "address": address})
    return code


def check(p: People, who: str, code: str) -> dict:
    psql(f"UPDATE tournaments SET platform_read = NULL WHERE code = {q(code)};")
    return api("POST", f"/v1/tournaments/{code}/platform/check", p.token[who], {})


def seed(me_email: str) -> None:
    if not FAKE_FILE:
        die("run it through `staging.py --stage <name> server seed-connections`")
    remove()
    p = make_accounts(me_email)

    def loose(code: str) -> str:
        return code.lower().replace("#", " ")

    # What the platforms answer.
    users = {key: {"id": startgg, "slug": f"user/{hashlib.sha1(key.encode()).hexdigest()[:8]}", "tag": name}
             for key, name, _main, _country, startgg in PEOPLE}
    users["me"] = {"id": ME_STARTGG, "slug": "user/5a7a4001", "tag": p.name["me"]}
    question = {"id": "q1", "label": "Brawl Online connect code (CODE#123)", "type": "FORM_FIELD_TYPE_TEXT"}
    state = {
        "parry": {"tournaments": {
            "parry-weekly-7": {
                "id": "01a20000-0000-7000-8000-000000000007", "name": "Parry Weekly 7", "hidden": False, "bot": 2,
                "questions": [question],
                "signups": [
                    {"user": "p-me", "tag": f"{p.name['me']}_pg", "typed": loose(p.code["me"])},
                    {"user": "p-ember", "tag": "Ember", "typed": p.code["ember"]},
                    {"user": "p-rook", "tag": "rook the rookie", "typed": "rook"},
                    {"user": "p-vex", "tag": "Vexa", "typed": p.code["vex"].replace("#", "-")},
                    {"user": "p-juno", "tag": "juno!!", "typed": p.code["ember"]},
                    {"user": "p-pip", "tag": "Pip"},
                    {"user": "p-moss", "tag": "MossMan"},
                    {"user": "p-quill", "tag": "Quill", "typed": p.code["quill"].replace("#", "")},
                    {"user": "p-guest", "tag": "Guest Player", "anonymous": True},
                ]},
            "parry-setup-night": {
                "id": "01a20000-0000-7000-8000-000000000008", "name": "Parry Setup Night", "hidden": True, "bot": 0,
                "questions": [], "signups": []},
        }},
        "startgg": {
            # Nobody is picked for the browser: the consent page lists the users.
            "auto": None,
            "users": users,
            "tournaments": {
                "startgg-open": {"id": 990001, "name": "Start.gg Open", "participants": [
                    {"id": 1, "tag": p.name["me"], "user": ME_STARTGG},
                    {"id": 2, "tag": "Ember", "user": users["ember"]["id"]},
                    {"id": 3, "tag": "rook the rookie", "user": users["rook"]["id"]},
                    {"id": 4, "tag": "Vexa", "user": users["vex"]["id"]},
                    {"id": 5, "tag": "Guest Player", "user": None},
                ],
                    # Its one event, which the tournament's one event here follows (docs/design/tournaments.md
                    # 7.3): not started. Set "started": true here to start its bracket, as its TO would on
                    # start.gg.
                    "events": [{"id": 990011, "slug": "tournament/startgg-open/event/singles", "name": "Singles",
                                "entrants": [2, 3, 4, 5], "started": False}]},
                "startgg-setup": {"id": 990002, "name": "Start.gg Setup", "participants": []},
            }},
    }
    with open(FAKE_FILE, "w", encoding="utf-8", newline="\n") as f:
        json.dump(state, f, indent=1)

    # parry.gg, run by Marlo: read, then the answers and the match by hand.
    weekly = tournament(p, "marlo", "Parry Weekly 7", "parry", "https://parry.gg/parry-weekly-7")
    view = check(p, "marlo", weekly)
    if len(view["platform"]["people"]) != 9 or view["platform"]["alerts"]:
        die(f"Parry Weekly 7 did not read as seeded: {view['platform']}")
    answer(p, "ember", "p-ember", True)
    answer(p, "vex", "p-vex", False)
    api("PUT", f"/v1/tournaments/{weekly}/platform/match", p.token["marlo"], {"id": "p-pip", "player": p.code["pip"]})
    # parry.gg, run by me: hidden there, the bot not in it.
    setup = tournament(p, "me", "Parry Setup Night", "parry", "parry.gg/parry-setup-night")
    # start.gg, run by Marlo, who linked as an organizer; Ember linked as a player.
    link_startgg(p, "marlo", manage=True)
    link_startgg(p, "ember")
    opened = tournament(p, "marlo", "Start.gg Open", "startgg", "https://www.start.gg/tournament/startgg-open/details")
    view = check(p, "marlo", opened)
    if len(view["platform"]["people"]) != 5 or view["platform"]["alerts"]:
        die(f"Start.gg Open did not read as seeded: {view['platform']}")
    # start.gg, run by me, who has not linked.
    waiting = tournament(p, "me", "Start.gg Setup", "startgg", "start.gg/tournament/startgg-setup")

    accounts = [{"email": p.email["me"], "name": p.name["me"], "code": p.code["me"], "note": "plays every part"}]
    notes = {"marlo": "TO: runs Parry Weekly 7 and Start.gg Open", "ember": "linked on both",
             "vex": "said No to their parry.gg request", "quill": "a parry.gg request waits"}
    for key, name, _main, _country, _startgg in PEOPLE:
        accounts.append({"email": p.email[key], "name": name, "code": p.code[key], "note": notes.get(key, "")})
    if base.ACCOUNTS_FILE:
        kept = {"password": PASSWORD, "accounts": [], "tournaments": []}
        if os.path.exists(base.ACCOUNTS_FILE):
            with open(base.ACCOUNTS_FILE, encoding="utf-8") as f:
                kept = json.load(f)
        mine = {a["email"] for a in accounts}
        kept["accounts"] = [a for a in kept.get("accounts", []) if a["email"] not in mine
                            and not a["email"].startswith("c-")] + accounts
        with open(base.ACCOUNTS_FILE, "w", encoding="utf-8", newline="\n") as f:
            json.dump(kept, f, indent=2)
            f.write("\n")
    print(f"accounts (password {PASSWORD}):")
    for a in accounts:
        print(f"  {a['email']:<26} {a['name']:<8} {a['code']:<10} {a['note']}")
    print("tournaments:")
    for name, code in zip(NAMES, [weekly, setup, opened, waiting]):
        print(f"  {code}  {name}")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--remove", action="store_true")
    ap.add_argument("--me", default="")
    args = ap.parse_args()
    if args.remove:
        remove()
        print("seeded connections removed")
        return
    psql("""
UPDATE tournament_access SET testers_only = false, admins_create = false,
                             updated_at = now(), updated_by = 'seed-connections';
""")
    seed(args.me or base.ME_EMAIL)


if __name__ == "__main__":
    main()
