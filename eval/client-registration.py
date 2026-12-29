"""Check real CLI registrations using synthetic profiles and no agent history."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

def run(args,env,cwd):
    return subprocess.check_output(args,env=env,cwd=cwd,text=True,timeout=60,stderr=subprocess.DEVNULL)

with tempfile.TemporaryDirectory(prefix="amk-clients-") as tmp:
    home=Path(tmp)
    repo=home/"repo"
    repo.mkdir()
    vault=home/"vault"
    vault.mkdir()
    env=dict(HOME=tmp,PATH=os.environ["PATH"],LANG="C.UTF-8",HF_HUB_OFFLINE="1")
    run(["git","init","-q"],env,repo)
    run(["basic-memory","project","add","atlas-lab",str(vault),"--local"],env,repo)
    run(["amk","bind","--project","atlas-lab"],env,repo)
    dirs=json.loads(run(["amk","client-profile",str(home/"profiles")],env,repo))
    for client,command,var in [
        ("codex",["codex","mcp","list","--json"],"CODEX_HOME"),
        ("copilot",["copilot","mcp","list"],"COPILOT_HOME"),
    ]:
        if not shutil.which(client):
            print(client,"not_run")
            continue
        result=run(command,{**env,var:dirs[client]},repo)
        assert "agent-memory-kit" in result,result
        print(client,"profile recognized")
