"""Optional synthetic task with real Codex and Copilot model sessions in both directions."""

import json
import os
import secrets
import shutil
import subprocess
import tempfile
import uuid
from pathlib import Path


def main():
    key = os.environ.get("AMK_LAB_CODEX_API_KEY")
    token = os.environ.get("AMK_LAB_COPILOT_TOKEN")
    if (
        not key
        or not token
        or not all(shutil.which(x) for x in ("codex", "copilot", "amk"))
    ):
        print("not_run: dedicated lab credentials and both installed clients required")
        return
    with tempfile.TemporaryDirectory(prefix="amk-hosted-") as tmp:
        home = Path(tmp)
        repo = home / "repo"
        repo.mkdir()
        vault = home / "vault"
        vault.mkdir()
        env = dict(
            HOME=tmp,
            PATH=os.environ["PATH"],
            LANG="C.UTF-8",
            HF_HUB_OFFLINE="1",
            BASIC_MEMORY_NO_PROMOS="1",
        )

        def run(*cmd, extra=None, stdin=None):
            result = subprocess.run(
                cmd,
                cwd=repo,
                env={**env, **(extra or {})},
                input=stdin,
                capture_output=True,
                text=True,
                timeout=180,
            )
            if result.returncode:
                raise RuntimeError(
                    f"{cmd[0]} returned {result.returncode} in the synthetic lab"
                )
            return result.stdout

        run("git", "init", "-q")
        run("basic-memory", "project", "add", "atlas-lab", str(vault), "--local")
        run("amk", "bind", "--project", "atlas-lab")
        # Generate the client profiles with a lab-only forwarding launcher.
        proxy = home / "proxy"
        proxy.mkdir()
        (proxy / "launcher").write_text(shutil.which("amk"))
        shutil.copyfile(Path(__file__).with_name("trace-mcp.py"), proxy / "trace.py")
        (proxy / "amk").write_text(
            '#!/bin/sh\nexec python3 "$(dirname "$0")/trace.py" "$@"\n'
        )
        (proxy / "amk").chmod(0o700)
        real_path = env["PATH"]
        env["PATH"] = str(proxy) + ":" + real_path
        profiles = json.loads(
            run(
                (proxy / "launcher").read_text(),
                "client-profile",
                str(home / "profiles"),
            )
        )
        env["PATH"] = real_path
        codex_env = dict(CODEX_HOME=profiles["codex"])
        run("codex", "login", "--with-api-key", extra=codex_env, stdin=key + "\n")

        def agent(client, prompt):
            if client == "codex":
                return run(
                    "codex",
                    "exec",
                    "--sandbox",
                    "read-only",
                    "--skip-git-repo-check",
                    prompt,
                    extra=codex_env,
                )
            return run(
                "copilot",
                "-p",
                prompt,
                "--no-ask-user",
                "--no-auto-update",
                "--allow-tool=agent-memory-kit",
                extra=dict(
                    COPILOT_HOME=profiles["copilot"], COPILOT_GITHUB_TOKEN=token
                ),
            )

        for writer, reader in [("codex", "copilot"), ("copilot", "codex")]:
            name = "handoff-" + writer
            value = "Handoff-" + secrets.token_hex(10)
            fields = dict(
                key=name,
                text=value,
                reason="Synthetic handoff check",
                source="fixture:" + writer,
                op=str(uuid.uuid4()),
            )
            (proxy / "calls").write_text("")
            agent(
                writer,
                "Call the agent-memory-kit amk_record tool with exactly these JSON arguments: "
                + json.dumps(fields),
            )
            record = json.loads(run("amk", "review", stdin=json.dumps({"key": name})))
            if record["status"] != "ok":
                raise RuntimeError(f"{writer} did not record the synthetic evidence")
            if "amk_record" not in (proxy / "calls").read_text().splitlines():
                raise RuntimeError(f"{writer} did not call the MCP writer")
            (proxy / "calls").write_text("")
            result = agent(
                reader,
                f"Use the agent-memory-kit amk_brief tool with task {name}. Return only the stored text value for key {name}.",
            )
            if (
                value not in result
                or "amk_brief" not in (proxy / "calls").read_text().splitlines()
            ):
                raise RuntimeError(
                    f"{reader} did not return the evidence written by {writer}"
                )
            print(f"pass: {writer} to {reader}")


if __name__ == "__main__":
    main()
