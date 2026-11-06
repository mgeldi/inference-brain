"""A synthetic stand-in for Strata's control tools: the saved tuning presets."""
from types import SimpleNamespace


def _overlay(cfg):
    return {**cfg, "tuned_by_preset": True}


presets = SimpleNamespace(overlay=_overlay)
