#!/usr/bin/env python3
"""Bundle an arm64 Studio host with the engine of an existing LocalSR install.
No original app, model profile, private key or user photo is modified or copied
into the bundle. This is a local ad-hoc build, not a notarized upstream release.
"""
import argparse
import plistlib
from pathlib import Path
import shutil
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--engine-app", type=Path, default=Path("/Applications/LocalSR.app"))
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    binary = args.binary.resolve(strict=True)
    output = args.output.absolute()
    if output.name != "LocalSR Studio.app" or output.exists() or output.is_symlink():
        raise SystemExit("Expected a new LocalSR Studio.app. Existing apps are never replaced.")
    original = args.engine_app.resolve(strict=True) / "Contents"
    if not (original / "Resources/engine/localsr-worker").is_file():
        raise SystemExit("The existing LocalSR engine was not found.")
    arch = subprocess.check_output(["file", "-b", str(binary)], text=True)
    if "Mach-O" not in arch or "arm64" not in arch:
        raise SystemExit("This build requires an arm64 macOS host.")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".localsr-studio-build-", dir=output.parent) as tmp:
        app = Path(tmp) / output.name
        contents = app / "Contents"
        (contents / "MacOS").mkdir(parents=True)
        shutil.copytree(original / "Resources", contents / "Resources", symlinks=True)
        shutil.copy2(binary, contents / "MacOS/localsr-next")
        for name in ("LICENSE", "LICENSE-EXCEPTIONS", "THIRD_PARTY_NOTICES.md"):
            shutil.copy2(repo / name, contents / "Resources" / name)
        shutil.copy2(repo / "packaging/third-party/RUST_CRATES_NOTICES.md",
                     contents / "Resources/RUST_CRATES_NOTICES.md")
        info = plistlib.loads((original / "Info.plist").read_bytes())
        info.update(CFBundleIdentifier="com.localsr.studio.preview",
                    CFBundleName="LocalSR Studio", CFBundleDisplayName="LocalSR Studio",
                    CFBundleExecutable="localsr-next", LSMinimumSystemVersion="14.0")
        for key in ("CFBundleDocumentTypes", "UTExportedTypeDeclarations", "CFBundleURLTypes"):
            info.pop(key, None)
        (contents / "Info.plist").write_bytes(plistlib.dumps(info))
        commit = subprocess.check_output(["git", "-C", str(repo), "rev-parse", "HEAD"], text=True).strip()
        (contents / "Resources/STUDIO_SOURCE.txt").write_text(
            "LocalSR Studio preview (AGPL-3.0). Source: https://github.com/DZENNS/local-upscale\n"
            f"Base/commit: {commit}\nBuild: Apple Silicon arm64, local ad-hoc signature.\n",
            encoding="utf-8")
        subprocess.run(["codesign", "--force", "--sign", "-", "--timestamp=none", str(app)], check=True)
        subprocess.run(["codesign", "--verify", "--strict", str(app)], check=True)
        if output.exists() or output.is_symlink():
            raise SystemExit("Output appeared while building. Existing app not replaced.")
        app.rename(output)
    print(f"Verified arm64 application: {output}")


if __name__ == "__main__":
    main()
