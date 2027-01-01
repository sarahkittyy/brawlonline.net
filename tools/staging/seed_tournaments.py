"""Seeds a staging server with accounts and tournaments in every state, so one person can play every
side of a tournament alone (docs/staging.md "Tournaments"; docs/design/tournaments.md decision 72).

    python tools/staging/staging.py --stage tournaments server seed-tournaments [--me you@staging.test]
    python tools/staging/staging.py --stage tournaments server seed-tournaments --remove

It makes 40 accounts (`t-<name>@staging.test`, password `staging-pass`; the list is printed and kept
in <stage>/tournament-accounts.json for the launcher's quick account switch) and one account that
plays every part: `me@staging.test` unless `--me` names an account that already exists. Then,
through the tournaments API as those accounts (so every state is one the server itself reached):

    me is the owner of     Kitty Weekly 12       registration: singles, and doubles with players
                                                 without a partner, two who ask me and one I ask
                           Start Me Up           check-in, 6 of 8 checked in: press Start
                           Auto Forfeit Mini     check-in, all in; 60 s clocks that forfeit: Start it
                                                 and nobody answers, so it plays itself out
                           Draft Bracket         a draft, link only
    me is an admin of      Catfight 3            featured, running, 16 players in several rounds: sets
                                                 called, one answered, held for the stream, a stopped
                                                 clock, an absent player, a reported game waiting, a
                                                 dispute, an objection, a DQ, finished sets with games
    me is a mod of         Doubles Night         running doubles: called, held, finished sets
    me is entered in       Midnight Brawl        running: my set is called (Play)
                           Sunday Doubles        check-in: my partner checked in, I have not
                           Check-in Cup          check-in open, not checked in yet
                           Vanilla Night         an Other Games event (vanilla Brawl, the disc alone, with
                                                 the event's own codes), running: my set is called, and
                                                 Play opens its room with my own game of that disc
    me is nothing in       Winter Arcadian       featured, registration, 20 entered
                           Ladder Finals         featured, complete, with placings
                           Rainy Day Bracket     cancelled
                           No TOs Left           its only TO is banned; players wrote to the staff

Clocks are long (the API's hour, staff decide; nothing counts a reported game by itself) except in
Auto Forfeit Mini. An hour after seeding, called players read as absent everywhere: run it again
for a fresh set (it replaces what it made; other accounts and tournaments are left alone).

What no API call reaches is written into the stored bracket after the server made it: a clock moved
back an hour (the absent player), a player's report of a game that was quit (no room played one), and
the stage and characters of finished games (a game staff enter has none; the set's room records them
when a real game is played).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import random
import secrets
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import uuid

PASSWORD = "staging-pass"
BASE = os.environ.get("STAGING_ACCOUNTS", "http://127.0.0.1:18180")
PSQL = json.loads(os.environ["STAGING_PSQL"]) if "STAGING_PSQL" in os.environ else None
ACCOUNTS_FILE = os.environ.get("STAGING_ACCOUNTS_FILE", "")
ME_EMAIL = "me@staging.test"

# (key, display name, main, country). Names from 2 to 15 characters, to see how rows cut them.
PEOPLE = [
    ("ash", "Ash", "fox", "us"), ("birch", "Birch", "marth", "se"), ("cedar", "Cedar", "peach", "ca"),
    ("admin", "site admin", "mewtwo", "se"),
    ("io", "Io", "falco", "jp"), ("vex", "Vex", "wolf", "us"), ("nyx", "Nyx", "lucario", "de"),
    ("pip", "Pip", "kirby", "gb"), ("juno", "Juno", "zelda", "fr"), ("wren", "Wren", "pit", "us"),
    ("rook", "Rook", "ike", "mx"), ("onyx", "Onyx", "ganondorf", "br"), ("quill", "Quill", "sheik", "nl"),
    ("ember", "Ember", "roy", "us"), ("sable", "Sable", "lucas", "au"), ("lumen", "Lumen", "ness", "us"),
    ("kestrel", "Kestrel", "captain_falcon", "ie"), ("marrow", "Marrow", "bowser", "us"),
    ("tundra", "Tundra", "ice_climbers", "no"), ("bramble", "Bramble", "ivysaur", "us"),
    ("zephyr", "Zephyr", "meta_knight", "es"), ("glitch", "Glitch", "mr_game_and_watch", "us"),
    ("harbor", "Harbor", "squirtle", "pt"), ("mirage", "Mirage", "zero_suit_samus", "it"),
    ("nimbus", "Nimbus", "pikachu", "kr"), ("pixel", "Pixel", "rob", "us"), ("quartz", "Quartz", "samus", "ch"),
    ("thistle", "Thistle", "toon_link", "gb"), ("vesper", "Vesper", "snake", "us"),
    ("solstice", "Solstice", "charizard", "fi"), ("halcyon", "Halcyon", "jigglypuff", "us"),
    ("riptide", "Riptide", "sonic", "cl"), ("moonotter", "Moonlit Otter", "olimar", "us"),
    ("darkpit", "xX_DarkPit_Xx", "pit", "us"), ("longname", "SuperLongNameGuy", "donkey_kong", "us"),
    ("yonder", "Yonder", "link", "nz"), ("fennel", "Fennel", "yoshi", "us"), ("umbra", "Umbra", "wario", "pl"),
    ("xylo", "Xylo", "diddy_kong", "us"), ("zinc", "Zinc", "luigi", "at"),
]
STAGES = [0x2A, 0x1F, 0x02, 0x2D, 0x09, 0x23, 0x0D]

# An Other Games event's game (docs/design/tournaments.md §19.2), as the launcher names one of a TO's games:
# NTSC-U Brawl's disc alone, no launcher and no SD card. Every staging profile has that disc (Brawl Online's own
# P+ is on it), so anyone seeded can host or join its sets. The disc's identity is launcher/src/dolphin/
# brawl_disc.ts BRAWL_NTSC_U_DISC; the build hash is build_hash.ts combineBuildHash of the disc alone.
BRAWL_DISC = "a56ffa9437ddf80f4e4fa9c9bfddc7094d216483"
BRAWL_ALONE = hashlib.sha256(f"brawl-mods-build-v4\ndisc:{BRAWL_DISC}\nlauncher:-\nsd:-\n".encode()).hexdigest()
# The event's codes run in the real game of whoever hosts a set, so these two do nothing: each is only the Gecko
# terminator line (it resets the code handler's base and pointer addresses and ends). They are there so the
# codes' path can be tried (the chip, mm's check of the names); a TO's own event takes its game's real codes.
VANILLA_BRAWL = {
    "build": {"hash": BRAWL_ALONE, "name": "Super Smash Bros. Brawl", "disc": BRAWL_DISC, "discLabel": "RSBE01",
              "sd": ""},
    "codes": [
        {"name": "Staging test code A (does nothing)", "kind": "gecko", "lines": ["E0000000 80008000"]},
        {"name": "Staging test code B (does nothing)", "kind": "gecko", "lines": ["E0000000 80008000"]},
    ],
}


def die(msg: str) -> None:
    raise SystemExit(f"seed-tournaments: {msg}")


def psql(sql: str) -> str:
    if not PSQL:
        die("run it through `staging.py --stage <name> server seed-tournaments`")
    with tempfile.NamedTemporaryFile("w", suffix=".sql", delete=False, encoding="utf-8", newline="\n") as f:
        f.write(sql)
        path = f.name
    try:
        out = subprocess.run([*PSQL, "-v", "ON_ERROR_STOP=1", "-q", "-A", "-t", "-w", "-f", path],
                             capture_output=True, text=True, timeout=120, encoding="utf-8")
    finally:
        os.unlink(path)
    if out.returncode != 0:
        die(f"psql failed:\n{out.stderr}")
    return out.stdout


def q(s: str) -> str:
    return "'" + s.replace("'", "''") + "'"


def api(method: str, path: str, token: str | None = None, body: dict | None = None, *, allow: tuple[int, ...] = ()):
    data = json.dumps(body if body is not None else {}).encode() if method in ("POST", "PUT") else None
    headers = {"Content-Type": "application/json", "User-Agent": "seed-tournaments"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(BASE + path, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            raw = resp.read()
            return json.loads(raw) if raw.strip() else None
    except urllib.error.HTTPError as e:
        text = e.read().decode(errors="replace")
        if e.code in allow:
            return None
        die(f"{method} {path}: {e.code} {text}")


class People:
    """The seeded accounts: uid and session token by key."""

    def __init__(self) -> None:
        self.uid: dict[str, str] = {}
        self.token: dict[str, str] = {}
        self.name: dict[str, str] = {}
        self.code: dict[str, str] = {}
        self.email: dict[str, str] = {}

    def keys(self, first: str, count: int) -> list[str]:
        """`count` players from `first` on, in PEOPLE's order (the TOs and the admin are never players)."""
        players = [p[0] for p in PEOPLE[4:]]
        at = players.index(first)
        return players[at:at + count]


