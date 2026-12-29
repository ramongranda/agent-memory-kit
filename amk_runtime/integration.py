"""Generate isolated per-client setups and inventory local Markdown without changing it."""

from pathlib import Path


def inventory(memory):
    files = memory.legacy_paths()
    recognized = []
    legacy = []
    for name in sorted(files):
        content = (memory.vault / name).read_text()
        (recognized if "<!-- amk:" in content else legacy).append(name)
    return dict(
        status="ok",
        scope=memory.scope,
        managed=recognized,
        legacy=legacy,
        mode="read-only",
    )


async def inspection(mem):
    """Render a fresh human review without creating indexable derived notes."""
    import recipes
    from runtime import KEY, now

    lines = [
        "# Memory review",
        "",
        f"Repository scope `{mem.scope}`",
        "",
        "| Source | State |",
        "|---|---|",
    ]
    stamp = now()
    async with mem.session() as call:
        for path in sorted(mem.legacy_paths()):
            if not path.startswith(mem.root + "/"):
                continue
            name = Path(path).stem
            if not KEY.fullmatch(name):
                continue
            content = mem.checked(path).read_text()
            try:
                if (
                    "<!-- amk:recipe -->" in content
                    and Path(path).parent.name == "Recipes"
                ):
                    result = await recipes.review(mem, name, call=call)
                    status = result["status"]
                elif (
                    "<!-- amk:revision -->" in content
                    and Path(path).parent.as_posix() == mem.root
                ):
                    rows, _ = await mem.read(call, name)
                    result = mem.resolve(rows, name, stamp, stamp)
                    status = result["status"]
                    row = next(
                        (r for r in rows if r["id"] == result.get("revision")), {}
                    )
                    if (
                        row.get("anchors")
                        and mem.fingerprints(row["anchors"]) != row["anchors"]
                    ):
                        status = "stale"
                else:
                    continue
            except (KeyError, TypeError, ValueError):
                status = "invalid"
            lines.append(f"| [{name}](<{path}>) | {status} |")
    return "\n".join(lines)
