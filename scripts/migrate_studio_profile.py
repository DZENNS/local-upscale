#!/usr/bin/env python3
"""Copy a closed LocalSR Studio portable profile to the separate macOS profile.
The original is never removed or edited. The upstream LocalSR profile is not a
permitted destination. The backup and database copy remain on this Mac.
"""
import argparse
import contextlib
import datetime
import fcntl
import json
import os
from pathlib import Path
import shutil
import sqlite3
import tempfile

HOME = Path.home()
DEFAULT_SOURCE = HOME / "Desktop/LocalSR Studio/LocalSR-Data"
DEFAULT_DEST = HOME / "Library/Application Support/LocalSR Studio"


def ordinary_tree(root: Path) -> None:
    if root.is_symlink() or not root.is_dir():
        raise ValueError(f"Not an ordinary profile directory: {root}")
    for parent, directories, files in os.walk(root, followlinks=False):
        for name in directories + files:
            path = Path(parent) / name
            if path.is_symlink() or not (path.is_dir() or path.is_file()):
                raise ValueError("Profile contains a link or special file; review it before migration.")


def mapped_string(value: str, old: Path, new: Path) -> str:
    prefix = str(old)
    if value == prefix:
        return str(new)
    if value.startswith(prefix + os.sep):
        return str(new) + value[len(prefix):]
    return value


def mapped_json(value, old: Path, new: Path):
    if isinstance(value, str):
        return mapped_string(value, old, new)
    if isinstance(value, list):
        return [mapped_json(item, old, new) for item in value]
    if isinstance(value, dict):
        return {key: mapped_json(item, old, new) for key, item in value.items()}
    return value