def password_hash() -> str:
    """A hash of PASSWORD in the accounts server's own format: one account signed up through the API."""
    email = "t-template@staging.test"
    have = psql(f"SELECT pw_hash FROM users WHERE email = {q(email)};").strip()
    if have:
        return have
    api("POST", "/v1/auth/signup", body={"email": email, "password": PASSWORD, "displayName": "seed template"})
    return psql(f"SELECT pw_hash FROM users WHERE email = {q(email)};").strip()


def remove() -> None:
    """The seeded accounts and every tournament one of them made (their rows go with them). A
    tournament the account that plays every part made itself stays."""
    psql("""
BEGIN;
DELETE FROM tournaments WHERE created_by IN (SELECT uid FROM users WHERE email LIKE 't-%@staging.test');
DELETE FROM users WHERE email LIKE 't-%@staging.test' AND email <> 't-template@staging.test';
COMMIT;
""")


def make_accounts(me_email: str) -> People:
    people = People()
    pw = password_hash()
    lines = ["BEGIN;"]
    for i, (key, name, main, country) in enumerate(PEOPLE):
        uid, email = str(uuid.uuid4()), f"t-{key}@staging.test"
        code = f"{''.join(c for c in name.upper() if c.isalpha())[:4]}#{300 + i}"
        people.uid[key], people.name[key], people.code[key], people.email[key] = uid, name, code, email
        role = "admin" if key == "admin" else "user"
        lines.append(
            "INSERT INTO users (uid, email, email_verified_at, pw_hash, display_name, connect_code, role) VALUES "
            f"({q(uid)}, {q(email)}, now(), {q(pw)}, {q(name)}, {q(code)}, {q(role)});")
        lines.append(f"INSERT INTO profiles (uid, mains, country) VALUES ({q(uid)}, ARRAY[{q(main)}], {q(country)});")
        # A rating, so events seed by it: the list's order, best first.
        lines.append(f"INSERT INTO ratings (uid, rating, sets_played, wins, losses) VALUES "
                     f"({q(uid)}, {2100 - i * 22}, 20, 12, 8);")
    # The account that plays every part: the one named, or me@staging.test, made when it is not there.
    row = psql(f"SELECT uid, display_name, connect_code FROM users WHERE email = {q(me_email)};").strip()
    if row:
        uid, name, code = row.split("|")
        if not code:
            die(f"{me_email} has no connect code yet: set up online play in the launcher first")
    elif me_email == ME_EMAIL:
        uid, name, code = str(uuid.uuid4()), "sarah", "SARA#001"
        taken = psql(f"SELECT 1 FROM users WHERE connect_code = {q(code)};").strip()
        code = code if not taken else f"SARA#{random.randint(100, 999)}"
        lines.append(
            "INSERT INTO users (uid, email, email_verified_at, pw_hash, display_name, connect_code) VALUES "
            f"({q(uid)}, {q(me_email)}, now(), {q(pw)}, {q(name)}, {q(code)});")
        lines.append(f"INSERT INTO profiles (uid, mains, country) VALUES ({q(uid)}, ARRAY['peach'], 'se') "
                     "ON CONFLICT (uid) DO NOTHING;")
    else:
        die(f"no account {me_email}: sign it up in a staging launcher first, or leave --me out")
    people.uid["me"], people.name["me"], people.code["me"], people.email["me"] = uid, name, code, me_email
    # A session each, as a login makes one: the token's SHA-256 is what the server keeps.
    for key, uid in people.uid.items():
        token = secrets.token_urlsafe(32)
        people.token[key] = token
        digest = hashlib.sha256(token.encode()).hexdigest()
        lines.append("INSERT INTO sessions (token_hash, uid, expires_at, user_agent) VALUES "
                     f"(decode('{digest}', 'hex'), {q(uid)}, now() + interval '30 days', 'seed-tournaments');")
    lines.append("COMMIT;")
    psql("\n".join(lines) + "\n")
    return people


