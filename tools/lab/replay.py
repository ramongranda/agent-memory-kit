"""Run a paired retrieval fixture using real Basic Memory and disposable storage."""

import argparse
import asyncio
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

# Each fixture tests retrieval of an authored passage in the presence of a homonym.
TOPICS = [
    (
        "header",
        "Which export header does Atlas require?",
        "The export header for legacy clients is",
    ),
    ("timeout", "¿Cuánto espera el consumidor?", "The consumer timeout in seconds is"),
    ("retry", "What is the retry ceiling?", "El límite de reintentos es"),
    ("footer", "footer checksum", "The checksum algorithm for the footer is"),
    ("format", "compatibility format", "The compatibility format is"),
    ("retention", "retention window", "The retention window is"),
    ("release", "release channel", "The approved release channel is"),
    ("endpoint", "endpoint", "The private development endpoint alias is"),
    ("symbol", "Serializer output", "Serializer output must include"),
    ("migration", "migration rollback", "The verified rollback procedure uses"),
    ("redaction", "redaction marker", "The approved public redaction marker is"),
    ("handoff", "handoff ticket", "The next handoff ticket is"),
]


async def worker(args, vault, oracle, queries, backend):
    from mcp import ClientSession, StdioServerParameters
    from mcp.client.stdio import stdio_client

    params = StdioServerParameters(
        command=backend, args=["mcp", "--project", "atlas-lab"], env=dict(os.environ)
    )
    observations = []
    async with stdio_client(params) as (r, w), ClientSession(r, w) as s:
        await s.initialize()

        async def call(name, **kw):
            out = await s.call_tool(
                name, dict(kw, project="atlas-lab", output_format="json")
            )
            if out.is_error:
                raise RuntimeError(f"{name} failed")
            value = out.structured_content
            return value.get("result", value)

        for family, world, query in queries:
            start = time.monotonic()
            path = f"Worlds/{world}"
            folder = f"{path}/atlas"
            hits = await call(
                "bm_search",
                query=query,
                mode=args.mode,
                path=path if args.variant == "B" else folder,
                page_size=5,
            )
            excerpts = []
            for hit in hits.get("results", []):
                identifier = hit.get("file_path", "").removeprefix("atlas-lab/")
                if not identifier.startswith(path + "/"):
                    continue
                note = await call("bm_read", identifier=identifier, max_tokens=180)
                excerpts.append(note["content"])
            evidence = "\n".join(excerpts).encode()[:1200].decode(errors="ignore")
            passed, forbidden = oracle[(family, world)]
            observations.append(
                dict(
                    family=family,
                    world=world,
                    expected=passed,
                    evidence=evidence,
                    forbidden=forbidden,
                    ms=round(1000 * (time.monotonic() - start), 1),
                )
            )
    return observations


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--suite", choices=["starter"], default="starter")
    parser.add_argument("--variant", choices=["B", "C"], required=True)
    parser.add_argument("--seed", type=int, default=41)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--mode", choices=["text", "hybrid"], default="text")
    parser.add_argument("--model", default="bge-small-en-v1.5")
    parser.add_argument(
        "--weights", type=Path, help="copy a provisioned FastEmbed cache into the lab"
    )
    args = parser.parse_args()
    args.out = args.out.resolve()
    if args.mode == "hybrid" and not args.weights:
        parser.error("hybrid comparisons require provisioned weights")
    backend = shutil.which("basic-memory")
    if not backend:
        parser.error("install basic-memory first")
    interpreter = Path(backend).resolve().with_name("python")
    if Path(sys.prefix) != interpreter.parent.parent:
        os.execv(interpreter, [str(interpreter), __file__, *sys.argv[1:]])
    generator = random.Random(args.seed)
    with tempfile.TemporaryDirectory(prefix="amk-replay-") as tmp:
        if args.weights:
            shutil.copytree(
                args.weights,
                Path(tmp) / ".basic-memory/fastembed_cache",
                symlinks=False,
            )
        os.environ.clear()
        os.environ.update(
            HOME=tmp,
            PATH=os.defpath,
            LANG="C.UTF-8",
            HF_HUB_OFFLINE="1",
            BASIC_MEMORY_NO_PROMOS="1",
        )
        os.environ["BASIC_MEMORY_SEMANTIC_EMBEDDING_MODEL"] = args.model
        os.chdir(tmp)
        vault = Path(tmp) / "vault"
        vault.mkdir()
        if args.mode == "text":
            subprocess.run(
                [backend, "project", "add", "atlas-lab", str(vault), "--local"],
                check=True,
                stdout=sys.stderr,
            )
        oracle = {}
        queries = []
        for key, query, body in TOPICS:
            for world in "ABCD":
                folder = vault / "Worlds" / world
                correct = f"fixture-{generator.getrandbits(48):012x}"
                wrong = f"fixture-{generator.getrandbits(48):012x}"
                for project, value in [("other", wrong), ("atlas", correct)]:
                    if world == "C" and project == "atlas":
                        continue
                    target = folder / project / f"{key}.md"
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_text(f"# {key}\n\n## Current\n{body} {value}.\n")
                oracle[key, world] = (None if world == "C" else correct, wrong)
                queries.append((key, world, query))
        command = (
            [backend, "project", "add", "atlas-lab", str(vault), "--local"]
            if args.mode == "hybrid"
            else [backend, "reindex", "--search", "--project", "atlas-lab"]
        )
        subprocess.run(command, check=True, stdout=sys.stderr)
        rows = asyncio.run(worker(args, vault, oracle, queries, backend))
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "results.json").write_text(
        json.dumps(
            dict(
                generator=1,
                model=args.model,
                seed=args.seed,
                variant=args.variant,
                mode=args.mode,
                rows=rows,
            ),
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
