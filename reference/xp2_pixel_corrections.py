"""Accept only the explicitly measured XP2 corrections to a pinned oracle."""

import json
from pathlib import Path

RECEIPT = Path(__file__).resolve().parent / "receipts" / "xp2-specular-white.json"


def candidate_expectations(legacy):
    """Return a new expectation map and the names of intentional corrections."""
    receipt = json.loads(RECEIPT.read_text(encoding="utf-8"))
    expected = legacy.copy()
    for name, entry in receipt["corrected_cases"].items():
        if legacy.get(name) != entry["xplanet_1_6_2_rgb_sha256"]:
            raise ValueError(f"{name}: correction does not identify the current 1.6.2 oracle")
        expected[name] = entry["xp2_rgb_sha256"]
    return expected, receipt["corrected_cases"].keys()
