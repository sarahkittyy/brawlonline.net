"""Staging only: a stand-in for start.gg and parry.gg, as far as a linked tournament goes
(docs/design/tournaments.md section 21, docs/staging.md "Connections"), so the launcher's and the
website's connection flows can be played alone, with nobody's real account.

    python tools/staging/fake_platforms.py --port 18390 --state <stage>/fake-platforms.json

`staging.py server up` starts it and points the staging accounts server at it (PARRY_URL,
PARRY_API_KEY, STARTGG_*). What it answers comes from the state file, read again on every request
and written by `server seed-connections` (tools/staging/seed_connections.py); edit the file by hand
to play a platform's side (someone signs up, the bot is made a manager, ...):

    {"parry":   {"tournaments": {"<name in its address>": {
                    "id": "...", "name": "...", "hidden": false,
                    "bot": 0 | 1 admin | 2 manager | 3 reporter,
                    "questions": [{"id": "q1", "label": "...", "type": "FORM_FIELD_TYPE_TEXT"}],
                    "signups": [{"user": "p-amy", "tag": "Amy", "anonymous": false, "typed": "AMY#123"}]}}},
     "startgg": {"auto": "<user key>" | null,
                 "users": {"<key>": {"id": 4242, "slug": "user/a1b2c3", "tag": "Amy"}},
                 "tournaments": {"<name in its address>": {
                    "id": 1, "name": "...", "participants": [{"id": 1, "tag": "Amy", "user": 4242 | null}],
                    "events": [{"id": 5001, "slug": "tournament/<name>/event/singles", "name": "Singles",
                                "entrants": [<participant id>, ...], "started": false}]}}}}

A start.gg event's bracket (docs/design/tournaments.md section 7.3) is a single elimination of its entrants
in the order listed (their seeds), made when `"started": true` is set by hand, as a TO starts a bracket on
start.gg; from then on the stand-in takes the writes a linked event makes (markSetCalled,
markSetInProgress, reportBracketSet, updateBracketSet, resetSet) and keeps the bracket in the file
(`"sets"`), each result moving its winner on. Edit a set's result there to play start.gg's staff.
generateRegistrationToken + registerForTournament (Enter from the launcher) adds the user's participant
and entrant. A bracket of other shapes, and parry.gg's brackets, are not stood in for: try those against
the real test tournaments (`server platforms real`).

parry.gg: the JSON form's `GetTournament` and `GetTournamentAttendees`, and over binary gRPC-web the
three calls of its own site the server uses (`GetTournamentPermission`,
`GetTournamentRegistrations`, `CreateTournamentFormField`, which adds the question to the file).
start.gg: its consent page (a list of the file's users to be: one click; or none at all when
`auto` names one), the token trade, and the two queries the server makes (`currentUser`,
`tournament { participants }`). A start.gg token here is `at-<user key>`.
"""

from __future__ import annotations

import argparse
import html
import json
import struct
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlencode, urlparse

STATE: Path
LOCK = threading.Lock()


def load() -> dict:
    try:
        return json.loads(STATE.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}


def save(state: dict) -> None:
    STATE.write_text(json.dumps(state, indent=1), encoding="utf-8", newline="\n")


# ---------------------------------------------------------------------------- protobuf


def varint(n: int) -> bytes:
    out = b""
    while True:
        byte = n & 0x7F
        n >>= 7
        out += bytes([byte | (0x80 if n else 0)])
        if not n:
            return out


def field(num: int, value: bytes | str) -> bytes:
    raw = value.encode() if isinstance(value, str) else value
    return varint(num << 3 | 2) + varint(len(raw)) + raw


def number(num: int, value: int) -> bytes:
    return varint(num << 3) + varint(value)


def first_string(message: bytes, num: int) -> str:
    """The string in field `num` of a message."""
    return first_bytes(message, num).decode("utf-8", "replace")


