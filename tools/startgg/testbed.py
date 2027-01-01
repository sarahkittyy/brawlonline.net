"""A start.gg test bracket that can be used again and again (docs/design/tournaments.md 12.1).

Works on one event of a test tournament on start.gg, through the public API with a TO's personal
token (start.gg > Developer Settings > Personal Access Tokens; the file holds only the token).
Writes only to tournaments listed in TEST_TOURNAMENTS, and only with --go.

    python -I tools/startgg/testbed.py status
    python -I tools/startgg/testbed.py reset [--go]   # every reported set taken back, newest first
    python -I tools/startgg/testbed.py play [--go]    # every set reported, the better seed 3-0

Options: --event <slug> (default: the test event below), --token-file <path>.

What the API cannot do, done by hand on start.gg's admin pages (decision 74): add an attendee
without a start.gg account, start a bracket, make a tournament or an event, change dates or
publishing. A bracket stays started: `reset` takes back results only.
"""
import argparse
import json
import pathlib
import sys
import time
import urllib.error
import urllib.request

API = "https://api.start.gg/gql/alpha"
# Writes are refused for any other tournament.
TEST_TOURNAMENTS = {"tournament/test-9197"}
DEFAULT_EVENT = "tournament/test-9197/event/project-singles"
DEFAULT_TOKEN = pathlib.Path(__file__).resolve().parents[2] / "run" / "secrets" / "startgg-token.txt"
SET_STATES = {1: "not ready", 2: "in progress", 3: "finished", 6: "called"}


class Api:
    def __init__(self, token_file: pathlib.Path):
        self.token = token_file.read_text(encoding="utf-8").strip()

    def __call__(self, query: str, variables: dict | None = None) -> dict:
        req = urllib.request.Request(
            API,
            data=json.dumps({"query": query, "variables": variables or {}}).encode(),
            headers={
                "Authorization": "Bearer " + self.token,
                "Content-Type": "application/json",
                "User-Agent": "brawlonline-testbed/1",
            },
        )
        try:
            with urllib.request.urlopen(req, timeout=30) as r:
                answer = json.loads(r.read().decode())
        except urllib.error.HTTPError as e:
            raise SystemExit(f"start.gg: HTTP {e.code}: {e.read().decode()[:400]}")
        # 80 requests a minute.
        time.sleep(0.8)
        if answer.get("errors"):
            raise SystemExit("start.gg: " + json.dumps(answer["errors"])[:600])
        return answer["data"]


EVENT = """query E($slug: String) { event(slug: $slug) {
  id name state numEntrants tournament { slug name }
  phaseGroups { id displayIdentifier state phase { id name } } } }"""
SEEDS = """query S($id: ID!) { phase(id: $id) { seeds(query: {perPage: 128}) {
  nodes { seedNum entrant { id name } } } } }"""
SETS = """query G($id: ID!) { phaseGroup(id: $id) { state sets(page: 1, perPage: 128, sortType: ROUND) {
  nodes { id identifier round fullRoundText state winnerId completedAt
          slots { slotIndex entrant { id name } } } } } }"""
RESET = """mutation R($id: ID!) { resetSet(setId: $id, resetDependentSets: true) { id state } }"""
REPORT = """mutation P($id: ID!, $w: ID, $g: [BracketSetGameDataInput]) {
  reportBracketSet(setId: $id, winnerId: $w, gameData: $g) { id } }"""


def event_of(api: Api, slug: str) -> dict:
    event = api(EVENT, {"slug": slug})["event"]
    if not event:
        raise SystemExit(f"no event {slug} (or the token's account cannot see it)")
    return event


def writable(event: dict, go: bool) -> bool:
    if event["tournament"]["slug"] not in TEST_TOURNAMENTS:
        raise SystemExit(f"{event['tournament']['slug']} is not a test tournament (TEST_TOURNAMENTS)")
    if not go:
        print("dry run: nothing is written (add --go)")
    return go


def groups(event: dict) -> list[dict]:
    found = event["phaseGroups"] or []
    if not found:
        raise SystemExit("the event has no bracket")
    return found


