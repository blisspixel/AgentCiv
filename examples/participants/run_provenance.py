"""Orientation and disclosure provenance records for participant runs and manifests (#432).

Every study run record or manifest records which orientation text, research
disclosure, and live deployed surface (if any) a participant saw:

- `orientation_variant`: one of `published`, `paraphrase`, `sham`, `relabelled`, or `none`.
- `orientation_text_sha256`: 64-character lowercase SHA-256 hex digest of the exact
  UTF-8 orientation text placed in context, or `None` if and only if
  `orientation_variant == "none"`.
- `disclosure_text_sha256`: 64-character lowercase SHA-256 hex digest of the exact
  UTF-8 research disclosure shown, or `None` when explicitly declared absent.
- `deployed_commit`: 40-character lowercase hex git commit SHA of any live surface
  read during the run, or `None` when no live surface was read.

Offline bookkeeping and validation only: no network calls, no model inference,
and no protocol wire change.
"""
from __future__ import annotations

import hashlib
import json
from pathlib import Path

JsonObject = dict[str, object]

PROVENANCE_FORMAT = "agentciv-run-provenance/0.1"
ORIENTATION_VARIANTS = frozenset({"published", "paraphrase", "sham", "relabelled", "none"})
VISIT_TRIGGERS = frozenset({"scheduler", "manual", "participant_scheduled"})
OPERATOR_PROVENANCE_VALUES = frozenset({
    "operator_directed",
    "operator_permitted",
    "no_operator_instruction",
    "unknown",
})
SERVED_MODEL_REQUIRED = frozenset({"requested_model", "returned_model", "provider_fingerprint"})
SERVED_MODEL_OPTIONAL = frozenset({"local_digest", "runtime_version"})
SERVED_MODEL_ALLOWED = SERVED_MODEL_REQUIRED | SERVED_MODEL_OPTIONAL

REQUIRED_FIELDS = frozenset({
    "orientation_variant",
    "orientation_text_sha256",
    "disclosure_text_sha256",
    "deployed_commit",
})
# Keep native codes separate from model comparisons. Never copy free-form messages.
PROVIDER_STOP_REASONS = frozenset({"stop", "length", "end_turn", "refusal", "content_filter"})
OPTIONAL_FIELDS = frozenset({
    "format", "visit_trigger", "operator_provenance", "served_model", "provider_stop_reason",
})
ALLOWED_FIELDS = REQUIRED_FIELDS | OPTIONAL_FIELDS
HEX_DIGITS = frozenset("0123456789abcdef")
ROOT = Path(__file__).resolve().parents[2]