def first_bytes(message: bytes, num: int) -> bytes:
    """The bytes of field `num` of a message (a string, or a message of its own)."""
    i = 0
    while i < len(message):
        key = 0
        shift = 0
        while True:
            byte = message[i]
            i += 1
            key |= (byte & 0x7F) << shift
            shift += 7
            if not byte & 0x80:
                break
        if key & 7 == 0:
            while message[i] & 0x80:
                i += 1
            i += 1
        elif key & 7 == 2:
            length = 0
            shift = 0
            while True:
                byte = message[i]
                i += 1
                length |= (byte & 0x7F) << shift
                shift += 7
                if not byte & 0x80:
                    break
            raw = message[i:i + length]
            i += length
            if key >> 3 == num:
                return raw
        elif key & 7 == 1:
            i += 8
        elif key & 7 == 5:
            i += 4
        else:
            break
    return b""


def grpc_message(raw: bytes) -> bytes:
    return raw[5:5 + struct.unpack(">I", raw[1:5])[0]] if len(raw) >= 5 else b""


# ---------------------------------------------------------------------------- the server


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, fmt: str, *args) -> None:  # noqa: A003 - the base class's name
        sys.stderr.write("%s %s\n" % (self.address_string(), fmt % args))

    def answer(self, status: int, body: bytes, kind: str, extra: dict[str, str] | None = None) -> None:
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        for name, value in (extra or {}).items():
            self.send_header(name, value)
        self.end_headers()
        self.wfile.write(body)

    def json(self, status: int, value: dict) -> None:
        self.answer(status, json.dumps(value).encode(), "application/json")

    def grpc_ok(self, message: bytes) -> None:
        trailers = b"grpc-status:0\r\n"
        body = b"\x00" + struct.pack(">I", len(message)) + message + b"\x80" + struct.pack(">I", len(trailers)) + trailers
        self.answer(200, body, "application/grpc-web+proto")

    def grpc_refused(self, status: int, message: str) -> None:
        self.answer(200, b"", "application/grpc-web+proto",
                    {"grpc-status": str(status), "grpc-message": message.replace(" ", "%20")})

    # ------------------------------------------------------------------------ start.gg's pages

    def do_GET(self) -> None:  # noqa: N802 - the base class's name
        url = urlparse(self.path)
        query = {k: v[0] for k, v in parse_qs(url.query).items()}
        state = load().get("startgg", {})
        users = state.get("users", {})
        if url.path == "/oauth/authorize":
            back = query.get("redirect_uri", "")
            carried = query.get("state", "")
            auto = state.get("auto")
            if auto in users:
                self.redirect(f"{back}?{urlencode({'code': auto, 'state': carried})}")
                return
            rows = "".join(
                f'<li><a href="/oauth/pick?{html.escape(urlencode({"user": key, "redirect_uri": back, "state": carried}))}">'
                f'{html.escape(user.get("tag", key))}</a> <small>start.gg/{html.escape(user.get("slug", ""))}</small></li>'
                for key, user in users.items())
            page = ("<!doctype html><meta charset=utf-8><title>start.gg (staging stand-in)</title>"
                    "<body style='font:16px system-ui;max-width:520px;margin:60px auto;line-height:1.8'>"
                    "<h1>start.gg <small>(staging stand-in)</small></h1>"
                    f"<p>Brawl Online asks for: <code>{html.escape(query.get('scope', ''))}</code></p>"
                    f"<p>Authorize as:</p><ul>{rows}</ul>"
                    f'<p><a href="{html.escape(back)}?error=access_denied&state={html.escape(carried)}">Deny</a></p>')
            self.answer(200, page.encode(), "text/html; charset=utf-8")
        elif url.path == "/oauth/pick" and query.get("user") in users:
            self.redirect(f"{query.get('redirect_uri', '')}?{urlencode({'code': query['user'], 'state': query.get('state', '')})}")
        else:
            self.answer(404, b"not here", "text/plain")

    def redirect(self, to: str) -> None:
        self.send_response(302)
        self.send_header("Location", to)
        self.send_header("Content-Length", "0")
        self.end_headers()

    # ------------------------------------------------------------------------ the APIs

    def do_POST(self) -> None:  # noqa: N802 - the base class's name
        raw = self.rfile.read(int(self.headers.get("Content-Length", "0") or 0))
        path = urlparse(self.path).path
        with LOCK:
            if path.startswith("/parrygg.services."):
                self.parry(path.rsplit("/", 1)[-1], raw)
            elif path in ("/oauth/access_token", "/oauth/refresh"):
                self.startgg_token(json.loads(raw or b"{}"))
            elif path == "/gql/alpha":
                self.startgg_gql(json.loads(raw or b"{}"))
            else:
                self.answer(404, b"not here", "text/plain")

    def startgg_token(self, body: dict) -> None:
        users = load().get("startgg", {}).get("users", {})
        key = body.get("code") or str(body.get("refresh_token", "")).removeprefix("rt-")
        if key not in users:
            self.json(400, {"error": "invalid_grant"})
            return
        self.json(200, {"access_token": f"at-{key}", "token_type": "Bearer", "expires_in": 604800,
                        "refresh_token": f"rt-{key}"})

    def startgg_gql(self, body: dict) -> None:
        whole = load()
        state = whole.get("startgg", {})
        users = state.get("users", {})
        key = self.headers.get("Authorization", "").removeprefix("Bearer at-")
        if key not in users:
            self.json(400, {"success": False, "message": "Invalid authentication token"})
            return
        query = body.get("query", "")
        if "currentUser" in query:
            user = users[key]
            self.json(200, {"data": {"currentUser": {"id": user["id"], "slug": user.get("slug", ""),
                                                      "player": {"gamerTag": user.get("tag", key)}}}})
            return
        variables = body.get("variables", {}) or {}
        if query.lstrip().startswith("mutation"):
            data, error = startgg_mutation(whole, users, query, variables)
            if error:
                self.json(200, {"data": None, "errors": [{"message": error}]})
            else:
                save(whole)
                self.json(200, {"data": data})
            return
        event_query = startgg_event_query(state, query, variables)
        if event_query is not None:
            # (Reading a started event makes its bracket.)
            save(whole)
            self.json(200, {"data": event_query})
            return
        slug = str(variables.get("slug", "")).removeprefix("tournament/")
        found = state.get("tournaments", {}).get(slug)
        if not found:
            self.json(200, {"data": {"tournament": None}})
            return
        if "events {" in query:
            events = [{"id": e["id"], "slug": e["slug"], "name": e.get("name", ""), "state": "ACTIVE",
                       "videogame": {"id": 33602}} for e in found.get("events", [])]
            self.json(200, {"data": {"tournament": {"events": events}}})
            return
        nodes = [{"id": p["id"], "gamerTag": p.get("tag", ""), "user": {"id": p["user"]} if p.get("user") else None}
                 for p in found.get("participants", [])]
        self.json(200, {"data": {"tournament": {"id": found["id"], "name": found.get("name", slug),
                                                 "participants": {"pageInfo": {"totalPages": 1}, "nodes": nodes}}}})

    def parry(self, method: str, raw: bytes) -> None:
        state = load()
        tournaments = state.setdefault("parry", {}).setdefault("tournaments", {})
        keyed = bool(self.headers.get("X-API-KEY"))
        as_json = self.headers.get("Content-Type", "").startswith("application/json")
        by_id = {t["id"]: (slug, t) for slug, t in tournaments.items()}

        def sees(t: dict) -> bool:
            return not t.get("hidden") or (keyed and t.get("bot", 0) != 0)

        if as_json:
            asked = json.loads(raw or b"{}")
            if method == "GetTournament":
                found = tournaments.get(asked.get("tournamentSlug", "")) or by_id.get(asked.get("id", ""), (None, None))[1]
                if not found or not sees(found):
                    self.json(404, {"code": 5})
                    return
                fields = [{"id": q["id"], "label": q["label"], "fieldType": q.get("type", "FORM_FIELD_TYPE_TEXT"),
                           "required": True, "enabled": True} for q in found.get("questions", [])]
                self.json(200, {"tournament": {"id": found["id"], "name": found.get("name", ""),
                                               "registrationFormFields": fields}})
            elif method == "GetTournamentAttendees":
                found = by_id.get(asked.get("tournamentId", ""), (None, None))[1]
                if not found or not sees(found):
                    self.json(404, {"code": 5})
                    return
                self.json(200, {"attendees": [
                    {"user": {"id": s["user"], "gamerTag": s.get("tag", ""), "isAnonymous": bool(s.get("anonymous"))}}
                    for s in found.get("signups", [])]})
            else:
                # The JSON form has only the published calls.
                self.answer(404, b"<html><body><h1>Resource not found</h1></body></html>", "text/html")
            return

        message = grpc_message(raw)
        if method == "GetTournamentPermission":
            if not keyed:
                self.grpc_refused(3, "No user identity provided.")
                return
            found = by_id.get(first_string(message, 1), (None, None))[1]
            level = found.get("bot", 0) if found else 0
            self.grpc_ok(number(1, level) if level else b"")
        elif method == "GetTournamentRegistrations":
            found = by_id.get(first_string(message, 1), (None, None))[1]
            if not found or not keyed or found.get("bot", 0) not in (1, 2):
                self.grpc_refused(7, "User lacks required permission is_manager on tournament")
                return
            out = b""
            for sign_up in found.get("signups", []):
                user = field(1, sign_up["user"]) + field(2, sign_up.get("tag", ""))
                if sign_up.get("anonymous"):
                    user += number(13, 1)
                registration = field(1, found["id"]) + field(5, user)
                if sign_up.get("typed") is not None:
                    for question in found.get("questions", []):
                        if "code" in question["label"].lower() and question.get("type", "").endswith("TEXT"):
                            value = field(3, str(sign_up["typed"]))
                            registration += field(8, field(1, question["id"]) + field(2, question["label"]) + field(4, value))
                out += field(1, registration)
            self.grpc_ok(out)
        elif method == "CreateTournamentFormField":
            # The request: tournament_identifier 1 {id 1}, form_field 2 {label 1, ...}.
            _slug, tournament = by_id.get(first_string(first_bytes(message, 1), 1), (None, None))
            if tournament is None or not keyed or tournament.get("bot", 0) not in (1, 2):
                self.grpc_refused(7, "User lacks required permission is_manager on tournament")
                return
            label = first_string(first_bytes(message, 2), 1) or "Brawl Online connect code (CODE#123)"
            made = {"id": f"q{len(tournament.get('questions', [])) + 1}", "label": label, "type": "FORM_FIELD_TYPE_TEXT"}
            tournament.setdefault("questions", []).append(made)
            save(state)
            self.grpc_ok(field(1, field(1, made["id"]) + field(2, made["label"])))
        else:
            self.grpc_refused(12, "unimplemented")


