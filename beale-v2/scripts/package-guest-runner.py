#!/usr/bin/env python3
"""Build and package a native guest target with a verified version manifest."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import shlex
import subprocess
import tarfile
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
TARGETS = (
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", choices=TARGETS, required=True)
    parser.add_argument("--output", type=Path, default=ROOT / "target/guest-packages")
    args = parser.parse_args()
    environment = os.environ.copy()
    flags = (environment["CARGO_ENCODED_RUSTFLAGS"].split("\x1f") if environment.get("CARGO_ENCODED_RUSTFLAGS") else shlex.split(environment.get("RUSTFLAGS", "")))
    cargo_home = Path(environment.get("CARGO_HOME", Path.home() / ".cargo"))
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], cwd=ROOT, text=True).strip())
    flags.extend([f"--remap-path-prefix={Path.home()}=build-home", f"--remap-path-prefix={ROOT}=beale-v2", f"--remap-path-prefix={cargo_home}=cargo-home", f"--remap-path-prefix={sysroot}=rust-toolchain", "-C", "debuginfo=0", "-C", "strip=symbols"])
    if "windows" in args.target:
        # Avoid an operator-installed VC runtime prerequisite inside guests.
        flags.extend(["-C", "target-feature=+crt-static"])
    environment.pop("RUSTFLAGS", None)
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "beale-guest-runner", "--target", args.target], cwd=ROOT, env=environment, check=True)
    suffix = ".exe" if "windows" in args.target else ""
    target_root = Path(environment.get("CARGO_TARGET_DIR", ROOT / "target"))
    if not target_root.is_absolute():
        target_root = ROOT / target_root
    binary = target_root / args.target / "release" / ("beale-guest-runner" + suffix)
    info = json.loads(subprocess.check_output([str(binary), "--build-info"], text=True))
    if info["target"] != args.target:
        raise SystemExit("Built binary target does not match requested package")
    version = info["runner_version"]
    name = f"beale-guest-runner-{version}-{args.target}"
    filename = name + suffix
    data = binary.read_bytes()
    # Inline standard-library panic locations also carry compiler source paths.
    # Reject a package if remapping failed, without printing the private path.
    for path in (ROOT, Path.home(), cargo_home, sysroot):
        for spelling in (str(path), path.as_posix()):
            for encoding in ("utf-8", "utf-16le"):
                if spelling.lower().encode(encoding) in data.lower():
                    raise SystemExit("Guest binary contains a builder-local path")
    manifest = dict(info, filename=filename, size=len(data), sha256=hashlib.sha256(data).hexdigest())
    args.output.mkdir(parents=True, exist_ok=True)
    # The harness verifies and atomically installs this directory when its
    # active package is missing or belongs to an older protocol.
    unpacked = args.output / args.target
    unpacked.mkdir(parents=True, exist_ok=True)
    (unpacked / filename).write_bytes(data)
    (unpacked / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    # All archive members have deterministic, relative names. No builder paths,
    # user IDs, credentials or account metadata enter the package.
    with tempfile.TemporaryDirectory(prefix="beale-guest-package-") as temporary:
        stage = Path(temporary)
        shutil.copyfile(binary, stage / filename)
        (stage / filename).chmod(0o755)
        (stage / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        shutil.copyfile(ROOT.parent / "LICENSE", stage / "LICENSE")
        if suffix:
            archive = args.output / (name + ".zip")
            with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as output:
                for path in sorted(stage.iterdir()):
                    output.write(path, path.name)
        else:
            archive = args.output / (name + ".tar.gz")
            with tarfile.open(archive, "w:gz") as output:
                for path in sorted(stage.iterdir()):
                    member = output.gettarinfo(str(path), arcname=path.name)
                    member.uid = member.gid = 0
                    member.uname = member.gname = ""
                    member.mtime = 0
                    with path.open("rb") as source:
                        output.addfile(member, source)
    (args.output / (name + ".manifest.json")).write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(archive)


if __name__ == "__main__":
    main()
