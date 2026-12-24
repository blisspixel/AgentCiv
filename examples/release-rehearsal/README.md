# Consumer release verification and key-rotation rehearsal (#499)

Rehearses first-time consumer verification against unpublished, synthetic release candidates using `agentciv-archive --features pq-seal`.

## Separate verdicts

1. `byte_integrity`: checks `SHA256SUMS` digests for `VERSION`, `SOURCE_COMMIT`, and target asset, enforces minimum version without rollback, and never executes unverified candidates.
2. `build_provenance`: validates build repository, workflow (`.github/workflows/release.yml`), ref, and source commit when supplied offline, or reports `unavailable_offline` honestly.
3. `publisher_approval`: checks pinned `keyset.json` digest, validates `verify-release-keys` transition and retirement signatures, and requires valid file seals from every active key (`ed25519+ml-dsa-65` and `slh-dsa-sha2-128s`).

All keys and manifests produced during rehearsal are temporary test-only fixtures. No project production release key or published seal is created or modified.

## Verification

```sh
python -m coverage run --source=examples/release-rehearsal -m unittest examples/release-rehearsal/test_verify_release_consumer.py -v
python -m coverage report --include="examples/release-rehearsal/verify_release_consumer.py" --fail-under=80
python -m mypy
```