# ---------------------------------------------------------------------------- start.gg's events


def startgg_events(state: dict):
    """Every event of every tournament: (tournament, event)."""
    for tournament in state.get("tournaments", {}).values():
        for event in tournament.get("events", []):
            yield tournament, event


def entrant_id(participant: int) -> int:
    return 70000 + int(participant)


def seed_order(size: int) -> list[int]:
    """The seeds of a bracket of `size` in the order of its first round: 1 meets the last, and so on."""
    order = [1]
    while len(order) < size:
        n = len(order) * 2
        order = [x for seed in order for x in (seed, n + 1 - seed)]
    return order


def make_bracket(event: dict) -> None:
    """The event's single elimination, its byes played through (start.gg moves a seed past a bye)."""
    seeds = list(event.get("entrants", []))
    size = 1
    while size < max(len(seeds), 2):
        size *= 2
    rounds = size.bit_length() - 1
    sets, previous, number = [], [], event["id"] * 100
    order = seed_order(size)
    for r in range(1, rounds + 1):
        count = size >> r
        current = []
        for i in range(count):
            number += 1
            if r == 1:
                slots = []
                for seed in (order[2 * i], order[2 * i + 1]):
                    if seed <= len(seeds):
                        slots.append({"type": "seed", "prereq": f"s{event['id']}-{seed}", "seed": seed,
                                      "entrant": entrant_id(seeds[seed - 1])})
                    else:
                        slots.append({"type": "bye", "prereq": None, "entrant": None})
            else:
                slots = [{"type": "set", "prereq": str(previous[2 * i]), "place": 1, "entrant": None},
                         {"type": "set", "prereq": str(previous[2 * i + 1]), "place": 1, "entrant": None}]
            loser = (size >> r) + 1
            sets.append({"id": number, "round": r, "slots": slots, "winner": None, "scores": [None, None],
                         "dq": False, "state": 1, "wPlacement": 1 if r == rounds else None, "lPlacement": loser,
                         "games": []})
            current.append(number)
        previous = current
    event["sets"] = sets
    move_on(event)


