"""Build a self-contained set of offline core tests for a disposable Linux host."""
import argparse
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import subprocess
import tempfile


def build(target, flavor, guest, folder):
    # Compile the test executables and the CLI fixtures for the same ABI.
    # The guest has neither Cargo nor the developer's checkout.
    env = os.environ.copy()
    env["MANDOOR_TEST_BIN_DIR"] = str(guest / flavor)
    env["CARGO_TARGET_" + target.upper().replace("-", "_") + "_LINKER"] = "rust-lld"
    cmd = ["cargo", "test", "--locked", "--offline", "--no-default-features",
           "--target", target, "--no-run", "--lib", "--test", "ipc", "--test", "worktrees",
           "--test", "foundation", "--test", "workflows", "--test", "specializations",
           "--message-format=json-render-diagnostics"]
    if flavor == "prod":
        cmd.extend(["--features", "production"])
    messages = subprocess.check_output(cmd, env=env, text=True)
    dest = folder / flavor
    dest.mkdir()
    found = set()
    for message in messages.splitlines():
        artifact = json.loads(message)
        if artifact.get("executable"):
            info = artifact["target"]
            name = "lib" if "lib" in info["kind"] else info["name"]
            if name in found:
                raise RuntimeError(f"Ambiguous executable {name}")
            found.add(name)
            shutil.copy(artifact["executable"], dest / name)
    if found != {"mandoor", "lib", "ipc", "worktrees", "foundation", "specializations", "workflows"}:
        raise RuntimeError(f"Unexpected test set {found}")
    for name in ("providers", "codex", "merge_check"):
        subprocess.run(["rustc", "--edition=2024", "--target", target, "-C", "linker=rust-lld",
                        f"tests/fixtures/{name}.rs", "-o", dest / name], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    parser.add_argument("guest", type=PurePosixPath, help="Absolute private directory on the Linux host")
    args = parser.parse_args()
    if not args.guest.is_absolute() or ".." in args.guest.parts or args.guest == PurePosixPath("/"):
        parser.error("Choose an absolute directory below the guest root")
    os.chdir(Path(__file__).resolve().parent.parent)
    target = args.arch + "-unknown-linux-musl"
    parent = Path("target/linux-checks")
    parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=parent) as tmp:
        for flavor in ("dev", "prod"):
            build(target, flavor, args.guest, Path(tmp))
        archive = shutil.make_archive(str(parent / target), "gztar", tmp)
    print(archive)


if __name__ == "__main__":
    main()