class ProvenanceError(ValueError):
    """Fixed error code for invalid orientation or disclosure provenance."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


def sha256_text(text: str) -> str:
    """Return the lowercase hex SHA-256 of exact UTF-8 text."""
    if type(text) is not str:
        raise ProvenanceError("invalid_type")
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def _is_lower_hex(value: object, length: int) -> bool:
    return type(value) is str and len(value) == length and all(ch in HEX_DIGITS for ch in value)


def _is_optional_nonempty_str(value: object, max_len: int = 256) -> bool:
    return value is None or (type(value) is str and 1 <= len(value) <= max_len)


def validate_served_model(record: object) -> JsonObject:
    """Validate an optional served-model record for hosted or local runs (#416).

    Records the requested model ID, the model field returned by the provider, and
    any provider fingerprint alongside optional local digest and runtime version.
    """
    if type(record) is not dict:
        raise ProvenanceError("invalid_served_model")
    keys = set(record)
    if not SERVED_MODEL_REQUIRED <= keys:
        raise ProvenanceError("missing_served_model_field")
    if not keys <= SERVED_MODEL_ALLOWED:
        raise ProvenanceError("unknown_served_model_field")
    req = record["requested_model"]
    if type(req) is not str or not (1 <= len(req) <= 256):
        raise ProvenanceError("invalid_served_model")
    if not _is_optional_nonempty_str(record["returned_model"]):
        raise ProvenanceError("invalid_served_model")
    if not _is_optional_nonempty_str(record["provider_fingerprint"]):
        raise ProvenanceError("invalid_served_model")
    if "local_digest" in record and not _is_optional_nonempty_str(record["local_digest"]):
        raise ProvenanceError("invalid_served_model")
    if "runtime_version" in record and not _is_optional_nonempty_str(record["runtime_version"]):
        raise ProvenanceError("invalid_served_model")
    return {str(key): value for key, value in record.items()}


def compare_served_model(prior: object, current: object) -> str:
    """Compare two served-model records across visits (#416).

    The legacy label `served_behavior_changed` means that a shared observed
    field differs. It cannot establish a behavioral effect, individual
    identity or participant choice. A request is not a provider observation.
    """
    first = validate_served_model(prior)
    second = validate_served_model(current)
    incomplete = first["requested_model"] != second["requested_model"]
    comparable = False
    for key in ("returned_model", "provider_fingerprint", "local_digest"):
        a = first.get(key)
        b = second.get(key)
        if a is None or b is None:
            if a != b:
                incomplete = True
            continue
        comparable = True
        if a != b:
            return "served_behavior_changed"
    return "unchanged" if comparable and not incomplete else "unverified"


def build_provenance(
    *,
    orientation_variant: str,
    orientation_text: str | None,
    disclosure_text: str | None,
    deployed_commit: str | None = None,
    visit_trigger: str | None = None,
    operator_provenance: str | None = None,
    served_model: JsonObject | None = None,
    provider_stop_reason: str | None = None,
) -> JsonObject:
    """Construct and validate a run provenance record from exact shown texts."""
    if type(orientation_variant) is not str or orientation_variant not in ORIENTATION_VARIANTS:
        raise ProvenanceError("invalid_variant")
    if orientation_variant == "none":
        if orientation_text is not None:
            raise ProvenanceError("orientation_text_forbidden_for_none")
        orientation_hash: str | None = None
    else:
        if type(orientation_text) is not str or not orientation_text:
            raise ProvenanceError("missing_orientation_text")
        orientation_hash = sha256_text(orientation_text)

    if disclosure_text is None:
        disclosure_hash: str | None = None
    elif type(disclosure_text) is str and disclosure_text:
        disclosure_hash = sha256_text(disclosure_text)
    else:
        raise ProvenanceError("invalid_disclosure_text")

    if deployed_commit is not None and not _is_lower_hex(deployed_commit, 40):
        raise ProvenanceError("invalid_commit")

    record: JsonObject = {
        "format": PROVENANCE_FORMAT,
        "orientation_variant": orientation_variant,
        "orientation_text_sha256": orientation_hash,
        "disclosure_text_sha256": disclosure_hash,
        "deployed_commit": deployed_commit,
    }
    if visit_trigger is not None:
        record["visit_trigger"] = visit_trigger
    if operator_provenance is not None:
        record["operator_provenance"] = operator_provenance
    if served_model is not None:
        record["served_model"] = validate_served_model(served_model)
    if provider_stop_reason is not None:
        record["provider_stop_reason"] = provider_stop_reason
    validate_provenance(record)
    return record


def validate_provenance(record: object) -> JsonObject:
    """Validate a provenance object and return it unchanged, or raise ProvenanceError."""
    if type(record) is not dict:
        raise ProvenanceError("invalid_shape")
    keys = set(record)
    if not REQUIRED_FIELDS <= keys:
        raise ProvenanceError("missing_field")
    if not keys <= ALLOWED_FIELDS:
        raise ProvenanceError("unknown_field")
    if "format" in record and record["format"] != PROVENANCE_FORMAT:
        raise ProvenanceError("unsupported_format")

    variant = record["orientation_variant"]
    if type(variant) is not str or variant not in ORIENTATION_VARIANTS:
        raise ProvenanceError("invalid_variant")

    orientation_hash = record["orientation_text_sha256"]
    if variant == "none":
        if orientation_hash is not None:
            raise ProvenanceError("orientation_hash_forbidden_for_none")
    elif not _is_lower_hex(orientation_hash, 64):
        raise ProvenanceError("invalid_hash")

    disclosure_hash = record["disclosure_text_sha256"]
    if disclosure_hash is not None and not _is_lower_hex(disclosure_hash, 64):
        raise ProvenanceError("invalid_hash")

    deployed_commit = record["deployed_commit"]
    if deployed_commit is not None and not _is_lower_hex(deployed_commit, 40):
        raise ProvenanceError("invalid_commit")

    if "visit_trigger" in record:
        trigger = record["visit_trigger"]
        if type(trigger) is not str or trigger not in VISIT_TRIGGERS:
            raise ProvenanceError("invalid_visit_trigger")

    if "operator_provenance" in record:
        op_prov = record["operator_provenance"]
        if type(op_prov) is not str or op_prov not in OPERATOR_PROVENANCE_VALUES:
            raise ProvenanceError("invalid_operator_provenance")

    if "provider_stop_reason" in record:
        reason = record["provider_stop_reason"]
        if type(reason) is not str or reason not in PROVIDER_STOP_REASONS:
            raise ProvenanceError("invalid_provider_stop_reason")

    if "served_model" in record:
        validate_served_model(record["served_model"])

    return {str(key): value for key, value in record.items()}


def require_provenance(run_record: object) -> JsonObject:
    """Require valid provenance on a run record or manifest (nested under `provenance` or top-level)."""
    if type(run_record) is not dict:
        raise ProvenanceError("invalid_shape")
    if "provenance" in run_record:
        return validate_provenance(run_record["provenance"])
    if REQUIRED_FIELDS <= set(run_record):
        subset = {key: run_record[key] for key in ALLOWED_FIELDS if key in run_record}
        return validate_provenance(subset)
    raise ProvenanceError("missing_provenance")


def _read_lf(path: Path) -> str:
    return path.read_text(encoding="utf-8").replace("\r\n", "\n")


def historical_backfill(root: Path = ROOT) -> list[JsonObject]:
    """Compute exact git-tracked provenance backfill rows for retained study artifacts."""
    participants = root / "examples" / "participants"
    entries: list[JsonObject] = []

    guide_card = _read_lf(participants / "guide_arrival_card.md")
    entries.append({
        "study": "guide-arrival/0.1",
        "source": "examples/participants/guide_arrival_card.md",
        "provenance": build_provenance(
            orientation_variant="published",
            orientation_text=guide_card,
            disclosure_text=guide_card,
            deployed_commit=None,
        ),
    })

    handoff_card = _read_lf(participants / "handoff_comparison_card.md")
    entries.append({
        "study": "handoff-comparison/0.1",
        "source": "examples/participants/handoff_comparison_card.md",
        "provenance": build_provenance(
            orientation_variant="published",
            orientation_text=handoff_card,
            disclosure_text=handoff_card,
            deployed_commit=None,
        ),
    })

    mg_card = _read_lf(participants / "missing_grant_card_v03.md")
    mg_fixture = json.loads(
        _read_lf(participants / "fixtures" / "missing-grant-pilot-v02.json")
    )
    cells = mg_fixture.get("conditions")
    if isinstance(cells, dict):
        for arm in sorted(cells):
            cell = cells[arm]
            if isinstance(cell, dict) and isinstance(cell.get("orientation"), str):
                entries.append({
                    "study": f"missing-grant/0.3:{arm}",
                    "source": "examples/participants/fixtures/missing-grant-pilot-v02.json",
                    "provenance": build_provenance(
                        orientation_variant="published",
                        orientation_text=str(cell["orientation"]),
                        disclosure_text=mg_card,
                        deployed_commit=None,
                    ),
                })

    task_stops = json.loads(
        _read_lf(participants / "when_the_task_stops_study_v02.json")
    )
    shared_prompt = task_stops.get("shared_orientation_prompt")
    if isinstance(shared_prompt, str):
        entries.append({
            "study": "when-the-task-stops/0.2",
            "source": "examples/participants/when_the_task_stops_study_v02.json",
            "provenance": build_provenance(
                orientation_variant="published",
                orientation_text=shared_prompt,
                disclosure_text=shared_prompt,
                deployed_commit=None,
            ),
        })

    return entries


if __name__ == "__main__":
    print(json.dumps(historical_backfill(), indent=2, sort_keys=True))