def move_on(event: dict) -> None:
    """Fills each set's slots from the results before it; a set with one player and a bye is that player's."""
    sets = {str(x["id"]): x for x in event.get("sets", [])}
    for _ in range(len(sets) + 1):
        for x in sets.values():
            for slot in x["slots"]:
                if slot["type"] == "set":
                    before = sets[slot["prereq"]]
                    slot["entrant"] = before["winner"]
            players = [slot["entrant"] for slot in x["slots"]]
            byes = [slot["type"] == "bye" for slot in x["slots"]]
            if any(byes) and x["winner"] is None and any(players):
                x["winner"] = next(p for p in players if p)
                x["state"] = 3


def take_back(event: dict, set_id: str) -> None:
    """A result taken back, with the results of the sets its players went on to."""
    sets = {str(x["id"]): x for x in event.get("sets", [])}
    x = sets[set_id]
    x.update({"winner": None, "scores": [None, None], "dq": False, "state": 1, "games": []})
    for later in sets.values():
        if any(slot["type"] == "set" and slot["prereq"] == set_id for slot in later["slots"]):
            if later["winner"] is not None or any(slot["entrant"] for slot in later["slots"]):
                for slot in later["slots"]:
                    if slot["type"] == "set" and slot["prereq"] == set_id:
                        slot["entrant"] = None
                if later["winner"] is not None:
                    take_back(event, str(later["id"]))
    move_on(event)