def write_json(path: Path, document) -> None:
    path.write_text(json.dumps(document, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    path.chmod(0o600)


def migrate_settings(source: Path, target: Path, old: Path, new: Path) -> None:
    document = mapped_json(json.loads(source.read_text(encoding="utf-8")), old, new)
    ui = document["ui"]
    for key in ("output_directory", "model_directory"):
        value = ui.get(key, "")
        if value and not Path(value).is_absolute():
            absolute = (old / value).resolve()
            ui[key] = mapped_string(str(absolute), old, new)
    if not ui.get("output_directory"):
        ui["output_directory"] = str(new / "Results")
    ui.update(studio_layout=True, language="ru", check_updates_at_launch=False,
              anonymous_update_count=False, crash_reports=False)
    # A portable approval must not become an installed, sealed approval merely
    # because a new key was created. Ask again for user-supplied pickle files.
    ui["trusted_checkpoint_sha256"] = []
    write_json(target, document)


def copy_database(source: Path, target: Path, old: Path, new: Path, stage: Path) -> tuple:
    with contextlib.closing(sqlite3.connect(source.as_uri() + "?mode=ro", uri=True)) as src:
        src.execute("PRAGMA query_only=ON")
        with contextlib.closing(sqlite3.connect(target)) as dst:
            src.backup(dst)
            assert dst.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
            counts = {table: dst.execute(f"SELECT count(*) FROM {table}").fetchone()[0]
                      for table in ("media", "jobs", "media_settings")}
            for table, primary, cols in (
                ("media", "id", ("path", "beside_folder")),
                ("jobs", "id", ("output_path",)),
            ):
                for row in dst.execute(f"SELECT {primary}, {', '.join(cols)} FROM {table}").fetchall():
                    for col, value in zip(cols, row[1:]):
                        if isinstance(value, str):
                            changed = mapped_string(value, old, new)
                            if changed != value:
                                dst.execute(f"UPDATE {table} SET {col}=? WHERE {primary}=?", (changed, row[0]))
            for table, primary, cols in (
                ("jobs", "id", ("request_json", "ui_json", "partial_json")),
                ("media_settings", "media_id", ("settings",)),
            ):
                for row in dst.execute(f"SELECT {primary}, {', '.join(cols)} FROM {table}").fetchall():
                    for col, value in zip(cols, row[1:]):
                        if not value:
                            continue
                        before = json.loads(value)
                        after = mapped_json(before, old, new)
                        if after != before:
                            dst.execute(f"UPDATE {table} SET {col}=? WHERE {primary}=?",
                                        (json.dumps(after, ensure_ascii=False), row[0]))
            # Finished jobs do not need an old worker's scratch identity. Never
            # let the new profile's cleanup target files in the prior profile.
            dst.execute("UPDATE jobs SET scratch_path='', scratch_identity_json='' "
                        "WHERE status IN ('completed','cancelled','failed','interrupted')")
            dst.commit()
            assert dst.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
            assert all(dst.execute(f"SELECT count(*) FROM {table}").fetchone()[0] == n
                       for table, n in counts.items())
            missing_inputs = missing_outputs = 0
            def exists(value):
                path = Path(value)
                if path == new or new in path.parents:
                    path = stage / path.relative_to(new)
                return path.is_file() or path.is_dir()
            for (value,) in dst.execute("SELECT path FROM media"):
                missing_inputs += int(not exists(value))
            for (value,) in dst.execute("SELECT output_path FROM jobs WHERE status='completed' AND output_path<>''"):
                missing_outputs += int(not exists(value))
            return counts, missing_inputs, missing_outputs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=DEFAULT_SOURCE)
    parser.add_argument("--destination", type=Path, default=DEFAULT_DEST)
    parser.add_argument("--backup-parent", type=Path, default=HOME / "Desktop")
    parser.add_argument("--apply", action="store_true", help="Copy only after closing the old Studio")
    args = parser.parse_args()
    old = args.source.expanduser().absolute()
    new = args.destination.expanduser().absolute()
    if old.name != "LocalSR-Data" or new.name != "LocalSR Studio":
        raise SystemExit("Expected LocalSR-Data and a separate LocalSR Studio destination.")
    if old == new or old in new.parents or new in old.parents:
        raise SystemExit("Source and destination must be separate.")
    if new.exists() or new.is_symlink():
        raise SystemExit("Destination already exists; nothing overwritten.")
    ordinary_tree(old)
    for name in ("next/settings.json", "next/queue.sqlite3", "next/profile.lock"):
        if not (old / name).is_file():
            raise SystemExit("Old profile is incomplete; nothing changed.")
    if not args.apply:
        print("Source layout valid; destination is absent. Close the old Studio before --apply.")
        return
    # fs2 uses flock on macOS, the same advisory lock the running host holds.
    with (old / "next/profile.lock").open("rb") as lock_file:
        try:
            fcntl.flock(lock_file, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise SystemExit("Old Studio is still running. Close it normally first.")
        with contextlib.closing(sqlite3.connect((old / "next/queue.sqlite3").as_uri() + "?mode=ro", uri=True)) as db:
            if db.execute("SELECT count(*) FROM jobs WHERE status NOT IN ('completed','cancelled','failed','interrupted')").fetchone()[0]:
                raise SystemExit("An unfinished job exists; finish or cancel it before migrating.")
        stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
        backup = args.backup_parent.expanduser().absolute() / f"LocalSR Studio Profile Backup {stamp}"
        if backup.exists() or backup.is_symlink():
            raise SystemExit("Backup already exists; nothing overwritten.")
        shutil.copytree(old, backup)
        backup.chmod(0o700)
        new.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix=".localsr-studio-migration-", dir=new.parent) as tmp:
            stage = Path(tmp) / "profile"
            stage.mkdir(mode=0o700)
            for name in ("models", "Results"):
                source = old / name
                if source.is_dir():
                    shutil.copytree(source, stage / name)
                else:
                    (stage / name).mkdir()
            (stage / "next").mkdir()
            for name in ("data-version.json", "benchmark-latest.json"):
                source = old / "next" / name
                if source.is_file():
                    shutil.copy2(source, stage / "next" / name)
            migrate_settings(old / "next/settings.json", stage / "next/settings.json", old, new)
            counts, missing_inputs, missing_outputs = copy_database(
                old / "next/queue.sqlite3", stage / "next/queue.sqlite3", old, new, stage)
            if new.exists() or new.is_symlink():
                raise SystemExit("Destination appeared; nothing overwritten.")
            stage.rename(new)
        print(f"Backup: {backup}")
        print(f"New profile: {new}")
        print(f"Preserved queue counts: {counts}; missing inputs: {missing_inputs}; missing finished outputs: {missing_outputs}")
        print("Original profile remains in place. Old approval keys and cache were not imported.")


if __name__ == "__main__":
    main()
