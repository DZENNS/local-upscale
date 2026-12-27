#!/usr/bin/env python3
"""Prove a local Studio engine runs both pinned Winky v2 models via real worker IPC.

The input images are synthetic, models are supplied explicitly and SHA-256 checked.
Only on success does this write a readiness record for bundle_studio_macos.py.
"""
from __future__ import annotations

import argparse
import json
import os
import sys
import tempfile
import time
from pathlib import Path

from studio_engine_fingerprint import engine_fingerprint, sha256_file

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "packaging"))
from behaviour_worker import _WorkerSession, verify_photo_output, write_synthetic_png  # noqa: E402

IDS = {"winky_v2_fast_x4", "winky_v2_detailed_x4"}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine-dir", type=Path, required=True)
    parser.add_argument("--weights-dir", type=Path, required=True)
    parser.add_argument("--photo-fixture", type=Path,
                        help="Also test both Winky models and optional PULSE on this repository photo")
    parser.add_argument("--pulse-weights", type=Path,
                        help="Explicit SHA-pinned LocalSR Photo S checkpoint from an isolated fixture")
    args = parser.parse_args()
    engine = args.engine_dir.resolve(strict=True)
    weights = args.weights_dir.resolve(strict=True)
    worker = engine / "localsr-worker"
    helper = engine / "localsr-media"
    if not worker.is_file() or not helper.is_file():
        raise SystemExit("The new worker and original media helper must be in the engine folder.")
    manifest = json.loads((ROOT / "desktop/src-tauri/resources/model-catalog.json").read_text())
    models = [m for m in manifest["models"] if m["model_id"] in IDS]
    assert {m["model_id"] for m in models} == IDS
    report = {}
    with tempfile.TemporaryDirectory(prefix="localsr-winky-verification-") as directory:
        root = Path(directory)
        env = os.environ.copy()
        env["LOCALSR_WORK_DIR"] = str(root / "scratch")
        env["PYTHONUTF8"] = "1"
        # Keep worker caches and transient job files inside the fixture directory.
        env["XDG_CACHE_HOME"] = str(root / "cache")
        env["HF_HOME"] = str(root / "hf")
        env["TORCH_HOME"] = str(root / "torch")
        source = write_synthetic_png(root / "synthetic.png", width=45, height=33)
        session = _WorkerSession([str(worker)], env=env, log_path=root / "worker.stderr.log")
        try:
            session.wait_for("worker_ready", timeout=120)
            session.send("handshake_request", {"protocol_version": 1})
            session.wait_for("engine_info")
            session.send("capabilities_request", {})
            caps = session.wait_for("capabilities_info")
            if not any(device.get("id") == "mps" for device in caps.get("devices", [])):
                raise AssertionError("MPS not available in the packaged engine.")
            def run_job(model, weight_path, input_path, device, suffix, size, scale, tile, halo):
                job_id = f"{model['model_id']}-{suffix}"
                output = root / f"{job_id}.png"
                started = time.monotonic()
                session.send(
                    "job_request",
                    {
                        "job_id": job_id, "image_path": str(input_path),
                        "model_path": str(weight_path), "output_path": str(output),
                        "output_format": "png", "output_bit_depth": 8,
                        "jpeg_quality": 95, "preserve_metadata": True,
                        "device": device, "tile_size": tile,
                        "halo": halo, "precision": "fp32",
                        "safe_memory": True, "output_scale": scale,
                    },
                )
                session.wait_for("job_started", timeout=90)
                completed = session.wait_for("job_completed", timeout=300)
                assert not completed.get("partial"), completed
                notes = str(completed.get("notes", ""))
                if device == "mps":
                    assert "CPU fallback" not in notes, completed
                    assert "cpu" not in completed.get("actual_devices", []), completed
                verified = verify_photo_output(
                    output, expected_width=size[0], expected_height=size[1],
                    expected_bit_depth=8, expected_channels=3,
                )
                report[job_id] = verified | {
                    "seconds": round(time.monotonic() - started, 3),
                    "worker_elapsed_seconds": completed.get("elapsed_seconds"),
                    "inference_seconds": completed.get("inference_seconds"),
                    "notes": notes,
                }
                print(job_id, report[job_id], flush=True)

            for model in models:
                path = weights / model["filename"]
                assert path.stat().st_size == model["size_bytes"]
                assert sha256_file(path) == model["sha256"]
                for device in ("cpu", "mps"):
                    run_job(model, path, source, device, device, (180, 132), 4, 128,
                            model["recommended_halo"])
            if args.photo_fixture:
                fixture = args.photo_fixture.resolve(strict=True)
                session.send("media_probe_request", {"media_path": str(fixture)})
                probe = session.wait_for("media_info")
                width, height = probe["width"], probe["height"]
                for model in models:
                    path = weights / model["filename"]
                    # For the larger photo, use at least the measured safe margin.
                    halo = 64 if model["model_id"] == "winky_v2_fast_x4" else 128
                    run_job(model, path, fixture, "mps", "photo-mps",
                            (width*4, height*4), 4, 256, halo)
                if args.pulse_weights:
                    pulse = next(m for m in manifest["models"] if m["model_id"] == "localsr_quick_x4_v1")
                    path = args.pulse_weights.resolve(strict=True)
                    assert path.stat().st_size == pulse["size_bytes"]
                    assert sha256_file(path) == pulse["sha256"]
                    run_job(pulse, path, fixture, "mps", "photo-mps-2x",
                            (width*2, height*2), 2, 256, pulse["recommended_halo"])
        except Exception:
            print((root / "worker.stderr.log").read_text(), file=sys.stderr)
            raise
        finally:
            assert session.close() == 0
    proof = {
        "schema": 1, "models": sorted(IDS), "device": "mps",
        "worker_sha256": sha256_file(worker), "media_sha256": sha256_file(helper),
        "engine_tree_sha256": engine_fingerprint(engine),
        "results": report,
    }
    marker = engine / "STUDIO_WINKY_RUNTIME.json"
    marker.write_text(json.dumps(proof, indent=2) + "\n")
    print(f"Verified both real Winky models through packaged CPU/MPS worker: {marker}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
