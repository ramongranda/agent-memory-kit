"""CLI and MCP entry points for the local memory profile."""

import argparse
import asyncio
import hashlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

import patterns
import promotion
import recipes
from integration import inspection, inventory
from runtime import Memory, encode, git_root, now


def config_dir():
    return (
        Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))
        / "agent-memory-kit"
    )


def profile_path(root):
    name = hashlib.sha256(os.fsencode(root)).hexdigest() + ".json"
    return config_dir() / "profiles" / name


async def dispatch(mem, command, args):
    if command == "regressions":
        return await mem.regressions(**args)
    if command == "propose":
        return await recipes.propose(mem, **args)
    if command == "recipe":
        return await recipes.review(mem, **args)
    if command == "expand" and "ref" in args:
        return await mem.expand_note(args["ref"], args["checksum"])
    if command == "brief":
        return await mem.brief(**args)
    if command == "forget":
        return await mem.forget(
            args["key"], args["checksum"], args.get("apply") is True
        )
    key = args["key"]
    async with mem.session() as call:
        cursor = args.get("cursor") if command == "timeline" else None
        expected = cursor.get("checksum") if isinstance(cursor, dict) else None
        rows, checksum = await mem.read(call, key, expected_checksum=expected)
        if command == "timeline":
            start, end = args.get("start"), args.get("end")
            if not isinstance(start, str) or not isinstance(end, str):
                raise ValueError("timeline requires start and end timestamps")
            limit = args.get("limit")
            known_at = args.get("known_at")
            query = dict(scope=mem.scope, key=key, start=start, end=end)
            resume_at = None
            if cursor is not None:
                if (
                    not isinstance(cursor, dict)
                    or any(cursor.get(k) != v for k, v in query.items())
                    or not isinstance(cursor.get("known_at"), str)
                    or not isinstance(cursor.get("resume_at"), str)
                    or not isinstance(cursor.get("checksum"), str)
                    or type(cursor.get("limit")) is not int
                    or (known_at is not None and known_at != cursor["known_at"])
                ):
                    raise ValueError("cursor does not match timeline query")
                if cursor["checksum"] != checksum:
                    return dict(status="stale", checksum=checksum)
                known_at = cursor["known_at"]
                resume_at = cursor["resume_at"]
                if limit is None:
                    limit = cursor["limit"]
            if limit is not None and (
                type(limit) is not int or not 1 <= limit <= 2**31 - 1
            ):
                raise ValueError("limit must be a positive 32-bit integer")
            known_at = known_at or now()
            result = mem.resolve(
                rows,
                key,
                start,
                known_at,
                range_end=end,
                limit=limit,
                resume_at=resume_at,
            )
            if limit is not None:
                if "next_start" not in result:
                    raise ValueError("update the configured temporal resolver")
                next_start = result.pop("next_start")
                result["next_cursor"] = (
                    dict(
                        **query,
                        known_at=known_at,
                        checksum=checksum,
                        limit=limit,
                        resume_at=next_start,
                    )
                    if next_start
                    else None
                )
            return dict(
                status="ok", key=key, checksum=checksum, known_at=known_at, **result
            )
        if not rows:
            return dict(status="empty")
        if checksum != args.get("checksum"):
            return dict(status="stale", checksum=checksum)
        if command == "expand":
            resolved = mem.resolve(
                rows, key, args.get("valid_at") or now(), args.get("known_at") or now()
            )
            if resolved.get("revision") != args["revision"]:
                return dict(status="stale")
            row = next(r for r in rows if r["id"] == resolved["revision"])
            if (
                row.get("anchors")
                and mem.fingerprints(row["anchors"]) != row["anchors"]
            ):
                return {"status": "stale"}
            return dict(status="ok", revision=row, checksum=checksum)
    raise ValueError("unknown command")


async def memory_worker(mem):
    async with mem.session() as call:
        mem.active_session = call
        while line := await asyncio.to_thread(sys.stdin.readline):
            try:
                request = json.loads(line)
                action = request["action"]
                arguments = request["arguments"]
                if action == "brief" and arguments.get("files") is None:
                    arguments["files"] = []
                if action == "patterns":
                    result = await patterns.discover(mem)
                elif action == "workflow-candidate":
                    key = arguments["key"]
                    candidates = await patterns.scan(mem, call, trigger=(key, arguments["op"]))
                    result = next((candidate for candidate in candidates
                                   if key in candidate["keys"] and candidate["support"] == patterns.MIN_SOURCES), None)
                else:
                    result = await dispatch(mem, action, arguments)
                response = {"result": result}
            except (KeyError, TypeError, ValueError, RuntimeError, OSError, subprocess.SubprocessError):
                response = {"error": "memory operation rejected"}
            print(encode(response), flush=True)


