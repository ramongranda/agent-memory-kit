"""Run Atlas temporal regression cases against the compiled CLI."""
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]


def instant(day):
    return f"2026-03-{day:02d}T00:00:00Z"


def revision(identifier, recorded, valid, text, parents=(), scope="atlas"):
    return dict(id=identifier, scope=scope, key="header", recorded_at=instant(recorded),
                valid_from=instant(valid), text=text, source=f"decision:{identifier}",
                supersedes=parents)


first = revision("r1", 1, 1, "X-Atlas-Old")
replacement = revision("r2", 8, 5, "X-Atlas-Compat", ["r1"])
branch = revision("r3", 9, 5, "X-Atlas-Other", ["r1"])
foreign = revision("foreign", 1, 1, "X-Other-Repo", scope="other")
cases = [
    ([first], 9, 9, "ok", "r1"),
    ([foreign], 9, 9, "empty", None),
    ([first, replacement], 6, 7, "ok", "r1"),
    ([first, replacement], 6, 9, "ok", "r2"),
    ([first, replacement], 4, 9, "ok", "r1"),
    ([first, replacement, branch], 6, 9, "conflict", None),
]
for revisions, valid, known, state, expected in cases:
    request = dict(scope="atlas", key="header", revisions=revisions,
                   valid_at=instant(valid), known_at=instant(known))
    result = subprocess.run([ROOT / "target/debug/amk", "resolve"], check=True,
                            input=json.dumps(request), text=True, capture_output=True)
    response = json.loads(result.stdout)
    assert (response["status"], response.get("revision")) == (state, expected), response
    if state == "conflict":
        assert response["revisions"] == ["r2", "r3"]
# Only known starts in the requested scope can bound a new correction.
scheduled = revision("scheduled", 4, 12, "planned", ["r1"])
unseen = revision("unseen", 9, 10, "not yet known", ["r1"])
outside = revision("elsewhere", 3, 8, "foreign", scope="other")
request = dict(scope="atlas", key="header", revisions=[first, scheduled, unseen, outside],
               valid_at=instant(5), known_at=instant(7), include_next_start=True)
answer = json.loads(subprocess.check_output([ROOT / "target/debug/amk", "resolve"],
                                            input=json.dumps(request), text=True))
assert answer == dict(status="ok", text=first["text"], source=first["source"],
                      revision="r1", next_start=instant(12)), answer
print(f"{len(cases)} temporal regression cases and scoped schedule boundary passed")


# Endpoints are exclusive, hidden revisions create no boundaries, and a
# superseded parent's expiry must not split an otherwise unchanged segment.
old = dict(first, valid_to=instant(5))
new = dict(replacement, valid_from=instant(3), valid_to=instant(8))
rival = dict(branch, valid_from=instant(6), valid_to=instant(7))
def timeline(rows, known):
    req = dict(scope="atlas", key="header", revisions=rows, valid_at=instant(1),
               range_end=instant(10), known_at=instant(known))
    return json.loads(subprocess.check_output([ROOT / "target/debug/amk", "timeline"],
                      input=json.dumps(req), text=True))["segments"]

segments = timeline([old, new, rival, foreign], 9)
assert [(s["start"],s["end"],s["status"]) for s in segments] == [
    (instant(a), instant(b), state) for a,b,state in
    [(1,3,"ok"), (3,6,"ok"), (6,7,"conflict"), (7,8,"ok"), (8,10,"empty")]]
assert segments[2]["revisions"] == ["r2","r3"]
assert [s["revision"] for s in segments if s["status"]=="ok"] == ["r1","r2","r2"]
assert [s["end"] for s in timeline([old,new,rival], 7)] == [instant(5),instant(10)]
print("PASS timeline gaps, conflicts, known-at filtering and coalescing")
