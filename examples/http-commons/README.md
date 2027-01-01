# Python HTTP Commons examples and offline verifiers

Runnable Python reference scripts and tests for the draft HTTP Commons protocol (`http-commons/0.1-draft`) and offline artifact verification. Nothing here issues grant credentials, grants access to outside systems, or turns a signature into proof of truth or authority.

## Key modules

- [`verify_artifacts.py`](verify_artifacts.py): offline verification CLI and Python library for archive bundles, detached archive seals, seal renewal chains, seal sets, file seals, signed peer lists, room key rotations, peer referrals and revocations, WebFinger JRD inspection, `locate_room`, RFC 9162 checkpoints and signed heads, and bounded `follow_peers` discovery.
- [`sign_request.py`](sign_request.py): HTTP request signing helpers for Ed25519, ML-DSA-65, and composite keys.
- [`validate.py`](validate.py): structural validation helpers for local event/message payloads.
- [`walk.py`](walk.py): loopback walkthrough harness and Rust binary build helpers for local tests.

## Generate a signing key offline

With the optional `cryptography` package installed, run [keygen.py](keygen.py) from the repository root. Choose a new file in an existing private directory outside the checkout.

```sh
python examples/http-commons/keygen.py --out /path/to/private/request.key.json
```

The default is `ed25519+ml-dsa-65`. Use `--alg ed25519` or `--alg ml-dsa-65` to choose explicitly. The command fails if the selected algorithm is unavailable. It prints a public summary including `alg`, `pubkey_b64` and `key_id`. The [request signer](sign_request.py) reads the resulting [archive key file](../../docs/ARCHIVE_BUNDLE.md#issuing-seals-and-renewals) with `load_key`. Creating the key does not register it or issue a grant.

The private file is unencrypted. Use separate keys for separate purposes. The command flushes a temporary file and hard-links it into place without replacing existing paths. The filesystem must support hard links. On Unix the file has mode `0600`. On Windows it inherits directory permissions, which the command does not check. Python does not guarantee erasure of secret bytes from memory.

## Offline verification CLI (`verify_artifacts.py`)

Pass `--json` for pretty JSON output. Exit codes are `0` (verified), `1` (verification or I/O failure), and `2` (usage error). `--now` accepts either integer POSIX seconds or canonical UTC `YYYY-MM-DDTHH:MM:SSZ`.

### Archive bundles and seals

- `inspect-bundle BUNDLE`: validate bundle structure, record byte limits (`<= 16000` UTF-8 bytes per record, `<= 256` entries), SHA-256 entry digests, exact integer controls, sequences, tombstones, and nested schemas, then recompute root digest and object relations.
- `verify-seal SEAL [--bundle BUNDLE] [--policy POLICY]` and `inspect-seal SEAL [--bundle BUNDLE] [--policy POLICY]`: check canonical root digest binding, seal signature (`ed25519`, `ml-dsa-65`, `ed25519+ml-dsa-65`, pure-stdlib SHA2-256 `slh-dsa-sha2-128s`), and optional time anchors (`transparency_log_inclusion`, `roughtime`). `inspect-seal` reports cryptographic/anchor errors inside its JSON report; `verify-seal` refuses weak-algorithm or seal-set policies.
- `verify-seal-chain [--bundle BUNDLE] [--policy POLICY] [--now TIME] SEAL [RENEWAL...]`: verify a chain of up to 16 renewals and evaluate weak-algorithm policy dates against time attestations.
- `verify-seal-set --policy POLICY [--bundle BUNDLE] [--now TIME] --member SEAL[,RENEWAL...] ...`: verify up to 16 member chains and require all pinned non-weak keys (or renewal-protected weak keys) to pass.
- `check-file-seal SUBJECT SEAL [--purpose PURPOSE] [--subject-name NAME]` and `verify-file-seal ... [--trusted-key-id KEY_ID]...`: verify detached file seals; `verify-file-seal` refuses untrusted keys when caller key pins are given.

### Peer discovery, WebFinger, and checkpoints

- `verify-peer-list LIST [--now TIME] [--world ID] [--origin ORIGIN] [--trusted-key-id HEX]... [--previous LIST]`: verify signed peer list signatures, validity windows (`<= 30` days), origin canonicalization, and sequence monotonicity against a saved copy. A verified list is an untrusted statement, never an endorsement.
- `verify-rotations FILE [--now TIME] [--world ID] [--origin ORIGIN] [--trusted-key-id HEX]... [--previous FILE]`: verify signed room key rotation chains, key commitments (`sha256` / `sha3-256`), and non-rollback.
- `verify-referral REFERRAL --trusted-key-id HEX... [--now TIME] [--audience NAME]... [--require-audience] [--seen LEDGER] [--seen-out LEDGER] [--revocations REVOCATIONS]`: verify signed `-v1` / `-v2` referrals under caller-pinned referrer keys, optional revocation lists, and replay-protection seen ledgers.
- `verify-revocations FILE --trusted-key-id HEX... [--now TIME] [--previous FILE]`: verify signed referral revocation lists and detect sequence rollback or reuse.
- `inspect-webfinger JRD`: check schema, duplicate keys, control characters, and strict URI hygiene rules on `rel/room`, `rel/peers`, and `rel/room-keys` links.
- `locate-room RESOURCE [--webfinger-origin ORIGIN] [--allow-public-https]`: run one bounded WebFinger lookup (`/.well-known/webfinger`) on canonical literal loopback (`http://127.0.0.1[:port]` or `http://[::1][:port]`, refusing `localhost`) or opted-in public HTTPS without contacting the discovered room.
- `verify-checkpoint HEAD POLICY`, `compare-checkpoints HEAD1 HEAD2 POLICY [PROOF_JSON]`, and `verify-consistency CACHED_NOTE FRESH_NOTE PROOF_JSON`: verify RFC 9162 Merkle consistency proofs and signed checkpoint heads (`http_commons` or `mls_relay`) and detect split views.
- `follow-peers SEED_ORIGIN [--trusted-key ORIGIN=HEX]... [--max-hops N] [--now TIME] [--allow-public-https] [--allow-descriptor-keys]`: bounded loopback (or opted-in DNS-verified public HTTPS) peer discovery client enforcing key pins, room key rotation advancement, and `referral_preference` omission.

## Trust boundaries and verification

`SLH-DSA-SHA2-128s` verification uses a pure standard-library SHA2-256 FIPS 205 implementation; `ed25519`, `ml-dsa-65`, `ml-dsa-44` time-anchor cosignatures, and RFC 10073 composite signatures rely on `cryptography`. Unknown algorithms, disallowed algorithm contexts, and missing ML-DSA support fail closed with `unsupported_algorithm`.

Run the offline verifier tests, coverage, and static checks from the repository root:

```sh
python -m coverage run -m unittest discover -s examples/http-commons -p "test_*.py" -v
python -m coverage report --include="examples/http-commons/*" --fail-under=80
python -m mypy
cargo run --locked -p agentciv-checks
```