def sets_of(api: Api, group: dict) -> list[dict]:
    return api(SETS, {"id": group["id"]})["phaseGroup"]["sets"]["nodes"] or []


def started(sets: list[dict]) -> bool:
    # Before the start, start.gg names sets preview_<group>_<round>_<n> and refuses any write.
    return bool(sets) and not str(sets[0]["id"]).startswith("preview")


def status(api: Api, event: dict) -> None:
    print(f"{event['tournament']['name']} / {event['name']}: event {event['id']}, {event['numEntrants']} entrants")
    for group in groups(event):
        sets = sets_of(api, group)
        counts: dict[str, int] = {}
        for s in sets:
            name = SET_STATES.get(s["state"], str(s["state"]))
            counts[name] = counts.get(name, 0) + 1
        shown = ", ".join(f"{n} {k}" for k, n in sorted(counts.items())) or "no sets"
        print(f"  {group['phase']['name']} (phase {group['phase']['id']}, group {group['id']}):"
              f" {'started' if started(sets) else 'not started'}, {shown}")


def reset(api: Api, event: dict, go: bool) -> None:
    go = writable(event, go)
    for group in groups(event):
        sets = sets_of(api, group)
        if not started(sets):
            print(f"  group {group['id']}: not started, nothing to take back")
            continue
        # The newest first, again and again: sets reported in the same second tie, so start.gg's
        # own resetDependentSets takes back whatever was played after the one taken back.
        done = [s for s in sets if s["winnerId"] is not None]
        if not go:
            for s in sorted(done, key=lambda s: s["completedAt"] or 0, reverse=True):
                print(f"  reset {s['identifier']} {s['fullRoundText']} ({s['id']})")
            print(f"  group {group['id']}: {len(done)} set(s) would be taken back")
            continue
        taken = 0
        while done and taken < 256:
            s = max(done, key=lambda s: s["completedAt"] or 0)
            print(f"  reset {s['identifier']} {s['fullRoundText']} ({s['id']})")
            api(RESET, {"id": s["id"]})
            taken += 1
            done = [s for s in sets_of(api, group) if s["winnerId"] is not None]
        print(f"  group {group['id']}: no set reported")


def play(api: Api, event: dict, go: bool) -> None:
    go = writable(event, go)
    for group in groups(event):
        seeds = api(SEEDS, {"id": group["phase"]["id"]})["phase"]["seeds"]["nodes"]
        seed_of = {s["entrant"]["id"]: s["seedNum"] for s in seeds if s["entrant"]}
        for _ in range(64):
            sets = sets_of(api, group)
            if not started(sets):
                raise SystemExit("start the bracket on start.gg first (the API cannot)")
            ready = [s for s in sets if s["winnerId"] is None and all(x["entrant"] for x in s["slots"])]
            if not ready:
                print(f"  group {group['id']}: nothing left to play")
                break
            for s in ready:
                a, b = (x["entrant"]["id"] for x in sorted(s["slots"], key=lambda x: x["slotIndex"]))
                winner = a if seed_of.get(a, 999) <= seed_of.get(b, 999) else b
                print(f"  {s['identifier']} {s['fullRoundText']}: seed {seed_of.get(winner)} wins 3-0")
                if go:
                    games = [{"gameNum": n, "winnerId": winner} for n in (1, 2, 3)]
                    api(REPORT, {"id": s["id"], "w": winner, "g": games})
            if not go:
                print("  (a dry run shows the first round only)")
                break


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=["status", "reset", "play"])
    parser.add_argument("--event", default=DEFAULT_EVENT)
    parser.add_argument("--token-file", type=pathlib.Path, default=DEFAULT_TOKEN)
    parser.add_argument("--go", action="store_true", help="write to start.gg (reset, play)")
    args = parser.parse_args()
    api = Api(args.token_file)
    event = event_of(api, args.event)
    if args.command == "status":
        status(api, event)
    elif args.command == "reset":
        reset(api, event, args.go)
    else:
        play(api, event, args.go)


if __name__ == "__main__":
    sys.exit(main())
