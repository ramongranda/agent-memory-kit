"""Instrument Basic Memory 1.1.0 inside a disposable MCP server, without logging queries."""

import json
import os
import sys
import time
from functools import wraps
from pathlib import Path


def timed(phase, function):
    @wraps(function)
    async def wrapper(*args, **kwargs):
        start = time.perf_counter()
        try:
            return await function(*args, **kwargs)
        finally:
            elapsed = (time.perf_counter() - start) * 1000
            with Path(os.environ["AMK_SEARCH_TRACE"]).open("a") as stream:
                print(
                    json.dumps({"phase": phase, "ms": round(elapsed, 2)}), file=stream
                )

    return wrapper


if __name__ == "__main__":
    if sys.argv[1:2] == ["mcp"]:
        from basic_memory.mcp.tools import ranked_search

        ranked_search.SearchClient.search = timed(
            "scoped_ranked_search", ranked_search.SearchClient.search
        )
        ranked_search.project_index_required = timed(
            "empty_result_readiness", ranked_search.project_index_required
        )
    from basic_memory.cli.main import app

    app()
