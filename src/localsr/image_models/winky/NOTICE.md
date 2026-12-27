# WinkyUpscaler 2

- Upstream: [WinkyUpscaler-2 v2.0](https://github.com/zyromay/WinkyUpscaler-2/releases/tag/v2.0)
  (`9305149`), architecture in `winkynet.py`.
- Copyright 2026 Luca Castelli (zyromay / Winky, https://getwinky.me).
- Original code and weights: Apache-2.0, reproduced in LICENSE and NOTICE.
- LocalSR modifications: inference-only version of the already-fused network;
  training branches and the ONNX-only export branch are omitted. The gain baked
  into the published tensors and native RGB 4× inference behavior are preserved.
  Added a Spandrel descriptor restricted to the two released architectures.
- Weight files (not bundled) are downloaded from the original release, with size
  and SHA-256 verified. See the upstream dataset and benchmark documents for
  intended use and limitations.
