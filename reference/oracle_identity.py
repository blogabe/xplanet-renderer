"""Identity and saved-receipt checks shared by the live 1.6.2 oracle lanes."""
import hashlib
import json
from pathlib import Path
import subprocess


def require_legacy_oracle(executable, candidate, receipt_name):
    actual = digest(executable)
    if actual == digest(candidate):
        raise ValueError("the candidate and original must be independent executables")
    record = read_receipt(receipt_name)
    expected = record.get("oracle_binary_sha256") or record.get("oracle_sha256") or record.get("verified_oracle_binary_sha256")
    if expected and actual != expected:
        raise ValueError("original executable does not match the saved receipt identity")
    result = subprocess.run([executable, "-version"], capture_output=True, timeout=15)
    if result.returncode or b"Xplanet 1.6.2" not in result.stdout.splitlines():
        raise ValueError("expected an Xplanet 1.6.2 reference executable")


def digest(path):
    with open(path, "rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def read_receipt(name):
    return json.loads((Path(__file__).parent / "receipts" / name).read_text())


def pinned_cases(name):
    return read_receipt(name)["cases"]


def require_pinned_input(path, name, key):
    if digest(path) != read_receipt(name)[key]:
        raise ValueError(f"{key} does not match the saved receipt identity")


def require_receipt(actual, expected):
    if actual != expected:
        # Keep the existing detailed comparison output, but never let an
        # exact live comparison silently replace the published pixel receipt.
        raise ValueError("live comparison differs from the saved pixel receipt")
