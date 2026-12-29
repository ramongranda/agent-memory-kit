"""Publish a synthetic two-repository generalization with an isolated review terminal."""

import json
import os
import pty
import subprocess
import tempfile
import uuid
from pathlib import Path

with tempfile.TemporaryDirectory(prefix="amk-publication-") as tmp:
    home = Path(tmp)
    vault = home / "vault"
    vault.mkdir()
    env = dict(
        HOME=tmp,
        PATH=os.environ["PATH"],
        LANG="C.UTF-8",
        HF_HUB_OFFLINE="1",
        BASIC_MEMORY_NO_PROMOS="1",
    )

    def run(repo, *cmd, payload=None):
        proc = subprocess.run(
            cmd,
            cwd=repo,
            env=env,
            input=json.dumps(payload),
            text=True,
            capture_output=True,
            timeout=100,
        )
        if proc.returncode:
            raise RuntimeError(proc.stderr[-1500:] + proc.stdout[-1500:])
        return proc.stdout

    def amk(repo, *cmd, **params):
        return json.loads(run(repo, "amk", *cmd, payload=params))

    run(home, "basic-memory", "project", "add", "atlas-lab", str(vault), "--local")
    path = "Global/Reviewed/compiler-guide.md"
    repos = [home / "first", home / "second"]
    for i, repo in enumerate(repos):
        repo.mkdir()
        run(repo, "git", "init", "-q")
        amk(repo, "bind", "--project", "atlas-lab", "--share", path)
        recorded = amk(
            repo,
            "record",
            key=f"private-{i}",
            text="Fixture detail",
            reason="Validated test",
            source=f"private-result-{i}",
            op=str(uuid.uuid4()),
        )
        assert recorded["status"] == "created"
    first, second = repos
    summary = "Rebuild the compiler cache after upgrading the toolchain."
    staged = amk(
        first,
        "stage-global",
        slug="compiler-guide",
        other_repo=str(second),
        keys=["private-0", "private-1"],
        summary=summary,
    )
    assert staged["status"] == "pending" and not (vault / path).exists()
    master, slave = pty.openpty()
    try:
        proc = subprocess.Popen(
            ["amk", "publish-global", staged["id"]],
            cwd=first,
            env=env,
            stdin=slave,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        os.write(master, (path + "\n").encode())
        stdout, stderr = proc.communicate(timeout=90)
        assert proc.returncode == 0 and '"published"' in stdout, (stdout, stderr)
    finally:
        os.close(slave)
        os.close(master)
    assert "private-" not in (vault / path).read_text()
    assert any(
        i.get("path") == path for i in amk(first, "brief", task="compiler")["items"]
    )
    current = amk(second, "review", key="private-1")
    assert (
        amk(
            second, "forget", key="private-1", checksum=current["checksum"], apply=True
        )["status"]
        == "deleted"
    )
    assert not (vault / path).exists()
    assert not amk(first, "brief", task="compiler")["items"]
    print("PASS private staging, explicit global publication and derived purge")
