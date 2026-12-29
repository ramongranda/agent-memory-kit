"""Exercise the installed backend and scoped CLI in a disposable git checkout."""

import json
import shutil
import subprocess
import tempfile
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
backend = Path(shutil.which("basic-memory")).absolute()
python = backend.resolve().with_name("python")
with tempfile.TemporaryDirectory(prefix="amk-runtime-") as tmp:
    repo = Path(tmp) / "repo"
    repo.mkdir()
    vault = Path(tmp) / "vault"
    vault.mkdir()
    env = dict(
        HOME=tmp,
        PATH=str(backend.parent) + ":/usr/bin:/bin",
        LANG="C.UTF-8",
        HF_HUB_OFFLINE="1",
        BASIC_MEMORY_NO_PROMOS="1",
        AMK_RESOLVER=str(ROOT / "target/debug/amk"),
    )

    def run(command, data=None):
        return subprocess.run(
            command,
            env=env,
            cwd=repo,
            check=True,
            input=json.dumps(data),
            capture_output=True,
            text=True,
            timeout=90,
        ).stdout

    def cli(action, payload=None):
        try:
            return json.loads(
                run([python, ROOT / "amk_runtime/app.py", action], payload)
            )
        except subprocess.CalledProcessError as e:
            raise RuntimeError(e.stderr[-4000:]) from e

    run(["git", "init", "-q"])
    run([backend, "project", "add", "atlas-lab", str(vault), "--local"])
    binding = json.loads(
        run([python, ROOT / "amk_runtime/app.py", "bind", "--project", "atlas-lab"])
    )
    assert cli("doctor")["status"] == "ok"
    original = dict(
        key="header",
        text="Use AtlasOld",
        reason="Legacy consumer",
        source="fixture:01",
        op=str(uuid.uuid4()),
        files=["export.rs"],
    )
    created = cli("record", original)
    assert created["status"] == "created"
    assert cli("record", original)["status"] == "unchanged"
    item = cli("brief", dict(task="header"))["items"][0]
    assert item["text"] == original["text"]
    changed = dict(
        original, text="Use AtlasNew", op=str(uuid.uuid4()), base=item["checksum"]
    )
    assert cli("record", changed)["status"] == "updated"
    assert cli("record", dict(changed, op=str(uuid.uuid4())))["status"] == "conflict"
    assert (
        cli("expand", {k: item[k] for k in ("key", "revision", "checksum")})["status"]
        == "stale"
    )
    updated = cli("brief", dict(task="header"))["items"][0]
    assert updated["text"] == changed["text"]
    assert cli("regressions")["checked"] == 1
    (repo / "export.rs").write_text("changed")
    assert cli("brief", dict(task="header"))["status"] == "conflict"
    remove = dict(key=item["key"], checksum=updated["checksum"])
    assert cli("forget", remove)["status"] == "preview"
    assert cli("forget", dict(remove, apply=True))["status"] == "deleted"
    assert cli("record", original)["status"] == "forgotten"
    assert not cli("brief", dict(task="header"))["items"]
    run([python, ROOT / "eval/mcp_client.py"])
    recipe = dict(
        name="export-fix",
        keys=["mcp-contract", "mcp-fix"],
        counterexample="When the exporter is disabled",
    )
    assert cli("propose", recipe)["status"] == "proposed"
    assert cli("recipe", dict(name="export-fix"))["status"] == "review"
    source = cli("review", dict(key="mcp-fix"))
    cli("forget", dict(key="mcp-fix", checksum=source["checksum"], apply=True))
    assert cli("recipe", dict(name="export-fix"))["status"] == "empty"
    print(
        "PASS isolated scoped recording, recall, retries, corrections, stale expansion and deletion"
    )