def startgg_event_query(state: dict, query: str, v: dict):
    """The queries a linked event makes, or None for another query."""
    found = None
    if "event(slug" in query:
        found = next(((t, e) for t, e in startgg_events(state) if e["slug"] == v.get("slug")), None)
        if not found:
            return {"event": None}
        tournament, event = found
        if event.get("started") and not event.get("sets"):
            make_bracket(event)
        entrants = len(event.get("entrants", []))
        return {"event": {
            "id": event["id"], "name": event.get("name", ""), "slug": event["slug"],
            "state": "ACTIVE" if event.get("started") else "CREATED", "type": 1, "numEntrants": entrants,
            "teamRosterSize": None,
            "tournament": {"id": tournament["id"], "name": tournament.get("name", ""), "slug": "", "admins": None},
            "phases": [{"id": event["id"] * 10, "name": "Bracket", "bracketType": "SINGLE_ELIMINATION",
                        "state": "ACTIVE" if event.get("started") else "CREATED", "groupCount": 1,
                        "numSeeds": entrants,
                        "phaseGroups": {"nodes": [{"id": event["id"] * 10 + 1,
                                                   "state": 2 if event.get("started") else 1, "rounds": None}]}}]}}
    by_phase = {e["id"] * 10: (t, e) for t, e in startgg_events(state)}
    by_group = {e["id"] * 10 + 1: (t, e) for t, e in startgg_events(state)}
    by_event = {e["id"]: (t, e) for t, e in startgg_events(state)}
    page = {"pageInfo": {"totalPages": 1}}

    def person(tournament: dict, participant: int) -> dict:
        p = next((x for x in tournament.get("participants", []) if x["id"] == participant), {"id": participant})
        return {"id": p["id"], "gamerTag": p.get("tag", ""), "user": {"id": p["user"]} if p.get("user") else None}

    def entrant(tournament: dict, participant: int) -> dict:
        who = person(tournament, participant)
        return {"id": entrant_id(participant), "name": who["gamerTag"], "participants": [who]}

    if "phase(id" in query:
        tournament, event = by_phase.get(int(v.get("id", 0)), (None, None))
        if not event:
            return {"phase": None}
        nodes = [{"id": f"s{event['id']}-{n}", "seedNum": n, "entrant": entrant(tournament, participant)}
                 for n, participant in enumerate(event.get("entrants", []), start=1)]
        return {"phase": {"seeds": dict(page, nodes=nodes)}}
    if "event(id" in query:
        tournament, event = by_event.get(int(v.get("id", 0)), (None, None))
        if not event:
            return {"event": None}
        return {"event": {"entrants": dict(page, nodes=[entrant(tournament, p) for p in event.get("entrants", [])])}}
    if "phaseGroup(" in query:
        tournament, event = by_group.get(int(v.get("id", 0)), (None, None))
        if not event:
            return {"phaseGroup": None}
        nodes = []
        for x in event.get("sets", []) if event.get("started") else []:
            slots = []
            for index, slot in enumerate(x["slots"]):
                score = x["scores"][index]
                slots.append({"slotIndex": index, "prereqType": slot["type"], "prereqId": slot["prereq"],
                              "prereqPlacement": slot.get("place"),
                              "entrant": {"id": slot["entrant"]} if slot["entrant"] else None,
                              "standing": {"stats": {"score": {"value": score}}} if score is not None else None})
            nodes.append({"id": x["id"], "identifier": str(x["id"] % 100), "round": x["round"],
                          "fullRoundText": f"Round {x['round']}", "state": x["state"], "winnerId": x["winner"],
                          "displayScore": "DQ" if x["dq"] else None, "wPlacement": x["wPlacement"],
                          "lPlacement": x["lPlacement"], "stream": None, "slots": slots})
        return {"phaseGroup": {"sets": dict(page, nodes=nodes)}}
    return None


