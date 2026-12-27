"""Fingerprint a local verified engine tree without following external links."""
import hashlib
from pathlib import Path

PROOF_NAME = "STUDIO_WINKY_RUNTIME.json"


def sha256_file(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def engine_fingerprint(engine: Path) -> str:
    engine = engine.resolve(strict=True)
    digest = hashlib.sha256()
    for path in sorted(engine.rglob("*"), key=lambda p: p.relative_to(engine).as_posix()):
        relative = path.relative_to(engine).as_posix()
        if relative == PROOF_NAME:
            continue
        if path.is_symlink():
            resolved = path.resolve(strict=True)
            if engine not in resolved.parents and resolved != engine:
                raise ValueError(f"External link in engine tree: {relative}")
            value = "link:" + str(path.readlink())
        elif path.is_file():
            value = "file:" + sha256_file(path)
        elif path.is_dir():
            continue
        else:
            raise ValueError(f"Non-regular entry in engine tree: {relative}")
        digest.update((relative + "\0" + value + "\0").encode("utf-8"))
    return digest.hexdigest()
