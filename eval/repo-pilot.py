"""Compare file-location decisions for ten maintenance tasks in a disposable checkout."""

import argparse
import asyncio
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "amk_runtime"))
from native_brief import Memory

# The marker verifies that the target implements the requested operation.
TASKS = [
    (
        "renderer",
        "Locate the Markdown section parser",
        "crates/amk/src/passages.rs",
        "fn sections(",
    ),
    (
        "recipes",
        "Locate recipe evidence review",
        "amk_runtime/recipes.py",
        "async def review(",
    ),
    (
        "publication",
        "Locate cross repository publication approval",
        "amk_runtime/promotion.py",
        "async def publish(",
    ),
    (
        "profiles",
        "Locate MCP client profile generation",
        "crates/amk/src/client_profile.rs",
        "pub fn generate(",
    ),
    (
        "installer",
        "Locate the runtime launcher installer",
        "scripts/install-runtime.sh",
        "amk-resolve",
    ),
    (
        "handoff",
        "Locate hosted client handoff verification",
        "eval/hosted-handoff.py",
        "AMK_LAB_CODEX_API_KEY",
    ),
    (
        "restore",
        "Locate portable vault restoration checks",
        "eval/portability.py",
        "reindex",
    ),
    (
        "anchors",
        "Locate changed file signal evaluation",
        "eval/signals.py",
        "worktree_anchors",
    ),
    (
        "timeline",
        "Locate temporal regression fixtures runner",
        "eval/temporal.py",
        "resolve",
    ),
    (
        "continuous",
        "Locate the runtime CI workflow",
        ".github/workflows/memory-runtime.yml",
        "eval/runtime.py",
    ),
]


async def pilot(home, repo, backend):
    vault = home / "vault"
    vault.mkdir()
    os.environ.clear()
    os.environ.update(
        HOME=str(home),
        PATH=os.defpath,
        LANG="C.UTF-8",
        HF_HUB_OFFLINE="1",
        BASIC_MEMORY_NO_PROMOS="1",
    )
    project = "pilot"
    subprocess.run(
        [backend, "project", "add", project, str(vault), "--local"],
        check=True,
        stdout=sys.stderr,
    )
    binary = ROOT / "target/debug/amk"
    native_env = {**os.environ, "PATH": str(Path(backend).parent) + os.pathsep + os.defpath,
                  "AMK_RESOLVER": str(binary)}

    def amk(*args, **payload):
        return json.loads(subprocess.check_output(
            [binary, "--repo", repo, *args], input=json.dumps(payload), text=True, env=native_env
        ))

    binding = amk("bind", "--project", project)
    profile = json.loads(Path(binding["profile"]).read_text())
    mem = Memory(dict(profile, worktree=str(repo)))
    outcomes = []
    # Seed once, then restart the backend before retrieval.
    for n, (key, question, target, marker) in enumerate(TASKS):
        assert marker in (repo / target).read_text(), target
        args = dict(key=key, reason=question, source="repository:" + target)
        base = None
        if n % 2:
            old = TASKS[n - 1][2]
            saved = amk("record",
                **args, text=f"Edit `{old}`.", op=str(uuid.uuid4())
            )
            base = saved["checksum"]
        saved = amk("record",
            **args, text=f"Edit `{target}`.", op=str(uuid.uuid4()), base=base
        )
        assert saved["status"] in {"created", "updated"}, saved["status"]
    for round_index in range(2):
        mem.active_session = None
        async with mem.session() as call:
            mem.active_session = call
            for n, (key, question, target, marker) in enumerate(TASKS):
                for variant in (
                    ["direct", "amk"]
                    if (n + round_index) % 2 == 0
                    else ["amk", "direct"]
                ):
                    if variant == "amk":
                        response = await mem.brief(question)
                        packets = [row["text"] for row in response["items"]]
                    else:
                        results = await call(
                            "bm_search", query=question, mode="text", page_size=5
                        )
                        packets = []
                        for hit in results.get("results", []):
                            identifier = hit["file_path"].removeprefix(project + "/")
                            note = await call(
                                "bm_read", identifier=identifier, max_tokens=350
                            )
                            packets.append(note["content"])
                    budget = 1200
                    selected = None
                    for packet in packets:
                        encoded = packet.encode()
                        matches = re.findall(
                            r"Edit `([\w./-]+)`\.",
                            encoded[:budget].decode(errors="ignore"),
                        )
                        if matches:
                            selected = matches[-1]
                            break
                        budget -= min(budget, len(encoded))
                    outcomes.append(
                        dict(
                            round=round_index + 1,
                            task=key,
                            profile=variant,
                            selected=selected,
                            verified=selected == target
                            and marker in (repo / target).read_text(),
                            obsolete=bool(n % 2 and selected == TASKS[n - 1][2]),
                        )
                    )
    return dict(
        checkout=subprocess.check_output(
            ["git", "-C", str(repo), "rev-parse", "HEAD"], text=True
        ).strip(),
        reader="last visible path in highest ranked matching packet",
        cases=outcomes,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    opt = parser.parse_args()
    backend = shutil.which("basic-memory")
    workspaces = Path.home() / "workspaces"
    with tempfile.TemporaryDirectory(dir=workspaces, prefix="amk-pilot-") as tmp:
        home = Path(tmp)
        repo = home / "checkout"
        subprocess.run(
            ["git", "clone", "--quiet", "--local", str(ROOT), str(repo)], check=True
        )
        result = asyncio.run(pilot(home, repo, backend))
    opt.out.write_text(json.dumps(result, indent=2) + "\n")
