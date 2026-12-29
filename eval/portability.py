"""Create or restore a synthetic, portable memory fixture on separate Ubuntu hosts."""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import uuid
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("phase", choices=["seed", "restore"])
    parser.add_argument("bundle", type=Path)
    args = parser.parse_args()
    bundle = args.bundle.resolve()
    scope = "549f0d26-39e1-4abd-a29f-362ca1132f08"
    with tempfile.TemporaryDirectory(prefix="amk-transfer-") as tmp:
        home = Path(tmp)
        repo = home / "repo"
        repo.mkdir()
        vault = home / "vault"
        vault.mkdir()
        state = home / ".config/agent-memory-kit/state"
        env = dict(
            HOME=tmp,
            PATH=os.environ["PATH"],
            LANG="C.UTF-8",
            HF_HUB_OFFLINE="1",
            BASIC_MEMORY_NO_PROMOS="1",
        )

        def run(*cmd, payload=None):
            result = subprocess.run(
                cmd,
                check=False,
                cwd=repo,
                env=env,
                input=json.dumps(payload),
                capture_output=True,
                text=True,
                timeout=100,
            )
            if result.returncode:
                raise RuntimeError(result.stderr[-2000:] + result.stdout[-2000:])
            return result.stdout

        def amk(*cmd, **payload):
            return json.loads(run("amk", *cmd, payload=payload))

        run("git", "init", "-q")
        run("basic-memory", "project", "add", "atlas-lab", str(vault), "--local")
        if args.phase == "restore":
            shutil.copytree(bundle / "vault", vault, dirs_exist_ok=True)
            shutil.copytree(bundle / "state", state)
            run("basic-memory", "reindex", "--search", "--project", "atlas-lab")
        amk("bind", "--project", "atlas-lab", "--scope", scope)
        if args.phase == "seed":
            for key, text in [
                ("export-header", "Atlas-Portability"),
                ("obsolete", "Old-Atlas"),
            ]:
                result = amk(
                    "record",
                    key=key,
                    text=text,
                    reason="transfer fixture",
                    source="fixture:" + key,
                    op=str(uuid.uuid4()),
                )
                assert result["status"] == "created"
            forgotten = vault / "Projects" / scope / "obsolete.md"
            old = forgotten.read_bytes()
            assert (
                amk("forget", key="obsolete", checksum=result["checksum"], apply=True)[
                    "status"
                ]
                == "deleted"
            )
            bundle.mkdir(mode=0o700)
            shutil.copytree(vault, bundle / "vault")
            (bundle / "vault/Projects" / scope / "obsolete.md").write_bytes(old)
            (bundle / "state").mkdir()
            filename = (
                "forgotten-" + hashlib.sha256(f"{scope}/obsolete".encode()).hexdigest()
            )
            shutil.copy2(state / filename, bundle / "state" / filename)
        else:
            assert (
                amk("brief", task="export-header")["items"][0]["text"]
                == "Atlas-Portability"
            )
            assert not amk("brief", task="obsolete")["items"]
        print("PASS", args.phase, scope)


if __name__ == "__main__":
    main()
