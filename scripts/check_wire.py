"""Check the CLI against a private daemon supplied by the Wire fixture."""
import json
import os
from pathlib import Path
import subprocess

cli = Path(__file__).resolve().parents[1] / "target/debug/nuo"
home = Path(os.environ["NUO_HOME"])
env = os.environ
info = json.loads(Path(env["NUO_TEST_DISCOVERY"]).read_bytes())
for remote in ([], ["--remote", env["DAEMON_URL"]]):
    result = subprocess.run(
        [cli, "status", "--json", *remote], cwd=home, check=True,
        env=dict(env, NUO_TOKEN=info["token"]), timeout=20,
        capture_output=True, text=True,
    )
    if info["token"] in result.stdout + result.stderr:
        raise RuntimeError("status exposed a credential")
    status = json.loads(result.stdout)["server"]
    expected = "websocket" if remote else "local"
    if status["transport"] != expected or status["protocol"] != info["protocol"]:
        raise RuntimeError("CLI attached to the wrong transport or protocol")
    if status.get("local_endpoint") != (None if remote else info["local_endpoint"]):
        raise RuntimeError("unexpected CLI local endpoint disclosure")
print("ok: CLI status over local IPC and authenticated WebSocket")
