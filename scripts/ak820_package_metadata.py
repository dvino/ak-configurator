"""Read-only editor metadata matched to the published AK820 beta.6 main build."""
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RELEASE = "v0.6.0-beta.6"
METADATA_SHA256 = "2906dee1f52483f582df8f81be064b7e05a559d710164f9f615aabbee303ea49"


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def public_inputs(root=ROOT):
    data = (root / "assets/ak820/beta6-main.json").read_bytes()
    if sha256(data) != METADATA_SHA256:
        raise ValueError("Candidate metadata differs from pinned beta.6 main")
    metadata = json.loads(data)
    if (metadata.get("profile") != "main" or metadata.get("installable") is not False
            or metadata.get("release_approved") is not False):
        raise ValueError("Unexpected beta.6 candidate metadata")
    return {"offline/beta6-main.json": data}


def runtime_identity():
    metadata = json.loads(public_inputs()["offline/beta6-main.json"])
    identity = metadata["settings_identity"]
    return {"candidate_release": RELEASE,
            "candidate_definition_sha256": METADATA_SHA256,
            "candidate_ihx_sha256": identity["ihx_sha256"],
            "candidate_packed_code_sha256": identity["code_sha256"]}


def provenance():
    return {"format": "ak-configurator-candidate-firmware-provenance-1",
            "source": "Read-only editor metadata matched to AK820 v0.6.0-beta.6. "
                      "It grants no installation or settings write permission.",
            "release": RELEASE, "profile": "main", "installable": False,
            "metadata_sha256": METADATA_SHA256, **runtime_identity()}


def provenance_bytes():
    return (json.dumps(provenance(), indent=2, sort_keys=True) + "\n").encode()
