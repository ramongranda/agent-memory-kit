"""Measure both historical retrieval implementations against the same open index."""

import importlib.util
import subprocess
import sys
import time
from pathlib import Path

BASELINE = "8047065aa45608da532a465473dc009d322024f4"


async def compare(root, checkout, profile, scopes, call, current, stamp):
    source = subprocess.check_output(
        ["git", "-C", str(checkout), "show", f"{BASELINE}:amk_runtime/runtime.py"]
    )
    path = root / "baseline_runtime.py"
    path.write_bytes(source)
    spec = importlib.util.spec_from_file_location("baseline_runtime", path)
    module = importlib.util.module_from_spec(spec)
    from types import ModuleType
    previous = {}
    try:
        for name in ("sections", "promotion"):
            previous[name] = sys.modules.get(name)
            helper = ModuleType(name)
            src = subprocess.check_output(
                ["git", "-C", str(checkout), "show", f"{BASELINE}:amk_runtime/{name}.py"]
            )
            exec(compile(src, f"baseline_{name}.py", "exec"), helper.__dict__)
            sys.modules[name] = helper
        spec.loader.exec_module(module)
    finally:
        for name, old in previous.items():
            if old is None:
                sys.modules.pop(name, None)
            else:
                sys.modules[name] = old
    rows = []
    for family, worlds in enumerate(scopes):
        for world, (scope, queries) in enumerate(worlds):
            for cut, (valid, known, expected) in enumerate(queries):
                variants = [("baseline", module.Memory), ("current", current)]
                if (family + world + cut) % 2:
                    variants.reverse()
                observation = dict(
                    family=family,
                    world=world,
                    cut=cut,
                    answerable=expected is not None,
                    first=variants[0][0],
                )
                results = {}
                for name, cls in variants:
                    mem = cls(dict(profile, scope=scope))
                    phases = {"search": 0.0, "read": 0.0}

                    async def timed(tool, **kw):
                        start = time.perf_counter()
                        try:
                            return await call(tool, **kw)
                        finally:
                            if tool in ("bm_search", "bm_read"):
                                phases[
                                    {"bm_search": "search", "bm_read": "read"}[tool]
                                ] += (time.perf_counter() - start) * 1000

                    mem.active_session = timed
                    start = time.perf_counter()
                    result = await mem.brief(
                        "export-header", valid_at=stamp(valid), known_at=stamp(known)
                    )
                    elapsed = (time.perf_counter() - start) * 1000
                    texts = [i.get("text") for i in result["items"]]
                    expected_texts = [expected] if expected is not None else []
                    expected_status = "ok" if expected is not None else "empty"
                    if texts != expected_texts or result["status"] != expected_status:
                        raise AssertionError(
                            f"incorrect result in {name}, family {family}, world {world}, cut {cut}"
                        )
                    results[name] = result
                    observation[name] = dict(
                        total=round(elapsed, 3),
                        search=round(phases["search"], 3),
                        read=round(phases["read"], 3),
                    )
                if results["baseline"] != results["current"]:
                    raise AssertionError(
                        f"packet mismatch in family {family}, world {world}, cut {cut}"
                    )
                rows.append(observation)
    return dict(
        baseline=BASELINE,
        candidate=subprocess.check_output(
            ["git", "-C", str(checkout), "rev-parse", "HEAD"], text=True
        ).strip(),
        correct=len(rows),
        cases=len(rows),
        paired_latency_ms=rows,
    )
