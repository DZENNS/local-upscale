"""Fused inference adaptation of WinkyNet v2.0 (Apache-2.0).

Copyright 2026 Luca Castelli (zyromay / Winky).
Modified for LocalSR: only the fused FP32 model from the release is instantiated,
with no training branches, random fusion or ONNX export-specific behavior.
See LICENSE and NOTICE in this directory.
"""
from __future__ import annotations

import torch
from torch import nn
from torch.nn import functional as F


class FusedConv(nn.Module):
    def __init__(self, channels: int) -> None:
        super().__init__()
        self.fused = nn.Conv2d(channels, channels, 3, padding=1)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        return self.fused(x)


class Block(nn.Module):
    def __init__(self, channels: int) -> None:
        super().__init__()
        self.dw = nn.Conv2d(channels, channels, 7, padding=3, groups=channels)
        self.value = nn.Conv2d(channels, channels, 1)
        self.gate = nn.Conv2d(channels, channels, 1)
        self.down = nn.Conv2d(channels, channels, 1)
        self.local = FusedConv(channels)
        self.mix = nn.Conv2d(channels, channels, 1)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        d = self.dw(x)
        x = x + self.down(self.value(d) * torch.sigmoid(self.gate(d)))
        return x + self.mix(F.relu(self.local(x)))


class Detail(nn.Module):
    def __init__(self, channels: int) -> None:
        super().__init__()
        self.a = FusedConv(channels)
        self.b = FusedConv(channels)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        return x + self.b(F.relu(self.a(x)))


class WinkyNet(nn.Module):
    """The two exact fused WinkyUpscaler2 variants, with gain already baked into weights."""

    def __init__(self, *, detailed: bool) -> None:
        super().__init__()
        dim, blocks, detail, pre, post, a, b = (
            (192, 20, 64, 1, 2, 32, 16) if detailed else (128, 7, 32, 0, 1, 16, 8)
        )
        self.head = nn.Conv2d(3, detail, 3, padding=1)
        self.pre = nn.Sequential(*(Detail(detail) for _ in range(pre)))
        self.to_half = nn.Conv2d(detail, dim, 2, stride=2)
        self.trunk = nn.Sequential(*(Block(dim) for _ in range(blocks)))
        self.to_full = nn.Sequential(nn.Conv2d(dim, detail * 4, 1), nn.PixelShuffle(2))
        self.post = nn.Sequential(*(Detail(detail) for _ in range(post)))
        self.up = nn.Sequential(
            nn.Conv2d(detail, a * 4, 3, padding=1),
            nn.PixelShuffle(2),
            nn.ReLU(),
            nn.Conv2d(a, b * 4, 3, padding=1),
            nn.PixelShuffle(2),
            nn.ReLU(),
        )
        self.tail = nn.Conv2d(b, 3, 3, padding=1)

    def forward(self, image: torch.Tensor) -> torch.Tensor:
        h, w = image.shape[-2:]
        if h % 2 or w % 2:
            image = F.pad(image, (0, w % 2, 0, h % 2), mode="replicate")
        f = self.pre(self.head(image - 0.45))
        t = self.to_half(f)
        f = f + self.to_full(self.trunk(t) + t)
        residual = self.tail(self.up(self.post(f)))
        base = F.interpolate(image.float(), scale_factor=4.0, mode="bilinear", align_corners=False)
        return (residual.float() + base)[..., : h * 4, : w * 4]