def main():
    # Keep direct script invocations compatible while native commands move to Rust.
    args = sys.argv[1:]
    if args[:1] == ["--repo"]:
        args = args[2:]
    elif args and args[0].startswith("--repo="):
        args = args[1:]
    native = ("bind", "credentials", "doctor", "pilot", "client-profile", "mcp", "record", "resolve-conflict", "review", "compare")
    if args and args[0] in native:
        launcher = shutil.which("amk")
        if not launcher:
            raise RuntimeError("install the Rust runtime first")
        os.execv(launcher, [launcher, *sys.argv[1:]])
    parser = argparse.ArgumentParser(prog="amk")
    parser.add_argument("--repo", default=".")
    sub = parser.add_subparsers(dest="command", required=True)
    web = sub.add_parser(
        "web-handoff",
        help="verify a two-way handoff using browser-authenticated pilot profiles",
    )
    web.add_argument(
        "--profiles", type=Path, default=config_dir() / "field-trial-with-handoff"
    )
    for name in native:
        sub.add_parser(name)
    sub.add_parser("stage-global")
    pub = sub.add_parser("publish-global")
    pub.add_argument("draft")
    sub.add_parser("memory-worker")
    sub.add_parser("patterns")
    sub.add_parser("draft-skill").add_argument("pin")
    sub.add_parser("regressions").add_argument(
        "--key", help="check only this decision key"
    )
    for action in (
        "inventory",
        "inspect",
        "brief",
        "expand",
        "timeline",
        "forget",
        "propose",
        "recipe",
    ):
        sub.add_parser(action)
    args = parser.parse_args()
    if args.command == "web-handoff":
        runner = Path(__file__).with_name("hosted-handoff.py")
        os.execv(
            sys.executable,
            [sys.executable, "-I", str(runner), "--web-profiles", str(args.profiles)],
        )
    root = git_root(args.repo)
    profile = json.loads(profile_path(root).read_text())
    if profile["root"] != str(root):
        raise ValueError("profile root mismatch")
    profile["worktree"] = subprocess.check_output(
        ["git", "-C", args.repo, "rev-parse", "--show-toplevel"], text=True
    ).strip()
    mem = Memory(profile)
    if args.command == "stage-global":
        data = json.load(sys.stdin)
        other_root = git_root(data.pop("other_repo"))
        other_profile = json.loads(profile_path(other_root).read_text())
        if other_profile["root"] != str(other_root):
            raise ValueError("profile root mismatch")
        print(encode(asyncio.run(promotion.stage(mem, Memory(other_profile), **data))))
    elif args.command == "publish-global":
        draft = promotion.draft_file(mem, args.draft)
        approved = json.loads(draft.read_text())
        if not sys.stdin.isatty():
            raise ValueError("interactive human review required")
        print(approved["path"], approved["summary"], sep="\n")
        if input("Type the publication path to confirm: ") == approved["path"]:
            print(encode(asyncio.run(promotion.publish(mem, draft, approved))))
        else:
            print(encode(dict(status="cancelled")))
    elif args.command == "inspect":
        print(asyncio.run(inspection(mem)))
    elif args.command == "inventory":
        print(encode(inventory(mem)))
    elif args.command == "memory-worker":
        asyncio.run(memory_worker(mem))
    elif args.command == "patterns":
        print(encode(asyncio.run(patterns.discover(mem))))
    elif args.command == "draft-skill":
        print(encode(asyncio.run(patterns.draft(mem, args.pin))))
    elif args.command == "regressions":
        print(encode(asyncio.run(mem.regressions(key=args.key))))
    else:
        payload = json.load(sys.stdin)
        print(encode(asyncio.run(dispatch(mem, args.command, payload))))


if __name__ == "__main__":
    try:
        main()
    except (
        OSError,
        ValueError,
        RuntimeError,
        subprocess.SubprocessError,
        ExceptionGroup,
    ) as error:
        print(
            encode(dict(status="unavailable", error=type(error).__name__)),
            file=sys.stderr,
        )
        sys.exit(1)
