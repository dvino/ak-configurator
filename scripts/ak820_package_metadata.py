"""Separate the read-only editor definition from the checked keyboard update."""
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RELEASE = "v0.7.0-beta.1"
METADATA_SHA256 = "4dffc159a1f095f87faaa5252fb178bf9b806aa138964d70c52d8fb3285cc8cf"


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def public_inputs(root=ROOT):
    data = (root / "assets/ak820/beta0701-main.json").read_bytes()
    if sha256(data) != METADATA_SHA256:
        raise ValueError("Candidate metadata differs from pinned 0.7.0-beta.1 main")
    metadata = json.loads(data)
    if (metadata.get("profile") != "main" or metadata.get("installable") is not False
            or metadata.get("release_approved") is not False):
        raise ValueError("Unexpected 0.7.0-beta.1 candidate metadata")
    return {"offline/beta0701-main.json": data}


def embedded_update():
    receipt = json.loads((ROOT / "docs/session-evidence/BETA0701-KEYBOARD.json").read_bytes())
    if (receipt["tag"] != RELEASE or receipt.get("editor_grants_installation") is not False
            or receipt.get("release_approved") is not True
            or receipt.get("flashing_authorized") is not True
            or receipt.get("settings_writes_authorized") is not False
            or receipt.get("physical_check") is not False):
        raise ValueError("Unexpected keyboard release receipt or permissions")
    files = {}
    for name in ("release-catalog.json", "capability-catalog.json",
                 "firmware-matrix.json", "firmware-bundle.zip"):
        data = (ROOT / "assets/ak820" / ("beta0701-" + name)).read_bytes()
        files[name] = {"size": len(data), "sha256": sha256(data)}
        if files[name] != receipt["assets"][name]:
            raise ValueError(f"Embedded update asset differs from the published release: {name}")
    return files


def runtime_identity():
    metadata = json.loads(public_inputs()["offline/beta0701-main.json"])
    identity = metadata["settings_identity"]
    files = embedded_update()
    return {"candidate_release": RELEASE,
            "embedded_release_catalog_sha256": files["release-catalog.json"]["sha256"],
            "embedded_bundle_sha256": files["firmware-bundle.zip"]["sha256"],
            "candidate_definition_sha256": METADATA_SHA256,
            "candidate_ihx_sha256": identity["ihx_sha256"],
            "candidate_packed_code_sha256": identity["code_sha256"]}


def provenance():
    return {"format": "ak-configurator-firmware-provenance-2",
            "source": "https://github.com/dvino/ak820/tree/" + RELEASE,
            "release": RELEASE, "profile": "main", "editor_grants_installation": False,
            "embedded_update": {"assets": embedded_update(), "published_target": True,
                                "requires_device_check": True, "requires_physical_hold": True,
                                "hardware_validated": False},
            "metadata_sha256": METADATA_SHA256, **runtime_identity()}


def provenance_bytes():
    return (json.dumps(provenance(), indent=2, sort_keys=True) + "\n").encode()
