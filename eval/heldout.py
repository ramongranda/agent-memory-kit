"""Measure compact Rust-backed decision retrieval on unseen synthetic repository scopes."""

import argparse
import asyncio
import json
import os
import random
import re
import resource
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "amk_runtime"))
from runtime import Memory, encode


def stamp(day):
    return f"2026-03-{day:02d}T12:00:00Z"


async def baseline_packet(call, path):
    result = await call(
        "bm_search", query="export-header", mode="text", path=path, page_size=5
    )
    packet = ""
    for hit in result.get("results", []):
        name = hit.get("file_path", "").removeprefix("atlas-lab/")
        if not name.startswith(path + "/"):
            continue
        note = await call("bm_read", identifier=name, max_tokens=300)
        packet += note["content"] + "\n"
        if len(packet.encode()) >= 1200:
            break
    return packet.encode()[:1200].decode(errors="ignore")


def answer(packet):
    match = re.search(r"X-Atlas-[0-9a-f]{16}", packet)
    return match[0] if match else None


async def replay(args, backend, root):
    rng = random.Random(args.seed)
    vault = root / "vault"
    vault.mkdir()
    scopes = []
    for n in range(args.families):
        worlds = []
        for world in "ABCD":
            scope = str(uuid.UUID(int=rng.getrandbits(128), version=4))
            folder = vault / "Projects" / scope
            folder.mkdir(parents=True)
            rows = []
            for idx in range(0 if world == "C" else 2 if world == "D" else 1):
                rows.append(
                    dict(
                        id=str(uuid.UUID(int=rng.getrandbits(128), version=4)),
                        key="export-header",
                        scope=scope,
                        recorded_at=stamp(8 if idx else 1),
                        valid_from=stamp(5 if idx else 1),
                        valid_to=None,
                        text=f"X-Atlas-{rng.getrandbits(64):016x}",
                        reason="legacy exporter",
                        source=f"ticket-{n}-{idx}",
                        supersedes=[r["id"] for r in rows],
                        kind="decision",
                        files=[],
                    )
                )
            if rows:
                (folder / "export-header.md").write_text(
                    "# export-header\n"
                    + "\n".join(
                        f"\n## {r['id']}\n{r['text']}\n\n<!-- amk:revision -->\n```json\n{encode(r)}\n```"
                        for r in rows
                    )
                    + "\n"
                )
            expected = [(9, 9, rows[-1]["text"] if rows else None)]
            if world == "D":
                expected.extend([(6, 7, rows[0]["text"]), (4, 9, rows[0]["text"])])
            worlds.append((scope, expected))
        scopes.append(worlds)
    # Keep distractors in the same project so scope filtering participates in retrieval.
    existing = sum(1 for _ in vault.rglob("*.md"))
    if existing > args.notes:
        raise ValueError("note count below required fixture count")
    for idx in range(args.notes - existing):
        folder = vault / "Projects" / scopes[idx % args.families][idx % 4][0]
        (folder / f"runbook-{idx}.md").write_text(
            f"# Runbook {idx}\n\nPipeline worker queue {idx}.\n"
        )
    env = dict(os.environ)
    env.update(
        HOME=str(root), PATH=os.defpath, HF_HUB_OFFLINE="1", BASIC_MEMORY_NO_PROMOS="1"
    )
    env = {
        k: env[k] for k in ("HOME", "PATH", "HF_HUB_OFFLINE", "BASIC_MEMORY_NO_PROMOS")
    }
    # Initialize the project empty, then build just its text index offline.
    staging = root / "staging"
    vault.rename(staging)
    vault.mkdir()
    subprocess.run(
        [backend, "project", "add", "atlas-lab", str(vault), "--local"],
        check=True,
        env=env,
        stdout=sys.stderr,
    )
    for folder in staging.iterdir():
        folder.rename(vault / folder.name)
    start = time.monotonic()
    subprocess.run(
        [backend, "reindex", "--search", "--project", "atlas-lab"],
        check=True,
        env=env,
        stdout=sys.stderr,
    )
    ingest = time.monotonic() - start
    os.environ.clear()
    os.environ.update(env)
    profile = dict(
        backend=backend,
        resolver=str(ROOT / "target/debug/amk"),
        vault=str(vault),
        root=str(root),
        worktree=str(root),
        project="atlas-lab",
        state=str(root / "state"),
        mode="text",
        scope=scopes[0][0][0],
    )
    session_owner = Memory(profile)
    timings = []
    profiles = []
    correct = 0
    families = 0
    max_bytes = 0
    paired = {
        v: 0 for v in ("A_no_memory", "B_project", "C_scope", "D_resolver", "E_oracle")
    }
    group_scores = []
    start = time.monotonic()
    async with session_owner.session() as call:
        cold = time.monotonic() - start
        if args.paired_latency:
            from paired_latency import compare

            result = await compare(root, ROOT, profile, scopes, call, Memory, stamp)
            return dict(seed=args.seed, notes=args.notes, **result)
        for worlds in scopes:
            group = dict.fromkeys(paired, 0)
            complete = True
            for scope, queries in worlds:
                mem = Memory(dict(profile, scope=scope))
                mem.active_session = call
                if args.compare:
                    broad = await baseline_packet(call, "Projects")
                    scoped = await baseline_packet(call, mem.root)
                for valid, known, expected in queries:
                    if args.profile:
                        phases = dict(search=0.0, read=0.0, resolver=0.0)

                        async def measured_call(name, **kwargs):
                            start = time.monotonic()
                            try:
                                return await call(name, **kwargs)
                            finally:
                                phase = {"bm_search": "search", "bm_read": "read"}.get(
                                    name
                                )
                                if phase:
                                    phases[phase] += (time.monotonic() - start) * 1000

                        def measured_resolve(*params):
                            start = time.monotonic()
                            try:
                                return Memory.resolve(mem, *params)
                            finally:
                                phases["resolver"] += (time.monotonic() - start) * 1000

                        mem.active_session = measured_call
                        mem.resolve = measured_resolve
                    t = time.monotonic()
                    result = await mem.brief(
                        "export-header", valid_at=stamp(valid), known_at=stamp(known)
                    )
                    timings.append((time.monotonic() - t) * 1000)
                    if args.profile:
                        profiles.append(
                            dict(
                                **phases,
                                other=timings[-1] - sum(phases.values()),
                                total=timings[-1],
                                answerable=expected is not None,
                            )
                        )
                    max_bytes = max(max_bytes, len(encode(result).encode()))
                    actual = [i.get("text") for i in result["items"]]
                    ok = (
                        actual == [expected]
                        if expected
                        else not actual and result["status"] == "empty"
                    )
                    if args.compare:
                        packets = ["", broad, scoped, " ".join(actual), expected or ""]
                        for variant, packet in zip(paired, packets):
                            group[variant] += int(answer(packet) == expected)
                    correct += int(ok)
                    complete = complete and ok
            families += int(complete)
            group_scores.append(group)
            for k, score in group.items():
                paired[k] += score
    trace = {}
    if args.backend_trace:
        from search_probe import probe

        trace["backend_trace"] = await probe(profile, scopes[0][0][0], scopes[0][2][0])
    return dict(
        **trace,
        **({"query_profile_ms": profiles} if args.profile else {}),
        seed=args.seed,
        notes=args.notes,
        scope_families=args.families,
        complete_families=families,
        cases=len(timings),
        correct=correct,
        mode="text",
        cold_seconds=round(cold, 2),
        index_seconds=round(ingest, 2),
        p50_ms=round(statistics.median(timings), 1),
        p95_ms=round(statistics.quantiles(timings, n=20)[18], 1),
        max_response_bytes=max_bytes,
        peak_child_kib=resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss,
        index_bytes=sum(
            p.stat().st_size for p in (root / ".basic-memory").glob("*.db*")
        ),
        reader="deterministic exact-match verifier",
        **(
            {"first_value_reader": paired, "paired_per_scope_group": group_scores}
            if args.compare
            else {}
        ),
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--families", type=int, default=50)
    p.add_argument("--notes", type=int, default=1000)
    p.add_argument(
        "--compare",
        action="store_true",
        help="compare five evidence treatments using the same fixed reader",
    )
    p.add_argument(
        "--profile",
        action="store_true",
        help="time backend search, note reads and temporal resolution per query",
    )
    p.add_argument(
        "--backend-trace",
        action="store_true",
        help="time internal backend phases after retrieval measurements",
    )
    p.add_argument(
        "--paired-latency",
        action="store_true",
        help="compare two revisions on one index with alternating order",
    )
    p.add_argument("--seed", type=int, default=9071)
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    if args.paired_latency:
        from paired_latency import BASELINE

        if args.compare or args.profile or args.backend_trace:
            p.error("--paired-latency is a standalone measurement mode")
        if subprocess.run(
            ["git", "-C", str(ROOT), "cat-file", "-e", BASELINE + "^{commit}"],
            capture_output=True,
        ).returncode:
            p.error(
                "the paired baseline commit is missing; fetch the full repository history"
            )
    output = args.out.resolve()
    backend = shutil.which("basic-memory")
    if not backend:
        p.error("basic-memory required")
    with tempfile.TemporaryDirectory(prefix="amk-heldout-") as tmp:
        result = asyncio.run(replay(args, backend, Path(tmp)))
    output.write_text(json.dumps(result, indent=2) + "\n")
    if result["correct"] != result["cases"]:
        sys.exit("scope or timeline regression")
