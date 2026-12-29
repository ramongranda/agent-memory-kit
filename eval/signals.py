"""Measure explicit graph hops and file anchors against scoped text on matched cases."""

import argparse
import asyncio
import json
import os
import shutil
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "amk_runtime"))
from runtime import Memory


async def run(root, backend):
    vault = root / "vault"
    vault.mkdir()
    repo = root / "repo"
    repo.mkdir()
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    env = dict(
        HOME=str(root),
        PATH=os.defpath,
        LANG="C.UTF-8",
        HF_HUB_OFFLINE="1",
        BASIC_MEMORY_NO_PROMOS="1",
    )
    os.environ.clear()
    os.environ.update(env)
    subprocess.run(
        [backend, "project", "add", "atlas-lab", str(vault), "--local"],
        check=True,
        stdout=sys.stderr,
    )
    scope = "0fe3b591-0aae-48d0-8733-9ebec5add7b1"
    folder = vault / "Projects" / scope
    folder.mkdir(parents=True)
    for n in range(12):
        for name, body in [
            (f"seed{n}", f"symptom{n} [[bridge{n}]]"),
            (f"bridge{n}", f"Investigate [[leaf{n}]]"),
            (f"leaf{n}", f"Use fixture remedy{n}."),
        ]:
            (folder / f"{name}.md").write_text(f"# {name}\n\n{body}\n")
    subprocess.run(
        [backend, "reindex", "--search", "--project", "atlas-lab"],
        check=True,
        stdout=sys.stderr,
    )
    profile = dict(
        backend=backend,
        resolver=str(ROOT / "target/debug/amk"),
        vault=str(vault),
        root=str(repo),
        worktree=str(repo),
        project="atlas-lab",
        state=str(root / "state"),
        mode="text",
        scope=scope,
    )
    mem = Memory(profile)
    result = {}
    async with mem.session() as call:
        mem.active_session = call
        for hops in [0, 1, 2]:
            mem.p.update(graph=bool(hops), graph_hops=hops)
            hits = 0
            misses = {}
            for n in range(12):
                brief = await mem.brief(f"symptom{n} and symptom{n}")
                found = any(
                    i.get("path") == f"{mem.root}/leaf{n}.md"
                    and f"remedy{n}." in i["text"]
                    for i in brief["items"]
                )
                hits += int(found)
                if not found and hops == 2:
                    misses[str(n)] = [Path(i["path"]).name for i in brief["items"]]
            result[f"graph_{hops}_of_12"] = hits
            if hops == 2:
                result["two_hop_misses"] = misses
        mem.p["graph"] = False
        (repo / "compiler.py").write_text("# fixture\n")
        await mem.record(
            "compiler-cache",
            "Rebuild cached exports",
            "Compiler upgrade",
            "fixture:anchor",
            str(uuid.uuid4()),
            files=["compiler.py"],
        )
        for signals in (False, True):
            mem.p["worktree_anchors"] = signals
            brief = await mem.brief("undocumented-failure")
            result[f"anchor_{signals}"] = any(
                i.get("key") == "compiler-cache" for i in brief["items"]
            )
        (repo / "compiler.py").write_text("# changed fixture\n")
        result["changed_anchor_status"] = (await mem.brief("undocumented-failure"))[
            "status"
        ]
    return result


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    dest = args.out.resolve()
    backend = shutil.which("basic-memory")
    with tempfile.TemporaryDirectory(prefix="amk-signals-") as home:
        data = asyncio.run(run(Path(home), backend))
    dest.write_text(json.dumps(data, indent=2) + "\n")
