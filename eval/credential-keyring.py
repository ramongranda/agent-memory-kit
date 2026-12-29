"""Exercise the Rust helper on two private D-Bus sessions and a throwaway GNOME keyring."""

import os
import pty
import select
import shutil
import subprocess
import sys
import tempfile
import termios
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def interactive(cmd, prompt, answer, hidden):
    pid, fd = pty.fork()
    if pid == 0:
        os.execv(cmd[0], cmd)
    output = b""
    try:
        until = time.monotonic() + 15
        while prompt not in output:
            timeout = until - time.monotonic()
            assert timeout > 0 and select.select([fd], [], [], timeout)[0], (
                "prompt timed out"
            )
            output += os.read(fd, 4096)
        if hidden:
            while termios.tcgetattr(fd)[3] & termios.ECHO:
                assert time.monotonic() < until, "terminal echo still enabled"
                time.sleep(0.01)
        os.write(fd, answer.encode() + b"\n")
        while select.select([fd], [], [], 5)[0]:
            try:
                output += os.read(fd, 4096)
            except OSError:
                break
        assert os.waitpid(pid, 0)[1] == 0
        if hidden:
            assert answer.encode() not in output
    finally:
        os.close(fd)


def session(base, phase):
    # A test fixture, never authenticated with either hosted provider.
    broker = base / "amk-credentials"
    daemon = subprocess.Popen(
        ["gnome-keyring-daemon", "--foreground", "--unlock", "--components=secrets"],
        stdin=subprocess.PIPE,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    daemon.stdin.write(b"only-for-this-disposable-test")
    daemon.stdin.close()
    try:
        for _ in range(60):
            status = subprocess.run([broker, "status"], capture_output=True, text=True)
            if status.returncode == 0:
                break
            time.sleep(0.1)
        assert status.returncode == 0, status.stderr
        if phase == "enroll":
            assert "openai: missing" in status.stdout
            for provider in ("openai", "copilot", "openai"):
                interactive(
                    [str(broker), "enroll", provider],
                    b"(hidden):",
                    (
                        "old"
                        if provider == "openai" and not (base / "once").exists()
                        else "current"
                    )
                    + provider,
                    True,
                )
                (base / "once").touch()
        else:
            assert status.stdout.splitlines() == [
                "openai: configured",
                "copilot: configured",
            ]
            assert (
                subprocess.check_output(
                    [broker, "run", "hosted-handoff"], text=True
                ).strip()
                == "verified private pipe"
            )
            assert (
                subprocess.run(
                    [broker, "run", "arbitrary"], capture_output=True
                ).returncode
                != 0
            )
            interactive(
                [str(broker), "forget", "openai"], b"credential:", "openai", False
            )
            assert "openai: missing" in subprocess.check_output(
                [broker, "status"], text=True
            )
            assert (
                subprocess.run(
                    [broker, "run", "hosted-handoff"], capture_output=True
                ).returncode
                != 0
            )
    finally:
        daemon.terminate()
        try:
            daemon.wait(timeout=5)
        except subprocess.TimeoutExpired:
            daemon.kill()
            daemon.wait()


if __name__ == "__main__":
    if len(sys.argv) == 3:
        session(Path(sys.argv[1]), sys.argv[2])
    else:
        with tempfile.TemporaryDirectory(prefix="amk-keyring-") as tmp:
            base = Path(tmp)
            shutil.copyfile(
                ROOT / "target/debug/amk-credentials", base / "amk-credentials"
            )
            (base / "amk-credentials").chmod(0o700)
            (base / "handoff-path").write_text(os.defpath)
            (base / "amk-handoff").write_text(
                "#!/usr/bin/python3\nimport json,os,sys\nassert sys.argv[1:]==['--credential-stdin']\nassert json.load(sys.stdin)==['currentopenai','currentcopilot']\nassert all('currentopenai' not in v and 'currentcopilot' not in v for v in os.environ.values())\nprint('verified private pipe')\n"
            )
            (base / "amk-handoff").chmod(0o700)
            run = base / "run"
            run.mkdir(mode=0o700)
            env = dict(
                HOME=str(base),
                PATH=os.defpath,
                XDG_DATA_HOME=str(base / "data"),
                XDG_CONFIG_HOME=str(base / "config"),
                XDG_RUNTIME_DIR=str(run),
                LANG="C.UTF-8",
            )
            for phase in ("enroll", "restore"):
                subprocess.run(
                    [
                        "dbus-run-session",
                        "--",
                        sys.executable,
                        __file__,
                        str(base),
                        phase,
                    ],
                    env=env,
                    check=True,
                    timeout=90,
                )
            print(
                "PASS isolated keyring enrollment, rotation, restart, fixed operation and forgetting"
            )
