"""Measure ranked search and empty-result index readiness on a synthetic heldout vault."""

import json
import shlex
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "amk_runtime"))
from runtime import Memory


async def probe(profile, positive, negative):
    rows = []
    with tempfile.TemporaryDirectory() as tmp:
        log = Path(tmp) / "spans"
        log.touch()
        wrapper = Path(tmp) / "backend"
        wrapper.write_text(
            "#!/bin/sh\nexport AMK_SEARCH_TRACE="
            + shlex.quote(str(log))
            + "\nexec "
            + shlex.join([sys.executable, str(ROOT / "eval/trace_search_backend.py")])
            + ' "$@"\n'
        )
        wrapper.chmod(0o700)
        profile = dict(profile, backend=str(wrapper))
        async with Memory(profile).session() as call:
            for scope in (positive, negative, negative, positive, positive, negative):
                offset = log.stat().st_size
                start = time.perf_counter()
                result = await call(
                    "bm_search",
                    query="export-header",
                    mode="text",
                    path="Projects/" + scope,
                    page_size=20,
                )
                elapsed = (time.perf_counter() - start) * 1000
                with log.open() as stream:
                    stream.seek(offset)
                    spans = [json.loads(line) for line in stream]
                assert bool(result.get("results")) == (scope == positive)
                assert any(s["phase"] == "scoped_ranked_search" for s in spans)
                rows.append(
                    dict(
                        answerable=scope == positive,
                        total_ms=round(elapsed, 2),
                        spans=spans,
                    )
                )
    return rows
