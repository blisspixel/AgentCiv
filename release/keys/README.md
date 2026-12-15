# Release keys

No release key has been created yet. [keyset.json](keyset.json) is in the state `no_release_key` with an empty list, no release has been sealed, and nothing in this directory is a key.

This directory is where the public halves of the offline release signing keys will be published. The format, the checks, and the verification job are implemented and tested with public test keys only. Creating the keys is an owner action described in [docs/RELEASE_SIGNING.md](../../docs/RELEASE_SIGNING.md).

## What belongs here

| Path | Content |
| --- | --- |
| `keyset.json` | The release key set, `agentciv-release-keys/0.1-draft` ([schema](../../schemas/release-keys.schema.json)). Public keys, key ids, algorithms, `not_before`, and status. |
| `transitions/<name>.json` | A release key statement with action `add` or `retire` ([schema](../../schemas/release-key-statement.schema.json)) for each key added after the first ones or retired in a planned rotation. |
| `transitions/<name>.<key id>.seal.json` | A file seal ([schema](../../schemas/file-seal.schema.json)) over that statement, one per signing key. |
| `revocations/<name>.json` | A release key statement with action `revoke`, published only when a key is revoked. |
| `revocations/<name>.<key id>.seal.json` | A file seal over that statement. |

Secret key files, passphrases, and encrypted key backups never belong here or anywhere else in the repository, an issue, a pull request, a workflow, or a CI secret. The repository checker refuses files in this directory that look like key material.

## Rules

1. Each `key_id` is `SHA-256(alg || ":" || public key bytes)` in lowercase hex, the same value a seal carries.
2. Keys introduced as `genesis` come first. They are trusted on first use through this repository's history. Nothing in the file can prove them, so a verifier should read the key set at a commit it has reason to trust.
3. A key added later must name a transition statement that repeats its public fields. That statement must carry a valid file seal from the new key (it shows the new key exists and agrees) and from at least one key listed earlier that is not revoked (it shows a holder of an existing key approved the addition).
4. `status` is `active`, `retired`, or `revoked`. A release manifest needs a valid seal from every `active` key. A `retired` key is no longer required and may still seal a statement that adds a key; retiring a key in `release/keys` requires a `retire` statement under `transitions/` whose `created_at` matches `status_changed_at` and that carries a valid file seal from the retired key itself. A `revoked` key counts for nothing, including seals it made before it was revoked, because `sealed_at` is only the signer's claim.
5. A revoked key in `release/keys` must name a revocation statement under `revocations/` carrying a valid file seal from the revoked key itself (either made when revoking or pre-made at key creation per section 2.5 of `docs/RELEASE_SIGNING.md`). Verifier succession (`decide-release-trust --previous-keys`) refuses unsigned status changes and revocations sealed only by a sibling key so one compromised key cannot drop another required key.

## What checks this directory

- `cargo run --locked -p agentciv-checks` validates `keyset.json` against its schema and checks the structure of every statement and seal file it names: names, digests, lengths, purposes, key ids, and that no stray or secret-looking file is present. It does not verify signatures.
- `cargo run --locked -p agentciv-archive --features pq-seal -- verify-release-keys release/keys` verifies the signatures. CI runs it on every change.
- The `release-seal` job of the published release verification workflow reads `keyset.json` at a release's source commit and requires a seal over `SHA256SUMS` from every active key listed there.

These checks show that one copy of the key set is consistent and that additions were approved by a holder of an existing key. They do not show who holds a key.
