"""WinkyNet's optional v2 fused models stay in the standard LocalSR pipeline."""
from __future__ import annotations

import hashlib
import os
import threading
from pathlib import Path

import numpy as np
import pytest
import spandrel
import torch
from PIL import Image
from safetensors.torch import save_file

from localsr.core.image_io import ImageManager
from localsr.core.inference import InferenceEngine
from localsr.core.model_adapter import MODEL_REGISTRY, ModelAdapter
from localsr.core.model_catalog import CATALOG_BY_ID
from localsr.image_models.winky import WinkyNet

IDS = ("winky_v2_fast_x4", "winky_v2_detailed_x4")


def test_catalog_winky_models_opt_in_no_core_ml():
    from localsr.core.coreml_units import catalog_coreml_units

    for model_id in IDS:
        entry = CATALOG_BY_ID[model_id]
        assert entry.architecture == "WinkyNet"
        assert entry.filename.endswith(".safetensors")
        assert entry.commercial_use_status == "allowed"
        assert entry.license_name == "Apache-2.0"
        assert entry.native_scale == 4 and not entry.preset_eligible
        assert catalog_coreml_units(entry) == ()
        assert entry.download_url.startswith(
            "https://github.com/zyromay/WinkyUpscaler-2/releases/download/v2.0/"
        )


@pytest.mark.parametrize("detailed", [False, True])
def test_winky_exact_fused_shape_and_safetensors_load(detailed, tmp_path):
    torch.manual_seed(4)
    model = WinkyNet(detailed=detailed).eval()
    with torch.no_grad():
        for p in model.parameters():
            p.mul_(0.1)
    path = tmp_path / "synthetic.safetensors"
    save_file(model.state_dict(), str(path))
    loader = spandrel.ModelLoader(registry=MODEL_REGISTRY)
    assert "WinkyNet" not in spandrel.MAIN_REGISTRY
    descriptor = loader.load_from_file(str(path)).eval()
    assert descriptor.architecture.id == "WinkyNet"
    assert descriptor.scale == 4 and not descriptor.supports_half
    image = torch.rand(1, 3, 5, 7)
    with torch.inference_mode():
        expected = model(image).clamp(0, 1)
        actual = descriptor(image)
    assert actual.shape == (1, 3, 20, 28)
    torch.testing.assert_close(actual, expected)
    state = model.state_dict()
    state["tail.weight"] = torch.empty(3, 1, 3, 3)
    with pytest.raises(ValueError, match="Unsupported or damaged WinkyNet"):
        loader.load_from_state_dict(state)


@pytest.mark.parametrize("model_id", IDS)
def test_real_winky_inference_engine_cpu_mps(model_id, tmp_path):
    # Explicit fixture directory; never downloads or probes an installed user's models.
    directory = os.getenv("LOCALSR_WINKY_TEST_WEIGHTS")
    if not directory:
        pytest.skip("Set LOCALSR_WINKY_TEST_WEIGHTS to the verified upstream fixture directory")
    entry = CATALOG_BY_ID[model_id]
    path = Path(directory) / entry.filename
    assert path.stat().st_size == entry.size_bytes
    with path.open("rb") as f:
        assert hashlib.file_digest(f, "sha256").hexdigest() == entry.sha256
    adapter = ModelAdapter(allow_unverified_checkpoints=False)
    info = adapter.inspect(str(path))
    assert info.architecture == "WinkyNet" and info.scale == 4 and not info.half_supported
    source = np.random.default_rng(42).integers(0, 256, (33, 45, 3), dtype=np.uint8)
    source_path = tmp_path / "source.png"
    Image.fromarray(source).save(source_path)
    outputs = {}
    devices = ["cpu"]
    if torch.backends.mps.is_available():
        devices.append("mps")
    for device in devices:
        engine = InferenceEngine(ModelAdapter(allow_unverified_checkpoints=False))
        result = engine.process_image(
            img_data=ImageManager().load(str(source_path)),
            model_info=info,
            model_path=str(path),
            device_str=device,
            precision_str="fp32",
            tile_size=128,
            halo=entry.recommended_halo,
            cancel_event=threading.Event(),
            progress_callback=lambda *_: None,
            safe_memory=False,
        )
        try:
            outputs[device] = np.array(result.get_array())
            assert outputs[device].shape == (3, 132, 180)
            assert np.isfinite(outputs[device]).all()
        finally:
            result.cleanup()
        del engine
    if "mps" in outputs:
        diff = np.abs(outputs["cpu"].astype(np.float32) - outputs["mps"].astype(np.float32))
        assert diff.max() <= 1, "CPU/GPU outputs differ by more than one 8-bit level"
