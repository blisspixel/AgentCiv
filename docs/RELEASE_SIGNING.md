# Release signing

This page describes offline, post-quantum seals over a native release's `SHA256SUMS` manifest, and the steps the owner follows to create the keys, seal a release, rotate a key, and recover from loss or compromise.

**Status (page written 2026-12-02, release statements updated 2026-12-03).** The file seal format, the release key set format, the commands, the repository checks, the published-release verification job, and the helper script are implemented and tested with public test keys only. **No project release key exists. [release/keys/keyset.json](../release/keys/keyset.json) is empty. No release has been sealed, and `v0.1.5` and earlier never will be**, because a published release is immutable. The commands (`seal-file`, `verify-file-seal`, `verify-file-seal-set`, `verify-release-keys`) are in the published `v0.1.5` archive binary; `v0.1.5` itself was published without a seal, and its `release-seal` verification job reported `not sealed: no release key set at this commit` ([release record](NATIVE_RELEASE_V0_1_5.md)). The first sealed release will exist only after the owner completes sections 2 and 3 and then section 4 for a later release.

## 1. What a release seal is, and what it is not

A release seal is a small JSON file, `SHA256SUMS.<key id>.seal.json`, attached to a GitHub release beside `SHA256SUMS`. It is a [file seal](ARCHIVE_BUNDLE.md#file-seals) (`agentciv-file-seal/0.1-draft`, [schema](../schemas/file-seal.schema.json)): a signature over the manifest's SHA-256 digest, byte length, the name `SHA256SUMS`, and the purpose `agentciv-release-manifest`. Because `SHA256SUMS` lists the digest of every other asset, including `VERSION` and `SOURCE_COMMIT`, a seal over it covers the whole release.

A sealed release carries two seals made with two separate keys on different mathematical foundations:

| Key | Algorithm | Rests on |
| --- | --- | --- |
| `release-hybrid` | `ed25519+ml-dsa-65` (RFC 10073 `id-MLDSA65-Ed25519-SHA512`) | Ed25519 and the ML-DSA-65 structured lattice problem together |
| `release-slh-dsa` | `slh-dsa-sha2-128s` (FIPS 205) | The SHA-256 hash function only |

A verifier requires a valid seal from **every** active key in the [release key set](../release/keys/README.md), so a forger has to break both. Removing one seal makes verification fail.

What the seals show, and their limits:

- **They show** that whoever holds the release keys signed these exact manifest bytes. Since the keys never leave the owner's offline custody, that is the owner's approval of this release.
- **They do not show build provenance.** A seal says nothing about which machine, workflow, or source produced the binaries. The GitHub artifact attestations made by `release.yml` cover that, and their signatures are classical (ECDSA). The two are separate checks, and a careful verifier wants both.
- **They are not evidence of time.** `sealed_at` is the signer's claim. This draft of the file seal carries no time anchor.
- **They do not identify a person.** A key is a key. The key set is trusted on first use through this repository's history.
- **No hardware token holds these keys.** No widely available hardware token or smart card supports ML-DSA or SLH-DSA today, so the keys are software keys protected by passphrase encryption and by being offline. A compromise of the machine while a key is decrypted compromises that key.
- SLH-DSA-SHA2-128s is NIST security category 1. Neither signature library used here ([`ml-dsa`](https://crates.io/crates/ml-dsa), [`fips205`](https://crates.io/crates/fips205)) has had an independent audit. This is not a compliance claim of any kind.

Everything in this procedure is free: `agentciv-archive`, [`age`](https://age-encryption.org/), the GitHub CLI, two USB drives, and paper.

## 2. Create the two keys (once)

Do this on a machine you trust, with full-disk encryption, ideally disconnected from the network for the duration.

**2.1 Build the tool from source at a reviewed commit.** Published binaries up to `v0.1.4` do not contain these commands; the `v0.1.5` archive binary does, but building from a reviewed commit remains the instruction for making keys.

```sh
git clone https://github.com/blisspixel/AgentCiv && cd AgentCiv
cargo build --locked --release -p agentciv-archive --features pq-seal
export PATH="$PWD/target/release:$PATH"
agentciv-archive --help | grep -q seal-file
```

**2.2 Work only in memory-backed storage.** Plain key files must never be written to a disk. On Linux, `$XDG_RUNTIME_DIR` and `/dev/shm` are tmpfs. tmpfs pages can be written to swap, so use encrypted swap or run `sudo swapoff -a` first.

```sh
umask 077
K="${XDG_RUNTIME_DIR:-/dev/shm}/agentciv-release-keys"
mkdir -m 700 "$K"
```

**2.3 Generate both keys.** Each command prints the public part only: `alg`, `key_id`, `pubkey_b64`, `created_at`. Save that output; it is what you publish in step 3.

```sh
agentciv-archive keygen --alg ed25519+ml-dsa-65 --out "$K/release-hybrid.key.json" | tee release-hybrid.public.json
agentciv-archive keygen --alg slh-dsa-sha2-128s --out "$K/release-slh-dsa.key.json" | tee release-slh-dsa.public.json
```

**2.4 Encrypt each key with a passphrase.** Use a long passphrase that exists nowhere else (for example six or more random words). `age -p` asks for it twice; `-a` writes text that can be printed.

```sh
age -p -a -o release-hybrid.key.json.age "$K/release-hybrid.key.json"
age -p -a -o release-slh-dsa.key.json.age "$K/release-slh-dsa.key.json"
```

Use a different passphrase for each key if you can keep both safely. The two `.age` files are the only form in which the keys are ever stored.

**2.5 Make a revocation statement for each key now**, while you hold it. If a key is later lost you can no longer sign with it, and a statement made today still works. Replace `KEY_ID` with the key's `key_id` and use the current time.

```sh
cat > revoke-release-hybrid.json <<'EOF'
{
  "statement_version": "agentciv-release-key-statement/0.1-draft",
  "action": "revoke",
  "key": { "alg": "ed25519+ml-dsa-65", "key_id": "KEY_ID" },
  "created_at": "2027-01-01T00:00:00Z",
  "reason": "unspecified"
}
EOF
agentciv-archive seal-file revoke-release-hybrid.json "$K/release-hybrid.key.json" \
  --purpose agentciv-release-key-statement --out "revoke-release-hybrid.HYBRID_KEY_ID.seal.json"
agentciv-archive seal-file revoke-release-hybrid.json "$K/release-slh-dsa.key.json" \
  --purpose agentciv-release-key-statement --out "revoke-release-hybrid.SLH_KEY_ID.seal.json"
```

Do the same for `revoke-release-slh-dsa.json` (with `"alg": "slh-dsa-sha2-128s"` and that key's id), sealed by both keys. Each seal file is named `<statement name without .json>.<signer key id>.seal.json`. The statement's file name is signed, so keep it unchanged. Format: [release key statement schema](../schemas/release-key-statement.schema.json).

**Do not publish the revocation statements.** Store them with the backups. Anyone who obtains one can only revoke a key, not sign with it, but publishing one by accident ends that key.

**2.6 Back up.** Copy the two `.age` files and the revocation statements with their seals to two USB drives kept in two different places. Print each `.age` file and each revocation statement and seal on paper and store the paper apart from the drives. Keep the passphrases in your password manager and on paper stored apart from the drives and from the printed keys.

**2.7 Test the restore, then erase the plain keys.** Decrypt one backup into memory, confirm the tool accepts it, and remove the working directory.

```sh
age -d -o "$K/check.key.json" /path/to/usb/release-hybrid.key.json.age
printf 'restore test\n' > "$K/probe"
agentciv-archive seal-file "$K/probe" "$K/check.key.json" --out "$K/probe.seal.json" | grep -q "$(jq -r .key_id release-hybrid.public.json)"
rm -rf "$K"
```

## 3. Publish the public keys (once)

Open a pull request that changes two files and nothing else:

- [release/keys/keyset.json](../release/keys/keyset.json): set `"state": "keys_published"` and list both keys. `alg`, `key_id`, and `pubkey_b64` come from the saved `keygen` output. `not_before` is the time from which seals count. Both first keys are `"introduced_by": "genesis"`.

  ```json
  {
    "keyset_version": "agentciv-release-keys/0.1-draft",
    "state": "keys_published",
    "keys": [
      { "name": "release-hybrid", "alg": "ed25519+ml-dsa-65", "key_id": "...", "pubkey_b64": "...",
        "not_before": "2027-01-01T00:00:00Z", "status": "active", "introduced_by": "genesis" },
      { "name": "release-slh-dsa", "alg": "slh-dsa-sha2-128s", "key_id": "...", "pubkey_b64": "...",
        "not_before": "2027-01-01T00:00:00Z", "status": "active", "introduced_by": "genesis" }
    ]
  }
  ```

- [release/keys/README.md](../release/keys/README.md): replace the first paragraph, which says no key exists, with the two key ids and the date. The repository checker fails if the wording and the key set disagree.

Check locally, then merge through the normal review:

```sh
cargo run --locked -p agentciv-checks
cargo run --locked -p agentciv-archive --features pq-seal -- verify-release-keys release/keys
```

Update this page's status paragraph and the release integrity rows in [POST_QUANTUM.md](POST_QUANTUM.md) in the same pull request. Also state both key ids somewhere outside this repository that you control, so a reader can compare. A second publication channel on the website is planned and not built.

**Bootstrap honesty.** The first two keys are trusted on first use. Nothing but the repository history and your own statement elsewhere vouches for them. From then on, the checks make it impossible to add a key without a signature from an existing one.

From the first release whose source commit contains the non-empty key set, the published-release verification requires both seals. Merge this pull request before running `release.yml` for the first release you intend to seal.

## 4. Seal a release (every release)

The seals must be attached while the release is still a draft. After publication GitHub makes the release immutable and nothing can be added.

1. Run the `Native release candidate` workflow with `create_draft: true`, as today. It leaves the draft unsealed. It never holds a key.

2. Decrypt both keys into memory-backed storage.

   ```sh
   umask 077
   K="${XDG_RUNTIME_DIR:-/dev/shm}/agentciv-release-keys" && mkdir -m 700 "$K"
   age -d -o "$K/release-hybrid.key.json" /path/to/usb/release-hybrid.key.json.age
   age -d -o "$K/release-slh-dsa.key.json" /path/to/usb/release-slh-dsa.key.json.age
   ```

3. Download, check, seal, verify, and upload. The helper does all of it and refuses on any mismatch. Run it first with `--dry-run`, which does everything except the upload.

   ```sh
   V=v0.1.6
   python3 release/seal_release.py "$V" --workdir "$K/$V" \
     --key "$K/release-hybrid.key.json" --key "$K/release-slh-dsa.key.json" --dry-run
   rm -rf "$K/$V"
   python3 release/seal_release.py "$V" --workdir "$K/$V" \
     --key "$K/release-hybrid.key.json" --key "$K/release-slh-dsa.key.json"
   ```

   The helper needs `gh` (signed in), `agentciv-archive` built with `pq-seal` on `PATH`, and a checkout whose `release/keys/keyset.json` is the published key set. It refuses when the key set has no active key, the release is not a draft, an asset is missing from or absent in `SHA256SUMS`, `VERSION` or `SOURCE_COMMIT` do not match, the build provenance attestation of `SHA256SUMS` does not verify for `release.yml` on `main` at that commit, a key file is not an active key or is not on memory-backed storage, or the finished seals do not verify together. It never reads a key file itself, never publishes, and never edits the key set.

   The same steps by hand:

   ```sh
   V=v0.1.6; R=blisspixel/AgentCiv; W="$K/$V"; mkdir "$W"
   gh release download "$V" --repo "$R" --dir "$W"
   (cd "$W" && sha256sum --check --strict SHA256SUMS)
   test "$(cat "$W/VERSION")" = "$V"
   gh attestation verify "$W/SHA256SUMS" --repo "$R" --signer-workflow "$R/.github/workflows/release.yml" \
     --source-digest "$(cat "$W/SOURCE_COMMIT")" --source-ref refs/heads/main --deny-self-hosted-runners
   for key in release-hybrid release-slh-dsa; do
     agentciv-archive seal-file "$W/SHA256SUMS" "$K/$key.key.json" --out "$W/$key.seal.json"
     mv "$W/$key.seal.json" "$W/SHA256SUMS.$(jq -r .key_id "$W/$key.seal.json").seal.json"
   done
   members=(); for seal in "$W"/SHA256SUMS.*.seal.json; do members+=(--member "$seal"); done
   agentciv-archive verify-file-seal-set "$W/SHA256SUMS" --keys release/keys/keyset.json "${members[@]}"
   gh release upload "$V" "$W"/SHA256SUMS.*.seal.json --repo "$R"
   ```

   `sha256sum --check` does not notice an asset that is absent from the manifest; the helper does, so prefer the helper.

4. Confirm `SOURCE_COMMIT` is the commit you meant to release, and that you are sealing what you reviewed. A seal is your approval; do not make one for a build you have not looked at.

5. Erase the plain keys: `rm -rf "$K"`.

6. Review the draft once more and publish it yourself. Then run the `Published native verification` workflow for that version. Its `release-seal` job reads the key set at the release's source commit, builds `agentciv-archive` from that source, requires a valid seal from every active key, and requires the published binary to reach the same verdict. If the key set at that commit is empty it reports `not sealed: no release key set at this commit` and does not fail.

7. Record the seal file digests in the release record (`docs/NATIVE_RELEASE_VX_Y_Z.md`) and keep a copy of both seal files with your backups.

## 5. Verify a sealed release (anyone)

```sh
V=v0.1.6; R=blisspixel/AgentCiv
gh release download "$V" --repo "$R" --pattern SHA256SUMS --pattern 'SHA256SUMS.*.seal.json' --pattern SOURCE_COMMIT
git -C AgentCiv show "$(cat SOURCE_COMMIT)":release/keys/keyset.json > keyset.json
agentciv-archive verify-file-seal-set SHA256SUMS --keys keyset.json \
  --member SHA256SUMS.FIRST_KEY_ID.seal.json --member SHA256SUMS.SECOND_KEY_ID.seal.json
```

The command exits 0 only when every active key in `keyset.json` has a valid seal. Take the key set from a source you trust (the repository at a commit you have reason to trust), never from the release you are checking. Use an `agentciv-archive` you built yourself or already trust: a binary cannot vouch for the release it came from. Then check the files you downloaded against `SHA256SUMS`, and check build provenance separately with `gh attestation verify`. To check a single seal against one key id: `agentciv-archive verify-file-seal SHA256SUMS SEAL --trusted-key-id KEY_ID`.

## 6. Rotate a key

Rotate when an algorithm is being retired, when you want a fresh key (a reasonable interval is three years), or as part of sections 7 and 8. Adding a key needs a signature from a key already in the set.

1. Generate, encrypt, back up, and make a revocation statement for the new key as in section 2.
2. Write the transition statement `release/keys/transitions/NNNN-add-NAME.json` (action `add`), repeating the new key's `name`, `alg`, `key_id`, `pubkey_b64`, and `not_before` exactly as they will appear in the key set.
3. Seal that statement with the new key and with every active key, each with `--purpose agentciv-release-key-statement`, and name each seal `NNNN-add-NAME.<signer key id>.seal.json` in the same directory. The checks need the new key's seal and at least one seal from a key listed earlier that is not revoked; sealing with every active key means the addition survives the later revocation of one of them.
4. In `keyset.json`, append the new key with `"introduced_by": "transitions/NNNN-add-NAME.json"`, and set the key it replaces to `"status": "retired"` with `status_changed_at`. A retired key is no longer required on new releases. Releases sealed while it was active are verified against the key set at their own source commit, so they keep verifying.
5. Open the pull request. `agentciv-checks` checks the structure and CI runs `verify-release-keys` for the signatures.

## 7. If a key is lost

You still hold the other key and the lost key's pre-made revocation statement.

1. Publish the revocation: copy the statement and its seals to `release/keys/revocations/`, set the key to `"status": "revoked"` with `status_changed_at` and `"revocation": "revocations/NAME.json"`.
2. Add a replacement key as in section 6, sealed by the remaining key.
3. If both keys are lost, no existing key can introduce a new one. Start a new key set with new genesis keys in a reviewed pull request, say so plainly in the release notes and on this page, and treat it as a new trust-on-first-use start.

## 8. If a key may be compromised

Assume the holder can sign anything with any claimed time.

1. Revoke it at once, as in section 7 step 1. A revoked key counts for nothing in the current key set, including seals it made earlier, because `sealed_at` is only the signer's claim. Earlier releases still verify against the key set recorded at their own source commit; say publicly which releases you still stand behind.
2. Add a replacement key sealed by the other key. The compromised key cannot be used to add keys once it is marked revoked.
3. One compromised key does not let anyone forge a sealed release, because every active key must sign. If both may be compromised, start a new key set as in section 7 step 3 and review every release since the earliest possible compromise.
4. A compromised GitHub account cannot produce seals, but it can change the repository. That is why a verifier should read the key set at a commit it trusts, and why you should state the key ids somewhere else too.

## 9. Formats and checks

- File seal: [ARCHIVE_BUNDLE.md](ARCHIVE_BUNDLE.md#file-seals), [schema](../schemas/file-seal.schema.json), vectors in [file-seal-vectors.json](../conformance/vectors/file-seal-vectors.json).
- Release key set and statements: [release/keys/README.md](../release/keys/README.md), [key set schema](../schemas/release-keys.schema.json), [statement schema](../schemas/release-key-statement.schema.json).
- Commands: `seal-file`, `verify-file-seal`, `verify-file-seal-set`, `verify-release-keys` in `agentciv-archive`.
- Helper: [release/seal_release.py](../release/seal_release.py), tests in [release/test_seal_release.py](../release/test_seal_release.py).
- Workflows: `release.yml` never seals and never holds a key. `native-published.yml` has the `release-seal` job. `agentciv-checks` fails if that job, the CI signature check of `release/keys`, or the draft note pointing here is removed, and if `release.yml` starts to reference a signing command or key file.