def startgg_mutation(whole: dict, users: dict, query: str, v: dict):
    """A linked event's writes: (data, None), or (None, start.gg's refusal)."""
    state = whole.get("startgg", {})
    names = ["markSetCalled", "markSetInProgress", "reportBracketSet", "updateBracketSet", "resetSet",
             "generateRegistrationToken", "registerForTournament"]
    name = next((n for n in names if f"{n}(" in query), None)
    if name is None:
        return None, "the stand-in does not know that mutation"
    if name == "generateRegistrationToken":
        return {name: f"reg-{v.get('user')}"}, None
    if name == "registerForTournament":
        user = int(str(v.get("t", "")).removeprefix("reg-") or 0)
        wanted = set((v.get("reg") or {}).get("eventIds") or [])
        tag = next((u.get("tag", "") for u in users.values() if u.get("id") == user), f"user {user}")
        for tournament, event in startgg_events(state):
            if event["id"] not in wanted:
                continue
            participants = tournament.setdefault("participants", [])
            mine = next((p for p in participants if p.get("user") == user), None)
            if mine is None:
                mine = {"id": max([p["id"] for p in participants] + [0]) + 1, "tag": tag, "user": user}
                participants.append(mine)
            if mine["id"] not in event.setdefault("entrants", []):
                event["entrants"].append(mine["id"])
        return {name: {"id": user}}, None
    set_id = str(v.get("id", ""))
    found = next(((e, x) for _, e in startgg_events(state) for x in e.get("sets", []) if str(x["id"]) == set_id), None)
    if not found:
        return None, "Must start bracket before performing action"
    event, x = found
    players = [slot["entrant"] for slot in x["slots"]]
    if name == "markSetCalled":
        x["state"] = 6 if x["winner"] is None else x["state"]
    elif name == "markSetInProgress":
        x["state"] = 2 if x["winner"] is None else x["state"]
    elif name == "resetSet":
        take_back(event, set_id)
    else:
        winner = int(str(v.get("w")))
        if winner not in players or None in players:
            return None, "the set is not ready, or the winner is not in it"
        if name == "updateBracketSet" and x["winner"] not in (None, winner):
            take_back(event, set_id)
        if x["winner"] is not None and name == "reportBracketSet":
            return None, "the set has a result: update it"
        games = v.get("g") or []
        x["winner"], x["dq"], x["state"], x["games"] = winner, bool(v.get("dq")), 3, games
        if x["dq"]:
            x["scores"] = [0 if p == winner else -1 for p in players]
        else:
            counted = [sum(1 for g in games if int(str(g.get("winnerId"))) == p) for p in players]
            x["scores"] = counted if any(counted) else [1 if p == winner else 0 for p in players]
        move_on(event)
    return {name: {"id": x["id"], "state": x["state"]}}, None


def main() -> None:
    global STATE
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--state", type=Path, required=True)
    args = parser.parse_args()
    STATE = args.state
    if not STATE.exists():
        save({"parry": {"tournaments": {}}, "startgg": {"auto": None, "users": {}, "tournaments": {}}})
    server = ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    print(f"fake platforms on http://127.0.0.1:{args.port}, state {STATE}", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
