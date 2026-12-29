"""Exercise the installed backend and scoped CLI in a disposable git checkout."""

import hashlib
import json
import shutil
import subprocess
import tempfile
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
backend = Path(shutil.which("basic-memory")).absolute()
python = backend.resolve().with_name("python")
with tempfile.TemporaryDirectory(prefix="amk-runtime-") as tmp:
    repo = Path(tmp) / "repo"
    repo.mkdir()
    vault = Path(tmp) / "vault"
    vault.mkdir()
    env = dict(
        HOME=tmp,
        PATH=str(backend.parent) + ":/usr/bin:/bin",
        LANG="C.UTF-8",
        HF_HUB_OFFLINE="1",
        BASIC_MEMORY_NO_PROMOS="1",
        AMK_RESOLVER=str(ROOT / "target/debug/amk"),
    )

    def run(command, data=None):
        return subprocess.run(
            command,
            env=env,
            cwd=repo,
            check=True,
            input=json.dumps(data),
            capture_output=True,
            text=True,
            timeout=90,
        ).stdout

    def cli(action, payload=None):
        try:
            return json.loads(
                run([python, ROOT / "amk_runtime/app.py", action], payload)
            )
        except subprocess.CalledProcessError as e:
            raise RuntimeError(e.stderr[-4000:]) from e

    run(["git", "init", "-q"])
    run([backend, "project", "add", "atlas-lab", str(vault), "--local"])
    binding = json.loads(
        run([python, ROOT / "amk_runtime/app.py", "bind", "--project", "atlas-lab"])
    )
    def pilot_mcp(action, arguments):
        return json.loads(run([python, ROOT / "eval/mcp_client.py", action], arguments))

    pilot = [python, ROOT / "amk_runtime/app.py", "pilot"]
    assert pilot_mcp("pilot-status", {}) == {"status": "not-started"}
    run([*pilot, "start"])
    event = str(uuid.uuid4())
    observation = dict(outcome="reused", event_id=event, writer="codex", reader="copilot", expected_period=1)
    report = pilot_mcp("pilot-log", observation)
    retry = json.loads(run([*pilot, "log", "reused", event, "--writer", "codex", "--reader", "copilot"]))
    assert report == retry == pilot_mcp("pilot-status", {"period": 1})
    assert report["observations"] == report["reuse_directions"]["codex->copilot"] == 1
    history = pilot_mcp("pilot-history", {"limit": 1})
    assert history == json.loads(run([*pilot, "history", "--limit", "1"]))
    assert history["periods"][0]["observations"] == 1
    original_repo = repo
    repo = Path(tmp) / "second"
    repo.mkdir()
    run(["git", "init", "-q"])
    run([python, ROOT / "amk_runtime/app.py", "bind", "--project", "atlas-lab"])
    run([*pilot, "start"])
    assert pilot_mcp("pilot-status", {})["observations"] == 0
    repo = original_repo
    assert cli("doctor")["status"] == "ok"
    original = dict(
        key="header",
        text="Use AtlasOld",
        reason="Legacy consumer",
        source="fixture:01",
        op=str(uuid.uuid4()),
        files=["export.rs", "unchanged.rs"],
    )
    native = Path(tmp) / "amk"
    shutil.copy2(ROOT / "target/debug/amk", native)
    created = json.loads(run([native, "record"], original))
    assert created["status"] == "created"
    assert cli("record", original)["status"] == "unchanged"

    def brief_both(query):
        packet = json.loads(run([native, "brief"], query))
        mcp_packet = json.loads(
            run([python, ROOT / "eval/mcp_client.py", "brief"], query)
        )
        assert mcp_packet == packet
        return packet

    small = brief_both(dict(task="header", budget=128))
    assert small["status"] == "empty" and small["empty_reason"] == "budget"
    assert len(json.dumps(small, separators=(",", ":")).encode()) <= 128
    large = brief_both(dict(task="header", budget=1200))
    assert large["status"] == "ok" and "empty_reason" not in large
    item = large["items"][0]
    assert (item["text"], item["source"]) == (original["text"], original["source"])
    miss = brief_both(dict(task="qxzjvplk", budget=128))
    assert miss["status"] == "empty" and miss["empty_reason"] == "no_match"
    changed = dict(
        original, text="Use AtlasNew", op=str(uuid.uuid4()), base=item["checksum"]
    )
    competing = dict(changed, text="Use Other", op=str(uuid.uuid4()))
    with ThreadPoolExecutor(2) as pool:
        results = list(pool.map(lambda row: cli("record", row), [changed, competing]))
    assert sorted(result["status"] for result in results) == ["conflict", "updated"]
    if results[1]["status"] == "updated":
        changed = competing
    assert cli("record", dict(changed, op=str(uuid.uuid4())))["status"] == "conflict"
    assert (
        cli("expand", {k: item[k] for k in ("key", "revision", "checksum")})["status"]
        == "stale"
    )
    updated = cli("brief", dict(task="header"))["items"][0]
    assert updated["text"] == changed["text"]
    assert cli("regressions")["checked"] == 1
    (repo / "export.rs").write_text("changed")
    stale = cli("brief", dict(task="header"))
    assert stale["status"] == "conflict" and stale["conflicts"] == ["header"]
    assert stale["conflict_details"]["header"] == dict(
        reason="changed_files", files=["export.rs"]
    )
    compact = cli("brief", dict(task="header", budget=128))
    assert compact["conflicts"] == ["header"] and "conflict_details" not in compact
    # Model three applicable revisions in the isolated Markdown history.
    note = vault / updated["path"]
    original_note = note.read_text()
    head = original_note[original_note.rindex("## " + changed["op"]) :]
    sibling_id = str(uuid.uuid4())
    sibling = head.replace(changed["op"], sibling_id).replace(
        changed["text"], "Use sibling format"
    )
    third_id = str(uuid.uuid4())
    note.write_text(
        original_note
        + "\n"
        + sibling.replace("fixture:01", "fixture:sibling")
        + "\n"
        + head.replace(changed["op"], third_id)
    )
    branches = cli("brief", dict(task="header"))
    detail = branches["conflict_details"]["header"]
    assert detail["reason"] == "competing_revisions"
    assert detail["revisions"] == sorted([changed["op"], sibling_id, third_id])
    history = note.read_bytes()
    ordinary = dict(changed, base=detail["checksum"], op=str(uuid.uuid4()))
    blocked = cli("record", ordinary)
    assert blocked == {
        "status": "conflict",
        "revisions": detail["revisions"],
        "checksum": detail["checksum"],
    }
    retroactive = dict(ordinary, effective="2021-01-01T00:00:00Z")
    assert (
        json.loads(run([python, ROOT / "eval/mcp_client.py", "record"], retroactive))
        == blocked
    )
    assert note.read_bytes() == history
    request = dict(
        key="header", checksum=detail["checksum"], revisions=[sibling_id, changed["op"]]
    )
    compared = cli("compare", request)
    assert [r["id"] for r in compared["revisions"]] == request["revisions"]
    assert compared["revisions"][0]["source"] == "fixture:sibling"
    assert compared["revisions"][0]["text"] == "Use sibling format"
    for row in compared["revisions"]:
        assert row["reason"] == changed["reason"]
        assert row["recorded_at"] and row["valid_from"] and row["valid_to"] is None
    assert compared["revisions"][1]["text"] == changed["text"]
    assert compared["revisions"][1]["source"] == changed["source"]
    assert (
        cli("compare", dict(request, checksum=updated["checksum"]))["status"] == "stale"
    )
    assert (
        cli("compare", dict(request, revisions=[sibling_id, "missing"]))["status"]
        == "empty"
    )
    merge = dict(
        request,
        text="Use reviewed format",
        reason="Compared two consumers",
        source="fixture:review",
        op=str(uuid.uuid4()),
    )
    other = dict(merge, text="Alternative concurrent decision", op=str(uuid.uuid4()))
    with ThreadPoolExecutor(2) as pool:
        writes = list(
            pool.map(lambda value: cli("resolve-conflict", value), [merge, other])
        )
    assert sorted(result["status"] for result in writes) == ["stale", "updated"]
    winner = merge if writes[0]["status"] == "updated" else other
    assert cli("resolve-conflict", winner)["status"] == "unchanged"
    remaining = cli("brief", {"task": "header"})["conflict_details"]["header"]
    assert remaining["revisions"] == sorted([winner["op"], third_id])

    def verify_key(key):
        cli_report = json.loads(
            run([python, ROOT / "amk_runtime/app.py", "regressions", "--key", key])
        )
        mcp_report = json.loads(
            run([python, ROOT / "eval/mcp_client.py", "regressions"], {"key": key})
        )
        assert mcp_report == cli_report
        return cli_report

    assert verify_key("header")["status"] == "pass"
    assert verify_key("absent")["status"] == "empty"
    assert cli("regressions")["status"] == "pass"
    # Simulate a faulty writer that superseded an extra branch. The independent
    # list of reviewed revisions still records the original two-branch request.
    parents = sorted(winner["revisions"])

    def parent_field(ids):
        return '"supersedes":' + json.dumps(ids, separators=(",", ":"))

    def edit_parents(old, new, checksum):
        run(
            [
                backend,
                "tool",
                "edit",
                str(note.relative_to(vault)),
                "--project",
                "atlas-lab",
                "--command",
                "find_replace",
                "--find-text",
                parent_field(old),
                "--content",
                parent_field(new),
                "--expected-checksum",
                checksum,
            ]
        )

    edit_parents(parents, parents + [third_id], remaining["checksum"])
    failed = verify_key("header")
    assert failed["status"] == "fail" and failed["failures"] == [winner["op"]]
    assert failed["failure_details"] == [
        dict(
            key="header",
            revision=winner["op"],
            reason="supersession_mismatch",
            missing=[third_id],
            unexpected=[],
        )
    ]
    edit_parents(
        parents + [third_id], parents, cli("review", {"key": "header"})["checksum"]
    )
    remaining = cli("brief", {"task": "header"})["conflict_details"]["header"]
    final = dict(
        merge,
        revisions=remaining["revisions"],
        checksum=remaining["checksum"],
        op=str(uuid.uuid4()),
        text="Use final format",
    )
    final_result = json.loads(
        run([python, ROOT / "eval/mcp_client.py", "resolve-conflict"], final)
    )
    assert final_result["status"] == "updated"
    final_brief = cli("brief", {"task": "header"})
    assert (
        final_brief["status"] == "ok"
        and final_brief["items"][0]["revision"] == final["op"]
    )
    reviewed = cli("review", dict(key=item["key"]))
    assert {r["id"] for r in reviewed["revisions"]} == {
        original["op"],
        changed["op"],
        sibling_id,
        third_id,
        winner["op"],
        final["op"],
    }
    remove = dict(key=item["key"], checksum=reviewed["checksum"])
    assert cli("forget", remove)["status"] == "preview"
    scope = binding["scope"]
    marker = (
        Path(tmp)
        / ".config/agent-memory-kit/state"
        / ("forgotten-" + hashlib.sha256(f"{scope}/header".encode()).hexdigest())
    )
    marker.touch()
    assert not cli("brief", dict(task="header"))["items"]
    assert cli("forget", dict(remove, apply=True))["status"] == "deleted"
    assert cli("record", original)["status"] == "forgotten"
    assert not cli("brief", dict(task="header"))["items"]
    run([python, ROOT / "eval/mcp_client.py"])
    recipe = dict(
        name="export-fix",
        keys=["mcp-contract", "mcp-fix"],
        counterexample="When the exporter is disabled",
    )
    assert cli("propose", recipe)["status"] == "proposed"
    assert cli("recipe", dict(name="export-fix"))["status"] == "review"
    view = run([python, ROOT / "amk_runtime/app.py", "inspect"])
    assert "export-fix" in view and "review" in view
    source = cli("review", dict(key="mcp-fix"))
    cli("forget", dict(key="mcp-fix", checksum=source["checksum"], apply=True))
    assert cli("recipe", dict(name="export-fix"))["status"] == "empty"
    print(
        "PASS isolated scoped recording, recall, retries, corrections, stale expansion and deletion"
    )

    # Two future branches share today's parent. Their start has nanosecond precision.
    today = dict(original, key="schedule", files=[], op=str(uuid.uuid4()))
    initial = cli("record", today)
    boundary = "2099-01-02T00:00:00.000000001Z"
    next_week = "2099-01-09T00:00:00Z"
    later = cli(
        "record",
        dict(
            today,
            text="Week two",
            effective=next_week,
            op=str(uuid.uuid4()),
            base=initial["checksum"],
        ),
    )
    future = dict(
        today,
        text="Future A",
        effective=boundary,
        op=str(uuid.uuid4()),
        base=later["checksum"],
    )
    scheduled = cli("record", future)
    schedule_note = vault / "Projects" / scope / "schedule.md"
    content = schedule_note.read_text()
    branch = content[content.rindex("## " + future["op"]) :]
    other_id = str(uuid.uuid4())
    run(
        [
            backend,
            "tool",
            "edit",
            str(schedule_note.relative_to(vault)),
            "--project",
            "atlas-lab",
            "--command",
            "append",
            "--expected-checksum",
            scheduled["checksum"],
            "--content",
            branch.replace(future["op"], other_id).replace("Future A", "Future B"),
        ]
    )
    expected_ids = sorted([future["op"], other_id])
    existing = cli("brief", {"task": "schedule", "valid_at": boundary})
    assert existing["conflict_details"]["schedule"]["revisions"] == expected_ids
    before = schedule_note.read_bytes()
    snapshot = cli("review", {"key": "schedule"})
    compared = cli(
        "compare",
        dict(key="schedule", revisions=expected_ids, checksum=snapshot["checksum"]),
    )
    attempted = dict(future, base=snapshot["checksum"], op=str(uuid.uuid4()))
    denied = cli("record", attempted)
    assert denied == {
        "status": "conflict",
        "revisions": expected_ids,
        "checksum": snapshot["checksum"],
    }
    assert schedule_note.read_bytes() == before
    corrected = cli(
        "record",
        dict(
            today, text="Correct today", base=snapshot["checksum"], op=str(uuid.uuid4())
        ),
    )
    assert corrected["status"] == "updated"
    last_instant = cli(
        "brief", {"task": "schedule", "valid_at": "2099-01-02T00:00:00Z"}
    )
    item = next(i for i in last_instant["items"] if i.get("key") == "schedule")
    assert item["revision"] == corrected["revision"]
    at_boundary = cli("brief", {"task": "schedule", "valid_at": boundary})
    assert at_boundary["conflict_details"]["schedule"]["revisions"] == expected_ids
    print("PASS effective-date guard and preserved scheduled alternatives")

    resolution = dict(
        key="schedule",
        revisions=expected_ids,
        checksum=compared["checksum"],
        effective=boundary,
        text="Reviewed format",
        reason="Both importers accept it",
        source="fixture:schedule-review",
        op=str(uuid.uuid4()),
    )
    history = schedule_note.read_bytes()
    assert cli("resolve-conflict", resolution)["status"] == "stale"
    assert schedule_note.read_bytes() == history
    fresh = cli(
        "compare",
        dict(
            key="schedule",
            revisions=expected_ids,
            checksum=at_boundary["conflict_details"]["schedule"]["checksum"],
        ),
    )
    resolution["checksum"] = fresh["checksum"]
    assert (
        cli("resolve-conflict", dict(resolution, effective=next_week))["status"]
        == "stale"
    )
    result = json.loads(
        run([python, ROOT / "eval/mcp_client.py", "resolve-conflict"], resolution)
    )
    assert result["status"] == "updated"
    assert cli("resolve-conflict", resolution)["status"] == "unchanged"
    for when, expected in (
        ("2099-01-02T00:00:00Z", corrected["revision"]),
        (boundary, result["revision"]),
        (next_week, later["revision"]),
    ):
        brief = cli("brief", {"task": "schedule", "valid_at": when})
        assert brief["status"] == "ok"
        assert (
            next(row for row in brief["items"] if row.get("key") == "schedule")[
                "revision"
            ]
            == expected
        )
    print("PASS scheduled resolution, stale comparison and subsequent plan")

    schedule = cli(
        "timeline",
        {
            "key": "schedule",
            "start": "2099-01-01T00:00:00Z",
            "end": "2099-01-10T00:00:00Z",
        },
    )
    assert [segment["revision"] for segment in schedule["segments"]] == [
        corrected["revision"],
        result["revision"],
        later["revision"],
    ]
    assert schedule["checksum"] == result["checksum"]
    assert schedule["segments"][1]["start"] == boundary
    print("PASS single-query schedule including nanosecond boundary")

    run([python, ROOT / "eval/timeline_pages.py", binding["scope"]])
