#!/usr/bin/env python3
"""Bundle an arm64 Studio host with the engine of an existing LocalSR install.
No original app, model profile, private key or user photo is modified or copied
into the bundle. This is a local ad-hoc build, not a notarized upstream release.
"""
import argparse
import json
import os
import plistlib
from pathlib import Path
import shutil
import subprocess
import tempfile

from studio_engine_fingerprint import engine_fingerprint, sha256_file


def select_engine(repo, args, original):
    catalog = json.loads((repo / "desktop/src-tauri/resources/model-catalog.json").read_text())
    winky_ids = {
        model["model_id"] for model in catalog["models"]
        if model.get("architecture") == "WinkyNet" and model.get("availability") == "available"
    }
    engine_dir = args.engine_dir
    if engine_dir is None:
        if winky_ids:
            raise SystemExit("This catalog requires a Winky-tested worker. Use --engine-dir or LOCALSR_STUDIO_ENGINE_DIR.")
        return original / "Resources/engine"
    engine = engine_dir.resolve(strict=True)
    for name in ("localsr-worker", "localsr-media"):
        if not (engine / name).is_file():
            raise SystemExit(f"The selected engine has no {name}.")
    if winky_ids:
        marker = engine / "STUDIO_WINKY_RUNTIME.json"
        if not marker.is_file():
            raise SystemExit("Run scripts/verify_studio_winky_worker.py against the selected engine first.")
        proof = json.loads(marker.read_text())
        if (
            proof.get("schema") != 1
            or set(proof.get("models", [])) != winky_ids
            or proof.get("worker_sha256") != sha256_file(engine / "localsr-worker")
            or proof.get("media_sha256") != sha256_file(engine / "localsr-media")
            or proof.get("engine_tree_sha256") != engine_fingerprint(engine)
            or proof.get("device") != "mps"
        ):
            raise SystemExit("The selected engine does not match the successful Winky verification.")
    return engine


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--engine-app", type=Path, default=Path("/Applications/LocalSR.app"))
    parser.add_argument("--engine-dir", type=Path,
                        default=os.environ.get("LOCALSR_STUDIO_ENGINE_DIR"))
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    binary = args.binary.resolve(strict=True)
    output = args.output.absolute()
    if output.name != "LocalSR Studio.app" or output.exists() or output.is_symlink():
        raise SystemExit("Expected a new LocalSR Studio.app. Existing apps are never replaced.")
    original = args.engine_app.resolve(strict=True) / "Contents"
    engine = select_engine(repo, args, original)
    if not (engine / "localsr-worker").is_file():
        raise SystemExit("The LocalSR engine was not found.")
    arch = subprocess.check_output(["file", "-b", str(binary)], text=True)
    if "Mach-O" not in arch or "arm64" not in arch:
        raise SystemExit("This build requires an arm64 macOS host.")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".localsr-studio-build-", dir=output.parent) as tmp:
        app = Path(tmp) / output.name
        contents = app / "Contents"
        (contents / "MacOS").mkdir(parents=True)
        shutil.copytree(original / "Resources", contents / "Resources", symlinks=True,
                        ignore=shutil.ignore_patterns("engine"))
        shutil.copytree(engine, contents / "Resources/engine", symlinks=True)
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
