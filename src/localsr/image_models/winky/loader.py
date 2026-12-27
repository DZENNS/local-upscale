"""Detect only the two exact published, fused WinkyUpscaler v2 architectures."""
from __future__ import annotations

import torch
from spandrel import Architecture, ArchSupport, ImageModelDescriptor, StateDict
from spandrel.util import KeyCondition

from .arch import WinkyNet

# Fused RepConv keys, half-resolution trunk, and the two-step fine tail distinguish
# WinkyNet from other convolutional architectures.
WINKY_DETECTION_KEYS = (
    "head.weight",
    "to_half.weight",
    "trunk.0.dw.weight",
    "trunk.0.local.fused.weight",
    "to_full.0.weight",
    "post.0.a.fused.weight",
    "up.0.weight",
    "up.3.weight",
    "tail.weight",
)


class WinkyArch(Architecture[WinkyNet]):
    def __init__(self) -> None:
        super().__init__(id="WinkyNet", name="WinkyNet", detect=KeyCondition.has_all(*WINKY_DETECTION_KEYS))

    def load(self, state_dict: StateDict) -> ImageModelDescriptor[WinkyNet]:
        # Never construct an arbitrary huge architecture from untrusted tensor dimensions.
        # Only the verified Fast/Detailed variants and exact key and tensor shapes are accepted.
        variant = tuple(state_dict["head.weight"].shape)
        if variant not in {(32, 3, 3, 3), (64, 3, 3, 3)}:
            raise ValueError("Unsupported WinkyNet variant")
        detailed = variant[0] == 64
        model = WinkyNet(detailed=detailed)
        expected = model.state_dict()
        if expected.keys() != state_dict.keys() or any(
            expected[key].shape != value.shape or value.dtype != torch.float32
            for key, value in state_dict.items()
        ):
            raise ValueError("Unsupported or damaged WinkyNet fused FP32 checkpoint")
        return ImageModelDescriptor(
            model,
            state_dict,
            architecture=self,
            purpose="SR",
            tags=["Detailed" if detailed else "Fast"],
            supports_half=False,
            supports_bfloat16=False,
            scale=4,
            input_channels=3,
            output_channels=3,
        )


def winky_support() -> ArchSupport:
    return ArchSupport.from_architecture(WinkyArch())
