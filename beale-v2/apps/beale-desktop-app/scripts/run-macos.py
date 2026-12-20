#!/usr/bin/env python3
"""Build and launch Beale inside a macOS app bundle for correct Dock identity."""

import argparse
import os
import plistlib
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path


DESKTOP = Path(__file__).resolve().parents[1]
WORKSPACE = DESKTOP.parents[1]
ICON = DESKTOP / "assets" / "app-icon.png"


def make_icon(destination: Path) -> None:
    with tempfile.TemporaryDirectory(prefix="beale-icon-") as temporary:
        images = {}
        for pixels in (16, 32, 64, 128, 256, 512, 1024):
            output = Path(temporary) / f"icon-{pixels}.png"
            subprocess.run(
                ["sips", "-s", "format", "png", "-z", str(pixels), str(pixels),
                 str(ICON), "--out", str(output)],
                check=True, stdout=subprocess.DEVNULL,
            )
            images[pixels] = output.read_bytes()
        representations = (
            (b"icp4", 16), (b"icp5", 32), (b"icp6", 64), (b"ic07", 128),
            (b"ic08", 256), (b"ic09", 512), (b"ic10", 1024),
            (b"ic11", 32), (b"ic12", 64), (b"ic13", 256), (b"ic14", 512),
        )
        entries = b"".join(
            kind + struct.pack(">I", len(images[pixels]) + 8) + images[pixels]
            for kind, pixels in representations
        )
        destination.write_bytes(b"icns" + struct.pack(">I", len(entries) + 8) + entries)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", action="store_true", help="Build the release binary")
    parser.add_argument("--package-only", action="store_true", help="Build the app without launching it")
    options, app_args = parser.parse_known_args()
    if sys.platform != "darwin":
        parser.error("this launcher requires macOS")

    profile = "release" if options.release else "debug"
    command = ["cargo", "build", "--locked", "-p", "beale-desktop-app"]
    if options.release:
        command.append("--release")
    subprocess.run(command, cwd=WORKSPACE, check=True)

    source = WORKSPACE / "target" / profile / "beale-desktop-app"
    bundle = WORKSPACE / "target" / profile / "Beale.app"
    macos = bundle / "Contents" / "MacOS"
    resources = bundle / "Contents" / "Resources"
    macos.mkdir(parents=True, exist_ok=True)
    resources.mkdir(parents=True, exist_ok=True)
    binary = macos / "Beale"
    shutil.copy2(source, binary)
    make_icon(resources / "Beale.icns")
    info = {
        "CFBundleDevelopmentRegion": "en",
        "CFBundleDisplayName": "Beale",
        "CFBundleExecutable": "Beale",
        "CFBundleIconFile": "Beale.icns",
        "CFBundleIdentifier": "com.beale.v2",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleName": "Beale",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": "0.1.0",
        "CFBundleVersion": "1",
        "LSMinimumSystemVersion": "12.0",
        "NSHighResolutionCapable": True,
    }
    with (bundle / "Contents" / "Info.plist").open("wb") as output:
        plistlib.dump(info, output)
    print(f"Built {bundle}")
    if not options.package_only:
        os.execv(binary, [str(binary), *app_args])


if __name__ == "__main__":
    main()