class Tour:
    """One seeded tournament, driven through the API as its people."""

    def __init__(self, people: People, owner: str, name: str, events: list[dict], **details) -> None:
        self.p = people
        self.owner = owner
        made = api("POST", "/v1/tournaments", people.token[owner], {"name": name, "events": events, **details})
        self.code = made["code"]
        self.name = name
        self.path = f"/v1/tournaments/{self.code}"

    def view(self, as_: str | None = None) -> dict:
        return api("GET", self.path, self.p.token[as_ or self.owner])

    def event(self, n: int = 1, as_: str | None = None) -> dict:
        return next(e for e in self.view(as_)["events"] if e["event"] == n)

    def publish(self) -> None:
        api("POST", f"{self.path}/state", self.p.token[self.owner], {"to": "open"})

    def staff(self, who: str, role: str, by: str | None = None) -> None:
        api("PUT", f"{self.path}/staff/{self.p.uid[who]}", self.p.token[by or self.owner], {"role": role})

    def hand_to(self, who: str) -> None:
        """The owner hands it over and leaves its staff: `who` runs it alone."""
        old = self.owner
        self.staff(who, "owner")
        self.owner = who
        api("DELETE", f"{self.path}/staff/{self.p.uid[old]}", self.p.token[who])

    def player(self, who: str, body: dict, n: int = 1, by: str | None = None) -> None:
        api("POST", f"{self.path}/events/{n}/players/{self.p.uid[who]}", self.p.token[by or who], body)

    def enter(self, players: list[str], n: int = 1) -> None:
        for who in players:
            self.player(who, {"do": "enter"}, n)

    def team(self, a: str, b: str, n: int = 1) -> None:
        self.player(a, {"do": "enter", "partner": self.p.uid[b]}, n)
        self.player(b, {"do": "enter", "partner": self.p.uid[a]}, n)

    def check_in(self, players: list[str], n: int = 1) -> None:
        for who in players:
            self.player(who, {"do": "check-in"}, n)

    def state(self, to: str, n: int = 1) -> None:
        api("POST", f"{self.path}/events/{n}/state", self.p.token[self.owner], {"to": to})

    def set(self, set_id: int, body: dict, as_: str | None = None, n: int = 1) -> None:
        api("POST", f"{self.path}/events/{n}/sets/{set_id}", self.p.token[as_ or self.owner], body)

    def report(self, set_id: int, slot: int, n: int = 1) -> None:
        """A player says they won a game that was quit. No room ever played one here, and the server
        takes no report of a game that was not played, so it is written into the stored bracket."""
        def change(run: dict) -> None:
            live = run["live"][str(set_id)]
            live["claims"][slot], live["claimed_at"] = slot, int(time.time())
        self.patch_run(change, n)

    def sets(self, n: int = 1) -> list[dict]:
        return self.event(n)["bracket"]["sets"]

    def ready(self, n: int = 1, side: str | None = None) -> list[dict]:
        """The called sets nobody has touched yet, by id."""
        return [s for s in self.sets(n) if s["status"] == "ready" and not s["held"]
                and (side is None or s["side"] == side)
                and s["live"]["score"] == [0, 0] and s["live"]["claims"] == [None, None]
                and not s["live"]["clockStopped"]
                and all(p["owed"] == "answer" for p in s["live"]["players"])]

    def who(self, set_: dict, slot: int, n: int = 1) -> str:
        """The key of a player on a side of a set."""
        entry = next(e for e in self.event(n)["entries"] if e["id"] == set_["entries"][slot])
        uid = entry["members"][0]["uid"]
        return next(k for k, v in self.p.uid.items() if v == uid)

    def play(self, set_: dict, winner: int, loser_games: int = 0, n: int = 1) -> None:
        """A set played to its end, game by game, the loser's games first."""
        need = set_["bestOf"] // 2 + 1
        games = [1 - winner] * loser_games + [winner] * need
        # (Shuffled a little so not every set reads L L W W W, the winner's last game last.)
        head = games[:-1]
        random.shuffle(head)
        games = head + [winner]
        score = [games.count(0), games.count(1)]
        self.set(set_["id"], {"do": "score", "score": score, "games": games}, n=n)

    def play_out(self, n: int = 1, keep: int = 0, rng: random.Random | None = None) -> None:
        """Plays called sets until at most `keep` are left untouched (0: to the end)."""
        rng = rng or random.Random(7)
        for _ in range(400):
            ready = self.ready(n)
            if len(ready) <= keep:
                return
            self.play(ready[0], rng.choice([0, 0, 1]), rng.choice([0, 0, 1]), n)

    def say(self, who: str, text: str, minutes_ago: int, thread: str | None = None,
            about: tuple[int, int] | None = None) -> None:
        """A chat line written into the table (the API allows 5 lines in 10 s an account)."""
        event, set_id = about if about else (None, None)
        psql("INSERT INTO tournament_messages (code, thread, from_uid, body, event, set_id, created_at) VALUES "
             f"({q(self.code)}, {q(self.p.uid[thread]) if thread else 'NULL'}, {q(self.p.uid[who])}, {q(text)}, "
             f"{event if event is not None else 'NULL'}, {set_id if set_id is not None else 'NULL'}, "
             f"now() - interval '{minutes_ago} minutes');")

    def pin_last(self, count: int) -> None:
        chat = api("GET", f"{self.path}/chat", self.p.token[self.owner])
        staff_lines = [m for m in chat["messages"] if m["from"]["role"]]
        for line in staff_lines[:count]:
            api("PUT", f"{self.path}/chat/{line['id']}", self.p.token[self.owner], {"pinned": True})

    def patch_run(self, change, n: int = 1) -> None:
        """Changes the stored bracket (what no API call reaches): read, changed and written at once,
        and checked, since the server looks at its clocks every few seconds."""
        for _ in range(5):
            raw = psql(f"SELECT run::text FROM tournament_events WHERE code = {q(self.code)} AND event = {n};")
            run = json.loads(raw)
            change(run)
            text = json.dumps(run)
            psql(f"UPDATE tournament_events SET run = {q(text)}::jsonb WHERE code = {q(self.code)} AND event = {n};")
            time.sleep(0.3)
            again = psql(f"SELECT run::text FROM tournament_events WHERE code = {q(self.code)} AND event = {n};")
            after = json.loads(again)
            check = json.loads(text)
            if after.get("games") == check.get("games") and after.get("live") == check.get("live"):
                return
        die(f"could not write {self.name}'s bracket")

    def dress_games(self, n: int = 1, seed: int = 3) -> None:
        """Finished games as a room records them: a stage and each side's characters."""
        rng = random.Random(seed)
        main_id = {"mario": 0, "donkey_kong": 1, "link": 2, "samus": 3, "zero_suit_samus": 4, "yoshi": 5,
                   "kirby": 6, "fox": 7, "pikachu": 8, "luigi": 9, "captain_falcon": 10, "ness": 11}
        event = self.event(n)
        by_entry = {e["id"]: e for e in event["entries"]}
        sets = {s["id"]: s for s in event["bracket"]["sets"]}

        def change(run: dict) -> None:
            for set_id, games in run.get("games", {}).items():
                set_ = sets.get(int(set_id))
                if not set_:
                    continue
                chars = []
                for entry_id in set_["entries"]:
                    members = by_entry[entry_id]["members"] if entry_id in by_entry else []
                    chars.append([main_id.get(m.get("main", ""), rng.randrange(0, 12)) for m in members])
                for game in games:
                    game["stage"] = rng.choice(STAGES)
                    game["characters"] = chars
                    game["by"] = "room"
        self.patch_run(change, n)


