"""Optional synthetic task with real Codex and Copilot model sessions in both directions."""

import argparse
import getpass
import json
import os
import secrets
import shutil
import subprocess
import sys
import tempfile
import uuid
import warnings
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--prompt",
        action="store_true",
        help="prompt privately for missing laboratory credentials",
    )
    parser.add_argument(
        "--credential-stdin", action="store_true", help=argparse.SUPPRESS
    )
    args = parser.parse_args()
    missing = [
        name
        for name in ("codex", "copilot", "amk", "basic-memory", "git")
        if not shutil.which(name)
    ]
    if missing:
        if args.credential_stdin:
            parser.error(
                "required lab clients are missing; reinstall the runtime after installing both clients"
            )
        print("not_run: missing executables: " + ", ".join(missing))
        return
    key = os.environ.get("AMK_LAB_CODEX_API_KEY")
    token = os.environ.get("AMK_LAB_COPILOT_TOKEN")
    if args.credential_stdin:
        try:
            values = json.loads(sys.stdin.buffer.read(200000))
            if (
                not isinstance(values, list)
                or len(values) != 2
                or not all(isinstance(v, str) and v for v in values)
            ):
                raise ValueError()
            key, token = values
        except (ValueError, UnicodeError):
            parser.error("invalid private credential input")
    if args.prompt and not (key and token):
        if not sys.stdin.isatty():
            parser.error("--prompt requires an interactive terminal")
        with warnings.catch_warnings():
            warnings.simplefilter("error", getpass.GetPassWarning)
            key = key or getpass.getpass("OpenAI lab API key: ")
            token = token or getpass.getpass("GitHub Copilot lab token: ")
    if not key or not token:
        print("not_run: dedicated lab credentials required")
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
