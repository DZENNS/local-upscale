"""WinkyUpscaler 2 fused inference implementation and Spandrel adapter."""
from .arch import WinkyNet
from .loader import WINKY_DETECTION_KEYS, WinkyArch, winky_support

__all__ = ["WinkyNet", "WINKY_DETECTION_KEYS", "WinkyArch", "winky_support"]