def settings(**over) -> dict:
    """An event's settings with staging's long clocks: an hour for each thing owed, staff decide, a
    reported game waits for its answer, an hour to object."""
    base = {"absenceSeconds": 3600, "absenceForfeits": False, "confirmSeconds": 0, "objectSeconds": 3600}
    return {**base, **over}


def seed(me_email: str) -> None:
    remove()
    p = make_accounts(me_email)
    players = [x[0] for x in PEOPLE[4:]]
    rng = random.Random(11)
    made: list[tuple[str, str, str]] = []  # (what me is, name, code)

    def note(role: str, t: Tour) -> Tour:
        made.append((role, t.name, t.code))
        print(f"  {t.code}  {t.name}")
        return t

    print("tournaments:")

    # ---- me runs these (made by a seeded account and handed over: an account makes 5 an hour) ----
    weekly = note("owner", Tour(p, "cedar", "Kitty Weekly 12", [
        {"settings": settings()},
        {"settings": settings(players=2, cap=16)},
    ], description="Singles then doubles. Bring a controller.\nSets are best of 3, best of 5 from top 8.",
        startsAt=time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() + 2 * 86400))))
    weekly.publish()
    weekly.hand_to("me")
    weekly.enter(p.keys("io", 11))
    weekly.player("me", {"do": "enter"}, 1)
    weekly.team("io", "vex", 2)
    weekly.team("nyx", "pip", 2)
    weekly.team("juno", "wren", 2)
    weekly.enter(["rook", "onyx", "quill", "moonotter"], 2)
    # Partner requests to and from me: I ask Ember; Sable and Lumen ask me.
    weekly.player("me", {"do": "enter", "partner": p.uid["ember"]}, 2)
    weekly.player("sable", {"do": "enter", "partner": p.uid["me"]}, 2)
    weekly.player("lumen", {"do": "enter", "partner": p.uid["me"]}, 2)
    for i, (who, text) in enumerate([
        ("io", "is doubles after singles or at the same time?"), ("me", "after. singles first"),
        ("vex", "anyone need a doubles partner"), ("rook", "me"), ("moonotter", "what ruleset is it"),
    ]):
        weekly.say(who, text, 50 - i * 4)
    weekly.say("me", "Check-in opens 30 minutes before the start.", 55)
    weekly.pin_last(1)

    start_me = note("owner", Tour(p, "birch", "Start Me Up", [{"settings": settings(cap=8)}]))
    start_me.publish()
    start_me.hand_to("me")
    eight = p.keys("kestrel", 8)
    start_me.enter(eight)
    start_me.state("check-in")
    start_me.check_in(eight[:6])

    auto = note("owner", Tour(p, "birch", "Auto Forfeit Mini", [
        {"settings": settings(cap=4, absenceSeconds=60, absenceForfeits=True, confirmSeconds=60, objectSeconds=120,
                              format={"type": "single-elimination", "thirdPlace": True})}]))
    auto.publish()
    auto.hand_to("me")
    four = p.keys("pixel", 4)
    auto.enter(four)
    auto.state("check-in")
    auto.check_in(four)

    draft = note("owner", Tour(p, "cedar", "Draft Bracket", [{"settings": settings()}], listed=False,
                               description="Not published yet."))
    draft.hand_to("me")

    # ---- me is an admin: one running with every state a set can be in ----
    cat = note("admin", Tour(p, "ash", "Catfight 3", [{"settings": settings(cap=32)}],
                             description="Double elimination. Top 8 is held for the stream."))
    cat.publish()
    cat.staff("me", "admin")
    cat.staff("birch", "mod")
    sixteen = players[:16]
    cat.enter(sixteen)
    cat.state("check-in")
    cat.check_in(sixteen)
    cat.state("running")
    api("PUT", f"/v1/admin/tournaments/{cat.code}/featured", p.token["admin"], {"featured": True})
    # Winners round 1: six of its eight sets played, one answered by a player, one held for the stream.
    first = cat.ready(side="winners")
    for set_ in first[:6]:
        cat.play(set_, rng.choice([0, 0, 0, 1]), rng.choice([0, 1]))
    cat.set(first[6]["id"], {"do": "answer"}, as_=cat.who(first[6], 0))
    cat.set(first[7]["id"], {"do": "hold"})
    # Winners round 2 (three sets have their players): one played, with its loser objecting; one 1-0
    # with its clocks stopped; one where each player says they won the game that was quit.
    second = cat.ready(side="winners")
    second = [s for s in second if s["id"] not in (first[6]["id"], first[7]["id"])]
    cat.play(second[0], 0, 1)
    cat.set(second[0]["id"], {"do": "object"}, as_=cat.who(second[0], 1))
    cat.set(second[1]["id"], {"do": "score", "score": [1, 0], "games": [0]})
    cat.set(second[1]["id"], {"do": "stop-clock"})
    cat.report(second[2]["id"], 0)
    cat.set(second[2]["id"], {"do": "game", "winner": 1}, as_=cat.who(second[2], 1))
    # The losers' first round: a DQ (that set is the other player's by forfeit), a player whose clock
    # ran out, a reported game that waits for its answer, and one untouched.
    losers = cat.ready(side="losers")
    if len(losers) >= 3:
        cat.player(cat.who(losers[0], 1), {"do": "disqualify"}, by="ash")
        absent_set, absent_slot = losers[1]["id"], 0
        cat.set(losers[1]["id"], {"do": "answer"}, as_=cat.who(losers[1], 1))

        def gone(run: dict) -> None:
            seat = run["live"][str(absent_set)]["seats"][absent_slot]
            seat["since"] = seat["since"] - 3700
        cat.patch_run(gone)
        cat.set(losers[2]["id"], {"do": "score", "score": [0, 1], "games": [1]})
        cat.report(losers[2]["id"], 0)
    cat.dress_games()
    chat = [
        ("ash", "Welcome to Catfight 3. Check your set in the bracket and press Play when you are called.", 95),
        ("ash", "Top 8 is on stream: wait for the release before you start.", 94),
        ("io", "good luck everyone", 90), ("vex", "who is on stream first", 88), ("birch", "winners semis", 87),
        ("nyx", "my opponent isnt answering", 60), ("ash", "give them a few minutes, the clock is long today", 59),
        ("pip", "ggs juno", 41), ("juno", "ggs", 40), ("wren", "is the stream delayed", 33),
        ("birch", "about 20 seconds", 32), ("rook", "we quit game 2 by accident, reported it", 21),
        ("onyx", "i say i won that one", 20), ("ash", "looking at it", 19), ("quill", "bracket is moving fast", 9),
        ("me", "nice sets so far", 5),
    ]
    for who, text, ago in chat:
        cat.say(who, text, ago)
    cat.pin_last(2)
    cat.say("nyx", "my opponent has not shown up for 10 minutes, can you check", 58, thread="nyx")
    cat.say("ash", "on it, i called the set again", 57, thread="nyx")
    cat.say("rook", "we both pressed quit in game 2 with me at 2 stocks", 20, thread="rook")
    cat.say("onyx", "i was winning game 2 when it got quit", 19, thread="onyx")
    cat.say("wren", "can i play on wifi", 30, thread="wren")

    # ---- me is a mod: a doubles event being played ----
    dn = note("mod", Tour(p, "birch", "Doubles Night", [{"settings": settings(players=2, cap=16)}]))
    dn.publish()
    dn.staff("me", "mod")
    pairs = [(players[i], players[i + 1]) for i in range(0, 16, 2)]
    for a, b in pairs:
        dn.team(a, b)
    dn.enter(["thistle"])  # alone: dropped at the start
    dn.state("check-in")
    dn.check_in([x for pair in pairs for x in pair])
    dn.state("running")
    ready = dn.ready()
    dn.play(ready[0], 0, 1)
    dn.play(ready[1], 1, 0)
    dn.set(ready[2]["id"], {"do": "hold"})
    dn.dress_games(seed=5)
    dn.say("birch", "Teams: both of you check in. Either of you presses Play.", 40)
    dn.pin_last(1)

    # ---- me is entered ----
    mid = note("entrant", Tour(p, "ash", "Midnight Brawl", [{"settings": settings(cap=8)}]))
    mid.publish()
    seven = p.keys("ember", 7)
    mid.enter(seven)
    mid.player("me", {"do": "enter"})
    mid.state("check-in")
    mid.check_in(seven)
    mid.player("me", {"do": "check-in"})
    mid.state("running")
    mine = mid.event(1, "me")["you"]["set"]
    others = [s for s in mid.ready() if not mine or s["id"] != mine["id"]]
    if others:
        mid.play(others[0], 0, 1)
    mid.dress_games(seed=9)
    mid.say("ash", "Small one tonight. Sets are called as soon as both players are free.", 12)
    mid.pin_last(1)
    mid.say("me", "is lagless wifi ok for this", 9, thread="me")
    mid.say("ash", "yes, as long as your opponent agrees", 8, thread="me")

    sun = note("entrant", Tour(p, "birch", "Sunday Doubles", [{"settings": settings(players=2, cap=16)}]))
    sun.publish()
    sun.team("me", "juno")
    sun.team("io", "pip")
    sun.team("vex", "nyx")
    sun.team("wren", "rook")
    sun.enter(["onyx", "quill", "zinc"])
    sun.state("check-in")
    sun.check_in(["juno", "io", "pip", "vex"])

    cup = note("entrant", Tour(p, "ash", "Check-in Cup", [{"settings": settings()}]))
    cup.publish()
    nine = p.keys("glitch", 9)
    cup.enter(nine)
    cup.player("me", {"do": "enter"})
    cup.state("check-in")
    cup.check_in(nine[:5])

    # An Other Games event: no ruleset, sets played in Other Games rooms their players open, followed by who is
    # in the room, the score reported by a player. (Made by Cedar and handed to Ash: an account makes 5 an hour.)
    vanilla = note("entrant", Tour(p, "cedar", "Vanilla Night", [
        {"name": "Vanilla Brawl", "settings": settings(cap=8, game=VANILLA_BRAWL,
                                                       format={"type": "single-elimination", "thirdPlace": False})}],
        description="Vanilla Brawl on the disc alone. The event's codes run in every set's room."))
    vanilla.publish()
    vanilla.hand_to("ash")
    vanilla.staff("birch", "mod")
    three = ["ember", "sable", "lumen"]
    vanilla.enter(three)
    vanilla.player("me", {"do": "enter"})
    vanilla.state("check-in")
    vanilla.check_in(three)
    vanilla.player("me", {"do": "check-in"})
    vanilla.state("running")
    vanilla.say("ash", "Press Play on your set: the first of you opens the room, the other joins it.", 6)
    vanilla.pin_last(1)

    # ---- me is nothing in these ----
    winter = note("nobody", Tour(p, "birch", "Winter Arcadian", [{"settings": settings(cap=64)}],
                                 description="Unrated players only.",
                                 startsAt=time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() + 6 * 86400))))
    winter.publish()
    winter.enter(players[10:30])
    api("PUT", f"/v1/admin/tournaments/{winter.code}/featured", p.token["admin"], {"featured": True})

    ladder = note("nobody", Tour(p, "ash", "Ladder Finals", [{"settings": settings(cap=8)}]))
    ladder.publish()
    ladder.enter(players[:8])
    ladder.state("running")
    ladder.play_out(rng=random.Random(21))
    ladder.dress_games(seed=13)
    api("PUT", f"/v1/admin/tournaments/{ladder.code}/featured", p.token["admin"], {"featured": True})

    rainy = note("nobody", Tour(p, "ash", "Rainy Day Bracket", [{"settings": settings()}]))
    rainy.publish()
    rainy.enter(players[3:9])
    api("POST", f"{rainy.path}/state", p.token["ash"], {"to": "cancelled"})

    orphan = note("nobody", Tour(p, "cedar", "No TOs Left", [{"settings": settings()}]))
    orphan.publish()
    orphan.enter(players[20:26])
    orphan.say("zephyr", "when does this start", 70, thread="zephyr")
    orphan.say("harbor", "is anyone running this", 15, thread="harbor")
    psql(f"UPDATE users SET banned_until = now() + interval '30 days', ban_reason = 'seeded' "
         f"WHERE uid = {q(p.uid['cedar'])};")

    accounts = [{"email": p.email["me"], "name": p.name["me"], "code": p.code["me"], "note": "plays every part"}]
    notes = {"ash": "TO: owns Catfight 3, Midnight Brawl, Vanilla Night", "birch": "TO: owns Doubles Night, Sunday Doubles",
             "cedar": "banned TO of No TOs Left", "admin": "admin account (Featured, every staff thread)"}
    for key, name, _main, _country in PEOPLE:
        accounts.append({"email": p.email[key], "name": name, "code": p.code[key], "note": notes.get(key, "")})
    if ACCOUNTS_FILE:
        with open(ACCOUNTS_FILE, "w", encoding="utf-8", newline="\n") as f:
            json.dump({"password": PASSWORD, "accounts": accounts, "tournaments": [
                {"me": role, "name": name, "code": code} for role, name, code in made]}, f, indent=2)
            f.write("\n")
    print(f"\naccounts (password {PASSWORD}):")
    for a in accounts[:5]:
        print(f"  {a['email']:<28} {a['name']:<12} {a['code']:<10} {a['note']}")
    print(f"  ... and {len(accounts) - 5} players, t-<name>@staging.test" +
          (f" (all in {ACCOUNTS_FILE})" if ACCOUNTS_FILE else ""))
    # My set in Midnight Brawl: who to log in as on a second launcher to play it.
    you = mid.event(1, "me")["you"]
    if you and you.get("set"):
        set_ = next(s for s in mid.sets() if s["id"] == you["set"]["id"])
        other = mid.who(set_, 1 - you["set"]["slot"])
        print(f"\nMidnight Brawl: {p.name['me']} is called against {p.name[other]} ({p.email[other]}).")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--remove", action="store_true")
    ap.add_argument("--me", default="")
    args = ap.parse_args()
    if args.remove:
        remove()
        if ACCOUNTS_FILE and os.path.exists(ACCOUNTS_FILE):
            os.unlink(ACCOUNTS_FILE)
        print("seeded tournaments and accounts removed")
        return
    # Tournaments for everyone and created by anyone (its players create theirs): migration 0042
    # starts them hidden and admin-made, as on prod (docs/design/tournaments.md 12.1). Try that
    # here with `staging.py --stage tournaments server admin tournament who-sees testers`.
    psql("""
DO $$ BEGIN
  IF to_regclass('tournament_access') IS NOT NULL THEN
    UPDATE tournament_access SET testers_only = false, admins_create = false,
                                 updated_at = now(), updated_by = 'seed-tournaments';
  END IF;
END $$;
""")
    seed(args.me or ME_EMAIL)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
