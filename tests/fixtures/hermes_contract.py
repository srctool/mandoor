"""Validate synthetic Mandoor messages against a selected local Hermes installation."""
import json
import os
import sys


def offline(event, args):
    if event in ("socket.connect", "socket.bind", "socket.getaddrinfo", "subprocess.Popen", "os.system"):
        raise RuntimeError("offline validation only")


sys.addaudithook(offline)
sys.path.insert(0, sys.argv[1])
from tui_gateway.contracts.canonical_sessions import CanonicalCreateParams, CanonicalSnapshot
from tui_gateway.contracts.canonical import AdmissionStatus
from tui_gateway.contracts.canonical import PromptCancelParams, PromptReceiptParams
data = json.load(sys.stdin)
policy = CanonicalCreateParams.model_validate(data["create"]).model_dump(exclude_unset=True)
assert policy["toolsets"] == [] and policy["ignore_rules"] and policy["safe_mode"]
assert policy["ignore_user_config"] and not policy["accept_hooks"] and not policy["yolo"]
for schema in (PromptCancelParams, PromptReceiptParams):
    assert schema.model_validate(data["target"]).model_dump(exclude_unset=True) == data["target"]
CanonicalSnapshot.model_validate(data["snapshot"])
AdmissionStatus.model_validate(data["receipt"])
print("Gateway request and response schemas accepted")
from gateway.session_policy import build_policy

# The gateway consumes the profile selector before building the frozen policy.
# Use the test's real disposable directory because the builder verifies it exists.
assert policy.pop("profile") == "isolated"
policy["cwd"] = os.getcwd()
expected = data["snapshot"]["info"]["launch_request"]
expected["cwd"] = policy["cwd"]
for config in ({}, {"platform_toolsets": {"cli": ["terminal", "file"]}}):
    frozen = build_policy(policy, config, profile_terminal=False, workspace_posture=True)
    assert json.loads(frozen.request_json) == expected
    assert frozen.ignore_rules and frozen.ignore_user_config and frozen.safe_mode
    assert frozen.toolsets == () and not frozen.yolo
    assert frozen.model == expected["model"] and frozen.cwd == expected["cwd"]
    assert json.loads(frozen.config_json)["model"]["provider"] == expected["provider"]
print("Hermes froze the reviewed route and zero toolsets with and without profile defaults")
