"""Scoped local memory over the public Basic Memory stdio API."""

import asyncio
import hashlib
import fcntl
import json
import os
import re
import subprocess
import uuid
from contextlib import asynccontextmanager
from datetime import datetime, timedelta, timezone
from pathlib import Path

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client
import promotion
from sections import neighbours, passage, reference, sections

SECRET = re.compile(
    r"-----BEGIN .*PRIVATE KEY|\b(?:AKIA|ASIA)[A-Z0-9]{16}\b|\b(?:gh[pousr]_|github_pat_|sk-)[\w-]{16,}|(?:password|api[_-]?key|token)\s*[:=]\s*\S+",
    re.I,
)
KEY = re.compile(r"[a-z0-9][a-z0-9._-]{0,95}")
BLOCK = re.compile(r"^<!-- amk:revision -->\n```json\n([^\n]+)\n```$", re.M)


def now():
    return datetime.now(timezone.utc).isoformat()


def encode(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":"))


def git_root(directory):
    return Path(
        subprocess.check_output(
            [
                "git",
                "-C",
                directory,
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir",
            ],
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
    ).resolve()


def decision_path(scope, key):
    if not KEY.fullmatch(key):
        raise ValueError("invalid decision key")
    return f"Projects/{scope}/{key}.md"


class Memory:
    def __init__(self, profile):
        self.p = profile
        self.vault = Path(profile["vault"]).resolve(strict=True)
        self.scope = str(uuid.UUID(profile["scope"]))
        self.active_session = None
        self.root = "Projects/" + self.scope

    def checked(self, relative):
        path = self.vault / relative
        if (
            not relative.startswith(self.root + "/")
            or path.resolve() != path
            or not path.is_relative_to(self.vault)
        ):
            raise ValueError("path outside scope")
        return path

    @asynccontextmanager
    async def session(self):
        if self.active_session is not None:
            yield self.active_session
            return
        listing = json.loads(
            subprocess.check_output(
                [self.p["backend"], "project", "list", "--local", "--json"],
                text=True,
                timeout=30,
            )
        )
        bound = next(
            (x for x in listing["projects"] if x.get("name") == self.p["project"]), {}
        )
        if (
            not bound.get("local_path")
            or Path(bound["local_path"]).expanduser().resolve() != self.vault
            or bound.get("sync")
        ):
            raise ValueError("local project binding changed or synchronization enabled")
        params = StdioServerParameters(
            command=self.p["backend"],
            args=["mcp", "--project", self.p["project"]],
            env={
                **os.environ,
                "HF_HUB_OFFLINE": "1",
                "BASIC_MEMORY_NO_PROMOS": "1",
                "BASIC_MEMORY_SEMANTIC_EMBEDDING_PROVIDER": "fastembed",
                "BASIC_MEMORY_CLOUD_MODE": "false",
            },
        )
        async with stdio_client(params) as (r, w), ClientSession(r, w) as session:
            await session.initialize()
            required = {
                "bm_search",
                "bm_context",
                "bm_read",
                "bm_write",
                "bm_edit",
                "bm_delete",
            }
            self.tools = {t.name for t in (await session.list_tools()).tools}
            if not required.issubset(self.tools):
                raise RuntimeError("Basic Memory does not expose all required tools")

            async def call(name, **args):
                result = await session.call_tool(
                    name, dict(project=self.p["project"], output_format="json", **args)
                )
                if result.is_error:
                    raise RuntimeError(f"{name} rejected request")
                data = result.structured_content
                if isinstance(data, dict) and "result" in data:
                    data = data["result"]
                if not isinstance(data, dict) or data.get("error"):
                    raise RuntimeError(f"{name} unavailable")
                return data

            yield call

    async def read(self, call, key, *, expected_checksum=None):
        path = decision_path(self.scope, key)
        if self.purge_marker(key).exists() or not self.checked(path).is_file():
            return [], None
        note = await call("bm_read", identifier=path)
        if expected_checksum is not None and note["checksum"] != expected_checksum:
            return [], note["checksum"]
        content = note["content"]
        if SECRET.search(content):
            raise ValueError("sensitive source excluded")
        records = [json.loads(m) for m in BLOCK.findall(content)]
        for row in records:
            if "anchors" in row:
                visible = f"## {row['id']}\n{row['text']}\n\n{row['reason']}\n\n<!-- amk:revision -->"
                if visible not in content:
                    raise ValueError("edited revision needs review")
        if not records or any(
            r["scope"] != self.scope or r["key"] != key for r in records
        ):
            raise ValueError("unrecognized note format")
        return records, note["checksum"]

    def resolve(
        self,
        records,
        key,
        valid_at,
        known_at,
        *,
        include_next_start=False,
        range_end=None,
        limit=None,
        resume_at=None,
    ):
        req = dict(
            scope=self.scope,
            key=key,
            valid_at=valid_at,
            known_at=known_at,
            revisions=records,
        )
        if include_next_start:
            req["include_next_start"] = True
        if range_end is not None:
            req["range_end"] = range_end
            req.update(limit=limit, resume_at=resume_at)
        proc = subprocess.run(
            [self.p["resolver"], "timeline" if range_end is not None else "resolve"],
            input=encode(req),
            text=True,
            capture_output=True,
            timeout=5,
        )
        if proc.returncode:
            raise ValueError("invalid decision history or query time")
        return json.loads(proc.stdout)

    def purge_marker(self, key):
        decision_path(self.scope, key)

        identifier = hashlib.sha256(f"{self.scope}/{key}".encode()).hexdigest()
        return Path(self.p["state"]) / ("forgotten-" + identifier)

    @asynccontextmanager
    async def writer(self):
        state = Path(self.p["state"])
        state.mkdir(mode=0o700, parents=True, exist_ok=True)
        realm = hashlib.sha256(str(self.vault).encode()).hexdigest()
        with (state / (realm + ".lock")).open("a") as lock:
            # Waiting asynchronously allows the holder to finish its MCP request.
            while True:
                try:
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    break
                except BlockingIOError:
                    await asyncio.sleep(0.05)
            yield

    async def forget(self, key, checksum, apply):
        async with self.writer(), self.session() as call:
            marker = self.purge_marker(key)
            path = decision_path(self.scope, key)
            if not self.checked(path).is_file():
                return {"status": "deleted" if marker.exists() else "empty"}
            note = await call("bm_read", identifier=path)
            if note["checksum"] != checksum:
                return {"status": "stale", "checksum": note["checksum"]}
            dependents = []
            folder = self.checked(self.root + "/Recipes/index.md").parent
            for entry in sorted(folder.glob("*.md")):
                identifier = entry.relative_to(self.vault).as_posix()
                self.checked(identifier)
                recipe = await call("bm_read", identifier=identifier)
                match = re.search(
                    r"^<!-- amk:recipe -->\n```json\n([^\n]+)\n```$",
                    recipe["content"],
                    re.M,
                )
                if match and any(
                    e["key"] == key for e in json.loads(match[1])["evidence"]
                ):
                    dependents.append((identifier, recipe["checksum"]))
            publications = list(promotion.dependents(self, path))
            for manifest, data in publications:
                if manifest.suffix != ".json":
                    continue
                public = promotion.public_path(self, Path(data["path"]).stem)
                if (self.vault / public).is_file():
                    public_note = await call("bm_read", identifier=public)
                    dependents.append((public, public_note["checksum"]))
            if not apply:
                return {
                    "status": "preview",
                    "revisions": len(BLOCK.findall(note["content"])),
                    "dependent_recipes": sum(
                        p.startswith(self.root + "/") for p, _ in dependents
                    ),
                    "dependent_publications": len(publications),
                    "checksum": checksum,
                }
            marker.touch(mode=0o600)
            for identifier, version in dependents:
                await call(
                    "bm_delete", identifier=identifier, expected_checksum=version
                )
            for manifest, _ in publications:
                manifest.unlink(missing_ok=True)
            await call("bm_delete", identifier=path, expected_checksum=checksum)
            return {"status": "deleted"}

    def changed_paths(self):
        worktree = Path(self.p["worktree"])
        if not (worktree / ".git").exists() or not self.p.get("worktree_anchors", True):
            return set()
        result = subprocess.run(
            [
                "git",
                "--no-optional-locks",
                "-C",
                str(worktree),
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=normal",
            ],
            capture_output=True,
            timeout=5,
        )
        if result.returncode:
            return set()
        items = iter(result.stdout.split(b"\0"))
        names = set()
        for item in items:
            if len(item) < 4:
                continue
            names.add(os.fsdecode(item[3:]))
            if b"R" in item[:2] or b"C" in item[:2]:
                names.add(os.fsdecode(next(items, b"")))
            if len(names) >= 64:
                break
        return names

    def fingerprints(self, files):
        root = Path(self.p["worktree"])
        result = {}
        for name in files:
            path = root / name
            if path.resolve() != path or not path.is_relative_to(root):
                raise ValueError("invalid file anchor")
            if path.is_file():
                with path.open("rb") as stream:
                    result[name] = hashlib.file_digest(stream, "sha256").hexdigest()
            else:
                result[name] = None
        return result

    def _active_ids(self, rows, key, revision):
        result = self.resolve(
            rows, key, revision["valid_from"], revision["recorded_at"]
        )
        if result["status"] == "ok":
            return {result["revision"]}
        return set(result.get("revisions", []))

    async def regressions(self, key=None):
        rows_checked = 0
        details = []
        paths = (
            [decision_path(self.scope, key)]
            if key is not None
            else sorted(self.legacy_paths())
        )
        found = False
        async with self.session() as call:
            for path in paths:
                if Path(path).parent.as_posix() != self.root:
                    continue
                note = self.checked(path)
                if (
                    not note.is_file()
                    or "<!-- amk:revision -->" not in note.read_text()
                ):
                    continue
                note_key = Path(path).stem
                rows, _ = await self.read(call, note_key)
                found = found or bool(rows)
                recorded_at = {r["id"]: r["recorded_at"] for r in rows}
                for row in rows:
                    resolution = row.get("resolution", False)
                    if not row.get("supersedes") and not resolution:
                        continue
                    rows_checked += 1
                    active = self._active_ids(rows, note_key, row)
                    reason = None
                    if resolution:
                        before = self._active_ids(
                            [r for r in rows if r is not row], note_key, row
                        )
                        parents = set(row.get("supersedes", []))
                        reviewed = set(row.get("reviewed_revisions", parents))
                        expected = (before - reviewed) | {row["id"]}
                        if len(reviewed) < 2 or not reviewed.issubset(before):
                            reason = "invalid_reviewed_revisions"
                        elif reviewed != parents:
                            reason = "supersession_mismatch"
                    else:
                        # Concurrent peers are visible at the same knowledge cutoff.
                        expected = {
                            id_
                            for id_ in active
                            if recorded_at[id_] == row["recorded_at"]
                        } | {row["id"]}
                    if active != expected or reason:
                        details.append(
                            dict(
                                key=note_key,
                                revision=row["id"],
                                reason=reason or "active_revisions_mismatch",
                                missing=sorted(expected - active),
                                unexpected=sorted(active - expected),
                            )
                        )
        status = "empty" if key is not None and not found else "pass"
        return dict(
            status="fail" if details else status,
            checked=rows_checked,
            failures=[entry["revision"] for entry in details],
            failure_details=details,
        )

    async def record(
        self,
        key,
        text,
        reason,
        source,
        op,
        base=None,
        effective=None,
        kind="decision",
        files=(),
        workflow=None,
    ):
        if workflow is not None:
            import patterns

            patterns.validate(workflow)
            if (
                kind != "observation"
                or not files
                or not isinstance(files, (list, tuple))
            ):
                raise ValueError("workflow observations require existing file anchors")
        return await self._append(
            key,
            text,
            reason,
            source,
            op,
            base,
            effective,
            kind,
            files,
            workflow=workflow,
        )

    async def resolve_conflict(
        self,
        key,
        revisions,
        checksum,
        text,
        reason,
        source,
        op,
        files=(),
        effective=None,
    ):
        if (
            not isinstance(revisions, list)
            or len(revisions) < 2
            or not all(isinstance(value, str) and value for value in revisions)
            or len(set(revisions)) != len(revisions)
            or not isinstance(checksum, str)
            or not checksum
        ):
            raise ValueError(
                "distinct reviewed revisions and a comparison checksum required"
            )
        return await self._append(
            key,
            text,
            reason,
            source,
            op,
            checksum,
            effective,
            "decision",
            files,
            sorted(revisions),
        )

    async def _append(
        self,
        key,
        text,
        reason,
        source,
        op,
        base,
        effective,
        kind,
        files,
        reviewed=None,
        workflow=None,
    ):
        op = str(uuid.UUID(op))
        path = decision_path(self.scope, key)
        self.checked(path)
        fields = [text, reason, source, *files]
        if (
            kind not in {"decision", "preference", "recipe", "handoff", "observation"}
            or any(
                not isinstance(s, str)
                or not s.strip()
                or len(s) > 2048
                or SECRET.search(s)
                or "\n" in s
                or "<!--" in s
                for s in fields
            )
            or len(files) > 16
        ):
            raise ValueError("unsupported or sensitive input")
        if any(Path(f).is_absolute() or ".." in Path(f).parts for f in files):
            raise ValueError("invalid file anchor")
        if effective is not None and (
            not isinstance(effective, str)
            or datetime.fromisoformat(effective).tzinfo is None
        ):
            raise ValueError("effective timestamp needs timezone")
        async with self.writer():
            if self.purge_marker(key).exists():
                return {"status": "forgotten"}
            async with self.session() as call:
                records, checksum = await self.read(call, key)
                payload = dict(
                    text=text,
                    reason=reason,
                    source=source,
                    kind=kind,
                    files=list(files),
                )
                if workflow is not None:
                    payload["workflow"] = workflow
                for r in records:
                    if r["id"] == op:
                        same = (
                            all(r.get(k) == v for k, v in payload.items())
                            and r.get("workflow") == workflow
                            and r.get("effective_input") == effective
                            and (r["supersedes"] if r.get("resolution") else None)
                            == reviewed
                        )
                        return {
                            "status": "unchanged" if same else "conflict",
                            "checksum": checksum,
                        }
                if checksum != base:
                    return {
                        "status": "stale" if reviewed else "conflict",
                        "checksum": checksum,
                    }
                stamp = now()
                valid_from = effective or stamp
                parents = reviewed or []
                valid_to = (
                    datetime.fromisoformat(stamp)
                    + timedelta(days=self.p.get("handoff_days", 14))
                    if kind == "handoff"
                    else None
                )
                end = valid_to.isoformat() if valid_to else None
                if records:
                    if effective and not reviewed:
                        current = self.resolve(records, key, stamp, stamp)
                        if current["status"] == "conflict":
                            return {**current, "checksum": checksum}
                    target = self.resolve(
                        records, key, valid_from, stamp, include_next_start=True
                    )
                    competing = target.get("revisions", [])
                    if reviewed:
                        if not set(reviewed).issubset(competing):
                            return {"status": "stale", "checksum": checksum}
                    elif competing:
                        return {
                            "status": "conflict",
                            "revisions": competing,
                            "checksum": checksum,
                        }
                    elif target["status"] == "ok":
                        parents = [target["revision"]]
                    # Stop at the next scheduled start so a later plan retains its precedence.
                    if "next_start" not in target:
                        raise ValueError("update the configured temporal resolver")
                    boundary = target["next_start"]
                    if boundary and (
                        valid_to is None or datetime.fromisoformat(boundary) < valid_to
                    ):
                        end = boundary
                rev = dict(
                    payload,
                    id=op,
                    scope=self.scope,
                    key=key,
                    recorded_at=stamp,
                    anchors=self.fingerprints(files),
                    effective_input=effective,
                    valid_from=valid_from,
                    valid_to=end,
                    supersedes=parents,
                )
                if workflow is not None and not all(rev["anchors"].values()):
                    raise ValueError("missing workflow anchor")
                if reviewed:
                    rev["resolution"] = True
                    rev["reviewed_revisions"] = reviewed
                self.resolve([*records, rev], key, rev["valid_from"], stamp)
                section = f"\n## {op}\n{text}\n\n{reason}\n\n<!-- amk:revision -->\n```json\n{encode(rev)}\n```\n"
                if checksum:
                    try:
                        await call(
                            "bm_edit",
                            identifier=path,
                            command="append",
                            content=section,
                            expected_checksum=checksum,
                        )
                    except RuntimeError:
                        if not reviewed:
                            raise
                        latest, updated = await self.read(call, key)
                        if rev in latest:
                            return {"status": "unchanged", "checksum": updated}
                        if updated != checksum:
                            return {"status": "stale", "checksum": updated}
                        raise
                else:
                    await call(
                        "bm_write",
                        identifier=path,
                        title=key,
                        content=f"# {key}\n{section}",
                        overwrite=False,
                    )
                stored, updated = await self.read(call, key)
                if rev not in stored:
                    return {"status": "conflict", "checksum": updated}
                result = {
                    "status": "updated" if checksum else "created",
                    "checksum": updated,
                    "revision": op,
                }
                if workflow is not None and workflow["outcome"] == "verified":
                    import patterns

                    try:
                        for candidate in await patterns.scan(self, call, trigger=(key, op)):
                            if (
                                key in candidate["keys"]
                                and candidate["support"] == patterns.MIN_SOURCES
                            ):
                                result["skill_proposal"] = candidate
                    except (ValueError, RuntimeError, OSError, KeyError, TypeError):
                        # Recording already committed. Do not retry the write for a failed scan.
                        result["pattern_status"] = "unavailable"
                return result

    def legacy_paths(self):
        folder = self.checked(self.root + "/index.md").parent
        paths = {
            p.relative_to(self.vault).as_posix()
            for p in folder.rglob("*.md")
            if p.resolve() == p and p.is_file()
        }
        paths = {
            name
            for name in paths
            if Path(name).parent.as_posix() != self.root
            or not KEY.fullmatch(Path(name).stem)
            or not self.purge_marker(Path(name).stem).exists()
        }
        for name in self.p.get("shared_notes", []):
            path = self.vault / name
            if (
                Path(name).parts[:1] == ("Global",)
                and path.resolve() == path
                and path.is_file()
                and path.suffix == ".md"
                and promotion.visible(self, name)
            ):
                paths.add(name)
        return paths

    async def expand_note(self, ref, checksum):
        async with self.session() as call:
            for path in self.legacy_paths():
                base, _, suffix = ref.partition("@")
                if reference(path) != base:
                    continue
                note = await call("bm_read", identifier=path)
                if note["checksum"] != checksum or "<!-- amk:" in note["content"]:
                    return {"status": "stale"}
                if SECRET.search(note["content"]):
                    return {"status": "rejected"}
                content = note["content"]
                if suffix:
                    if not suffix.isdecimal():
                        return {"status": "empty"}
                    line = int(suffix)
                    content = next(
                        (
                            body
                            for _, start, body in sections(content)
                            if start <= line < start + len(body.splitlines())
                        ),
                        "",
                    )
                    if not content:
                        return {"status": "empty"}
                return {
                    "status": "ok",
                    "path": path,
                    "content": content[:2400],
                    "checksum": checksum,
                }
        return {"status": "empty"}

    def history_possible(self, paths):
        # Only immediate children of the scope can supply managed revisions.
        # Bound local I/O; uncertainty always takes the ordinary backend path.
        candidates = [p for p in paths if Path(p).parent.as_posix() == self.root]
        if len(candidates) > 256:
            return True
        remaining = 512 * 1024
        try:
            for name in candidates:
                path = self.checked(name)
                size = path.stat().st_size
                if size > remaining:
                    return True
                with path.open("rb") as stream:
                    content = stream.read(remaining + 1)
                remaining -= len(content)
                if remaining < 0 or b"<!-- amk:" in content:
                    return True
        except (OSError, ValueError):
            return True
        return False

    async def brief(self, task, files=(), budget=1200, valid_at=None, known_at=None):
        if len(task) > 4096 or SECRET.search(task) or len(files) > 64:
            raise ValueError("unsupported or sensitive query")
        if not task.strip() or not 128 <= budget <= 1200:
            raise ValueError("nonempty query and budget 128..1200 required")
        historical = valid_at is not None or known_at is not None
        files = set(files) | (set() if historical else self.changed_paths())
        valid_at, known_at = valid_at or now(), known_at or now()
        async with self.session() as call:
            mode = self.p.get("mode", "text")
            degraded = []
            paths = self.legacy_paths()
            if (
                mode == "text"
                and not files
                and (not paths or (historical and not self.history_possible(paths)))
            ):
                return dict(
                    status="empty",
                    items=[],
                    conflicts=[],
                    mode=mode,
                    degraded=[],
                    empty_reason="no_match" if paths else "scope_empty",
                )
            try:
                result = await call(
                    "bm_search", query=task, path=self.root, mode=mode, page_size=20
                )
            except RuntimeError:
                if mode != "hybrid":
                    raise
                mode = "text"
                degraded.append("semantic")
                result = await call(
                    "bm_search", query=task, path=self.root, mode=mode, page_size=20
                )
            legacy_candidates = []
            ranks = {}
            for hit in result.get("results", []):
                path = hit.get("file_path", "").removeprefix(self.p["project"] + "/")
                if path not in paths:
                    continue
                legacy_candidates.append(path)
                if Path(path).parent.as_posix() == self.root:
                    ranks.setdefault(Path(path).stem, len(ranks) + 1)
            legacy_candidates.extend(
                p for p in sorted(paths) if p.startswith("Global/")
            )
            legacy_items = []
            seen = set()
            seeds = set(legacy_candidates[:3])
            depth = {p: 0 for p in seeds}
            limit = (
                self.p.get("graph_hops", 1)
                if re.search(r"\b(and|with|junto|con|y)\b", task, re.I)
                else 1
            )
            for path in legacy_candidates:
                if path in seen or len(seen) >= 30:
                    continue
                seen.add(path)
                raw = await call("bm_read", identifier=path)
                body = raw["content"]
                if "<!-- amk:recipe -->" in body:
                    continue
                if "<!-- amk:revision -->" in body:
                    continue
                if Path(path).parent.as_posix() == self.root:
                    ranks.pop(Path(path).stem, None)
                if SECRET.search(body) or historical:
                    continue
                selected = passage(
                    body, task, require_overlap=path.startswith("Global/")
                )
                if selected:
                    legacy_items.append(
                        (
                            1 / (60 + len(seen)),
                            dict(
                                **selected,
                                path=path,
                                ref=f"{reference(path)}@{selected['line']}",
                                checksum=raw["checksum"],
                                kind="legacy",
                            ),
                        )
                    )
                if self.p.get("graph") and depth.get(path, limit) < limit:
                    for target in neighbours(body, path, paths):
                        if target not in depth and len(depth) < 30:
                            depth[target] = depth[path] + 1
                            legacy_candidates.append(target)
            candidates = set(ranks)
            if files:
                folder = self.checked(self.root + "/index.md").parent
                candidates.update(
                    p.stem
                    for p in folder.glob("*.md")
                    if p.resolve() == p and "<!-- amk:revision -->" in p.read_text()
                )
            items = legacy_items
            conflicts = {}
            for key in sorted(candidates):
                if not KEY.fullmatch(key):
                    continue
                try:
                    rows, checksum = await self.read(call, key)
                    resolved = self.resolve(rows, key, valid_at, known_at)
                except (KeyError, TypeError, ValueError):
                    if "invalid-source" not in degraded:
                        degraded.append("invalid-source")
                    continue
                if resolved["status"] == "conflict" and key in ranks:
                    conflicts[key] = dict(
                        reason="competing_revisions",
                        revisions=resolved["revisions"],
                        checksum=checksum,
                    )
                if resolved["status"] != "ok":
                    continue
                row = next(r for r in rows if r["id"] == resolved["revision"])
                anchor = bool(files.intersection(row["files"]))
                if not anchor and key not in ranks:
                    continue
                anchors = row.get("anchors") or {}
                if anchors:
                    current = self.fingerprints(anchors)
                    changed = sorted(
                        name for name in anchors if anchors[name] != current[name]
                    )
                    if changed:
                        conflicts[key] = dict(reason="changed_files", files=changed)
                        continue
                score = (1 / (60 + ranks[key]) if key in ranks else 0) + (
                    1 / 61 if anchor else 0
                )
                items.append(
                    (
                        score,
                        dict(
                            key=key,
                            text=row["text"],
                            reason=row["reason"],
                            source=row["source"],
                            revision=row["id"],
                            checksum=checksum,
                            path=decision_path(self.scope, key),
                        ),
                    )
                )
            answer = dict(
                status="empty", items=[], conflicts=[], mode=mode, degraded=degraded
            )
            for key in conflicts:
                if (
                    len(
                        encode(
                            dict(
                                answer,
                                status="conflict",
                                conflicts=[*answer["conflicts"], key],
                            )
                        ).encode()
                    )
                    <= budget
                ):
                    answer["conflicts"].append(key)
                answer["status"] = "conflict"
            for _, item in sorted(
                items, key=lambda v: (-v[0], v[1].get("key", v[1]["path"]))
            ):
                trial = dict(
                    answer,
                    status="conflict" if conflicts else "ok",
                    items=[*answer["items"], item],
                )
                if len(encode(trial).encode()) <= budget:
                    answer = trial
                if len(answer["items"]) == 5:
                    break
            for key in answer["conflicts"]:
                details = {**answer.get("conflict_details", {}), key: conflicts[key]}
                trial = dict(answer, conflict_details=details)
                if len(encode(trial).encode()) <= budget:
                    answer = trial
            if answer["status"] == "empty":
                if items:
                    answer["empty_reason"] = "budget"
                else:
                    answer["empty_reason"] = "no_match" if paths else "scope_empty"
            return answer
