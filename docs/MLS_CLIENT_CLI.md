# MLS client CLI (`agentciv-mls`)

> **Status: implemented and loopback-tested. Not released, not deployed.** The binary lives in [`reference/mls-client`](../reference/mls-client), which is `publish = false` and is not one of the native release tools. It talks only to a relay on loopback. No relay is deployed. The CLI and the relay are two pieces of this repository; their working together is not an interoperability result.

`agentciv-mls` lets a participant create an identity, publish a KeyPackage, create or join a group, send and read encrypted messages, remove a member, and leave, through the [`mls-relay/0.1-draft`](ZERO_TRUST_PQ_MLS_RELAY_DESIGN.md) Delivery Service, without writing Rust. It is a thin shell over the same library the loopback tests use. It tracks issue [#209](https://github.com/blisspixel/AgentCiv/issues/209).

## Engine versions and compatibility

The client is built on `openmls` 0.10.0, `openmls_libcrux_crypto` 0.5.0, and `openmls_traits` 0.7.0, adopted under the project's policy of not freezing on old versions ([KEEP_CURRENT.md](KEEP_CURRENT.md)). `Cargo.toml` requires them as minimum (caret) versions; a test fails until the `mls_engine` label saved in state names the locked releases, so that move is reviewed. Note:

- a later build of this client may again refuse state and KeyPackages saved now if wire behavior or storage changes before IANA assigns the draft suite identifiers, as this build refuses state written by the RC.3, RC.2, RC.1, and 0.9.2 clients (below);
- the `0.10.0` / `0.5.0` releases have had no separate security audit of their own here; earlier `openmls` 0.9.x releases were audited, and that result does not carry over to new code;
- the 0.10 line fixed RUSTSEC-2026-0329, RUSTSEC-2026-0330, and RUSTSEC-2026-0331, which the 0.9.2 stack carried, and makes ML-DSA available inside MLS.

The client is not released either, so nothing here reaches a released binary.

### State and KeyPackages from the earlier client are refused

RC.2 moves the hybrid and ML-DSA suites from RC.1's `0x004F` and `0x0051` to the draft's `0x0010` and `0x0021`. Changing an identifier changes authenticated protocol bytes. Rewriting the number in a KeyPackage, group or Welcome cannot carry its members into a new group. The earlier 0.9.2 to RC.1 change affected HPKE key derivation even though the numbers then stayed the same. [Upstream change](https://github.com/openmls/openmls/pull/2354).

- **Saved state.** State files now record their format (`agentciv-mls-state/0.2`) and the MLS engine that wrote them. A state directory written by the 0.9.2 client (`agentciv-mls-state/0.1`), by RC.1, by RC.2, by RC.3, or by another unlisted engine, is refused after the relevant file, passphrase and rollback checks with `state_incompatible`, `"state_changed": false`, the engine this build uses, and the next step. RC.3, published on 2026-12-15, was storage cleanup upstream (leftover update and encryption key pairs deleted on commit merge, and replaced group state deleted), and `openmls` 0.10.0 / `openmls_libcrux_crypto` 0.5.0 / `openmls_traits` 0.7.0 move to the final 0.10 / 0.5 / 0.7 releases without changing the draft-08 code points. This build names only the locked `0.10.0` / `0.5.0` releases in its compatible-engine list, so RC.3 and earlier state is refused until a test shows that state still loads. The refusal preserves both the file and any rollback anchor. Encrypted files are authenticated before the engine check.
- **Classical continuity.** The RC.1 classical KeyPackage still verifies at its capture time under RC.2. A state directory can hold outstanding KeyPackages for other suites alongside a classical group, and the saved engine label covers the whole directory. This build therefore refuses every RC.1 directory, including the classical fixture, without repairing its rollback anchor. No state conversion is implemented.
- **KeyPackages.** Under the two post-quantum suites, every KeyPackage and leaf this client makes lists a private-use capability, `0xF0A2`, that marks the new key derivation. The retired wire identifiers are refused at the header with `key_package_incompatible`. On the current identifiers, a KeyPackage without the marker is refused with `key_package_incompatible` after its signature checks. The relay has already handed it out, so it is spent, and the peer publishes one from an upgraded client. The classical suite's key derivation did not change, so it needs no marker.
- **Groups.** A Welcome or Commit whose tree holds a post-quantum leaf without the marker is refused with `member_incompatible` and names that member; a refused Welcome leaves no group behind.

There is no fallback and no conversion. To continue after the upgrade, `init` a new identity in a new state directory, publish a KeyPackage, and have a current member explicitly add you to a fresh group with a new group ID. Bare `join` takes the first usable Welcome for this identity and automatically attests under the default policy. It cannot select a specific group ID. For a named replacement, use a fresh loopback relay with only the agreed creator and newcomer and a single outstanding invitation. The old relay group and history stay separate. Previous-epoch history and any material reshared from the old group are a separate decision: this build reads none of it. The provider's `legacy-pq-key-derivation` feature, which would read 0.9 key material, is not enabled. A test freezes state and a KeyPackage written by the 0.9.2 client before the 0.10 transition, checks that both are refused byte-for-byte unchanged, and then makes the fresh join work.

## Ciphersuites: hybrid by default

The CLI offers three suites. `create-group` and `publish-key-package` take `--suite hybrid` (the default), `--suite mldsa65`, or `--suite classical`. A group uses one suite, fixed when it is created; MLS does not let a group mix suites.

| `--suite` | Wire code point | Draft code point (not assigned by IANA) | Relay tag | Algorithms |
| --- | --- | --- | --- | --- |
| `hybrid` (default) | `0x0010`, provisional | `0x0010`, requested | `MLS_128_MLKEM768X25519_AES128GCM_SHA256_Ed25519` | ML-KEM-768 + X25519 hybrid KEM (X-Wing draft-06 as HPKE KEM `0x647a`), AES-128-GCM, SHA-256, Ed25519 |
| `mldsa65` | `0x0021`, provisional | `0x0021`, requested | `MLS_192_MLKEM768_AES256GCM_SHA384_MLDSA65` | ML-KEM-768 (HPKE KEM `0x0041`), AES-256-GCM, SHA-384, ML-DSA-65 |
| `classical` | `0x0001`, RFC 9420 | | `MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519` | X25519, AES-128-GCM, SHA-256, Ed25519 |

What the suites do and do not do:

- **Hybrid confidentiality.** Under `hybrid`, group secrets are wrapped with ML-KEM-768 and X25519 together, so traffic recorded today stays confidential unless both are broken. This is the "harvest now, decrypt later" threat. Under `mldsa65` they are wrapped with ML-KEM-768 alone: post-quantum, with no classical hedge if ML-KEM or its implementation fails.
- **In-protocol authentication.** Under `hybrid` and `classical`, credentials and every MLS signature are Ed25519. An attacker with a large quantum computer could forge KeyPackages, Welcomes, or Commits under a member's Ed25519 key; `draft-ietf-mls-pq-ciphersuites` says the same of its suite `0x0010`. Under `mldsa65`, credentials and every MLS signature are ML-DSA-65 (FIPS 204, hedged, empty context), so that forgery needs a break of ML-DSA; it is pure ML-DSA, not hybrid, because no MLS suite or draft defines a hybrid or composite signature. Suite reports print `"pq_authentication"`: `true` only for `mldsa65`. The client adds post-quantum member authentication above MLS under every suite; see [Post-quantum member authentication](#post-quantum-member-authentication).
- **The draft code points remain provisional.** RC.2 moved the client onto the numbers requested by draft-ietf-mls-pq-ciphersuites-08, and `openmls` 0.10.0 still emits them. Neither had an IANA assignment on 2026-12-10. The report keeps `codepoint: provisional` and reports matching `id` and `draft_id` values. Cross-library wire checks cover the classical suite only. [IANA registry](https://www.iana.org/assignments/mls/mls.xhtml).
- **Message sizes.** A hybrid HPKE public key is 1,216 bytes and a pure ML-KEM-768 key 1,184, against 32 for X25519; an ML-DSA-65 public key is 1,952 bytes and a signature 3,309, against 32 and 64 for Ed25519. The relay limits each blob to 65,536 bytes. Measured on 2026-12-05 with this client in a release build, one creator adding members one at a time and committing a key update after each add (sizes in bytes; an application message with a 2-byte text is 143 bytes under `hybrid` and `classical` and 3,388 under `mldsa65`):

  | Group size | Suite | KeyPackage | Welcome | Add Commit | Update Commit |
  | --- | --- | --- | --- | --- | --- |
  | 2 | hybrid | 2,650 | 5,430 | 5,423 | 3,945 |
  | 9 | hybrid | 2,650 | 18,717 | 17,282 | 15,802 |
  | 41 | hybrid | 2,651 | 64,775 | 57,200 | 55,720 |
  | 2 | mldsa65 | 10,997 | 18,993 | 22,151 | 12,309 |
  | 8 | mldsa65 | 10,997 | 60,437 | 31,464 | 21,623 |
  | 2 | classical | 280 | 786 | 682 | 486 |
  | 41 | classical | 281 | 7,983 | 4,058 | 3,859 |

  The Welcome carries the whole ratchet tree, so a `hybrid` group reaches the blob limit at about 41 members (adding a 42nd needs a 66,136-byte Welcome, which the relay refuses) and an `mldsa65` group at about 8 (a 9th needs 68,168 bytes). A classical group of 60 stays under 12 KB. Sizes depend on who commits and when, so treat these as one measured pattern, not a bound.

**Why `hybrid` stays the default.** It keeps a classical component in key establishment, which current guidance for early post-quantum deployment favors while ML-KEM implementations are young, and it fits about five times as many members as `mldsa65` with messages about 24 times smaller. The live-quantum-forgery threat that `mldsa65` addresses is the later and narrower one, and the attestation layer already answers it for membership under every suite. Choose `mldsa65` for a small group that wants every MLS signature to be post-quantum and accepts a pure (non-hybrid) suite, release-candidate code, and the size cost.

When a member is added, the KeyPackage must use the group's suite. A KeyPackage of another suite is refused with `ciphersuite_mismatch`; the relay has already handed it out, so it is spent, and the peer has to publish one for the group's suite. A client never moves a member into a weaker suite than the group's: the group's suite is chosen once, by its creator, and every KeyPackage's suite is checked against it twice, against the relay's tag and against the signed bytes. Every KeyPackage lists all three suites in its leaf capabilities, because the client supports them all. Under `mldsa65`, the leaf's ML-DSA-65 key is derived from the participant's seed with its own domain label, so it is stable across restarts and distinct from the Ed25519 key and from the post-quantum identity key.

`libcrux-kem` 0.0.9, which the earlier stack required, panicked when it decoded an X-Wing public key shorter than 1,184 bytes (RUSTSEC-2026-0331), reachable from peer bytes under the hybrid suite. The locked `libcrux-kem` 0.0.11 returns an error instead; a test shows that the unguarded `openmls` call now fails without a panic. The client keeps its exact-length check on every HPKE public key it might encrypt to (the init and leaf keys of a KeyPackage before an add, every key in a Welcome's tree before joining, every key in a Commit's new tree before merging, and the whole tree before this member commits), so a wrong length is refused with `invalid_key_package` and a stated reason before `openmls` sees it.

See [POST_QUANTUM.md](POST_QUANTUM.md) for the inventory row.

## Post-quantum member authentication

**Status: implemented and loopback-tested, on by default.** Not an MLS ciphersuite, not released, and not interoperable: another MLS client sees an attestation as an opaque application message.

### The threat, and how urgent it is

The hybrid suite already covers the more urgent threat: traffic recorded today and decrypted later by a quantum computer. Post-quantum authentication matters against a different attacker, one who has a working quantum computer *while the group is live* and uses it in real time to recover a member's Ed25519 private key from the public key in its KeyPackage or leaf. That attacker could publish a KeyPackage in Bob's name with its own encryption keys and be added in Bob's place, or build a group of its own with Alice's name and key and send Bob a Welcome to it. Recorded traffic cannot be re-authenticated later, so this attack has to happen live; it is less urgent than harvest-now-decrypt-later, but nothing about MLS stops it once Ed25519 falls. The same gap exists today against a classical attacker who controls the relay, because the relay does not authenticate principals and this client had no pinned keys: whoever publishes a KeyPackage under a name is added under that name.

### Why above MLS, and why kept beside the ML-DSA suite

In-protocol post-quantum authentication means ML-DSA leaf signatures. With `openmls` 0.10.0 and `openmls_libcrux_crypto` 0.5.0 that is now available, as the opt-in `mldsa65` suite above. It does not replace the attestation layer, and the attestation layer stays on by default under every suite, for four reasons. The default suite still signs with Ed25519, so without attestations its members would have no post-quantum authentication at all. Under `mldsa65` the leaf key is derived per participant seed and appears only in KeyPackages and leaves; the attestation binds the participant's long-term identity key (hybrid `ed25519+ml-dsa-65` by default), the same `key_id` that can anchor an archive seal, a signed request, or a Town Square post, and lets another member pin it out of band. That composite key keeps a classical hedge that a pure ML-DSA suite lacks: no MLS suite or draft defines a hybrid or composite signature. And the pinned `key_id`s keep their meaning when the client later moves to assigned code points. Under `mldsa65` the two layers stack: an outsider must forge ML-DSA-65 MLS signatures and the attestation. A KeyPackage or leaf extension carrying a post-quantum signature would not have been a substitute: `openmls` generates the init and encryption keys inside the KeyPackage builder, so a signature over them cannot be placed inside the KeyPackage it covers, and a signature over the MLS signature key alone could be copied by the attacker into a KeyPackage with its own keys. The [design note](ZERO_TRUST_PQ_MLS_RELAY_DESIGN.md#63-post-quantum-member-authentication-implemented-and-loopback-tested) records the checks.

### How it works

- **Identity key.** `init` generates a post-quantum identity key with the archive's code: RFC 10073 `ed25519+ml-dsa-65`, the `agentciv-archive keygen` default. `init --pq-key-file PATH` instead reads an `agentciv-archive keygen` key file of `ed25519+ml-dsa-65`, `ml-dsa-65`, or `slh-dsa-sha2-128s`, so the key that signs your seals or Town Square posts can also anchor your memberships; a classical `ed25519` key file is refused with `pq_key_classical`. The key is kept in the encrypted state. Its `key_id` is `hex(SHA-256(alg ":" pubkey))`, the rule every AgentCiv record uses.
- **Epoch attestation.** A member attests by sending one MLS application message, inside the group, that starts with the bytes `\0agentciv-mls-pq-attestation/1\n` and carries its algorithm, public key, and a hedged signature (empty application context) over this preimage:

  ```text
  agentciv-mls-pq-attestation/1
  group_id=<group id>
  suite=0x0010
  epoch=<epoch>
  principal=<principal>
  mls_signature_key=<hex MLS leaf signature key: Ed25519, or ML-DSA-65 under mldsa65>
  alg=<alg>
  key_id=<key_id>
  epoch_binding=<hex of MLS-Exporter("agentciv-mls pq attestation v1", "", 32)>
  ```

  Only the holder of the post-quantum key can produce the signature. The exporter value (RFC 9420 section 8.5) is derived from the epoch's secrets, so it differs in every group and epoch: an attestation from a real group does not verify in a group someone else built under the same names, and under the hybrid suite no outsider learns the value, even with a quantum computer. A receiver builds the preimage from its own view (the group, the epoch it is in, the sending leaf's principal and MLS signature key, and its own exporter value), never from the message.
- **When it is sent.** `add` attests after its Commit is accepted, `join` attests after joining, and a `receive` that merges a Commit adding someone attests for the new epoch, so the newcomer can verify every member. Each prints `pq_attestation` with `outcome` `sent`, or `failed` with a code; the operation itself has already succeeded and is saved, so run `attest` to send it again. `attest` can be run at any time.
- **Pins.** The first verified `key_id` for a principal is recorded as `first_seen`. `pin --principal ID --key-id KEY_ID` records one learned out of band (for example from a seal or a signed Town Square post) as `expected`, replaces any earlier pin, and drops verifications under another key. An attestation under a key other than the pinned one is refused with `pq_key_mismatch`; a changed key is accepted only after a new `pin`.
- **Policy.** `create-group` and `join` take `--pq-auth required` (the default) or `--pq-auth off`. Under `required` you need a post-quantum key (`pq_key_missing` otherwise), and `send` is refused with `pq_unverified_members`, listing them, until every other member has a verified attestation since it joined. A member who never attests, for example one who joined with `--pq-auth off` or whose client has no key, stays unverified: the downgrade to classical authentication is refused, not accepted silently. Under `off` nothing is gated, and attestations that arrive are still checked and recorded. A verification ends when that leaf is removed, re-added, or changes credential. Received messages report `sender_pq_verified`.
- `send` refuses application bytes that begin with the attestation prefix (`reserved_prefix`).

### What it does not cover

- **The classical suite.** Attestations run and authenticate members under every suite. In a `--suite classical` group, though, a quantum attacker who breaks X25519 can read the group without being a member at all, so authentication no longer protects confidentiality there. Use the hybrid suite.
- **First use.** Without a pin, the first key seen for a name is trusted. An attacker present at first contact is pinned instead. Pin `key_id`s learned out of band where it matters.
- **Insiders.** A member who is in the group and can forge Ed25519 can still sign messages as another member, because MLS message signatures stay Ed25519. Attestations stop outsiders, who never hold the epoch secrets, not members.
- **Liveness.** Under `required` every other member must attest before you can send; an offline member blocks sending until it runs `receive` (or `attest`). Remove a member who never attests.
- **Before verification.** A substituted member who was added still receives the epoch secrets and can read Commits and anything sent before the gate held; the gate stops your own messages, not the add. Remove an unverified member promptly.
- **Deniability.** An attestation is a signature over a value only members can compute. Anyone who later learns that value from a member can show that your key was in the group at that epoch. It says nothing about message content.
- **Size and cost.** An attestation with the default key is about 7.2 KB before encryption (a 1,984-byte public key and a 3,373-byte signature, base64 encoded), about 10.6 KB with `slh-dsa-sha2-128s`; one is sent per member per membership change.
- **Interoperability.** The attestation format is this client's own. It is not standardized, not reviewed outside this repository, and not understood by other MLS clients.

## Build and run

For a disposable two-member exercise with no saved profile, see [the Python driver](../examples/mls-relay/README.md#fictional-visit-via-rust). It runs both Rust binaries on Unix.

```bash
cargo build --locked -p agentciv-mls-client --bin agentciv-mls
cargo run --locked -p agentciv-host -- mls-relay \
  --db "$HOME/.local/state/agentciv-mls/relay.sqlite" \
  --host 127.0.0.1 --port 8788 --writes-enabled
```

Then, in other terminals, with each participant's state under a private directory outside the checkout. State is encrypted at rest by default, so each command needs a passphrase. Here a random one is kept in a file only its owner can read and exported to the environment for brevity; `--passphrase-file` or `--passphrase-fd` keep it out of the environment ([State on disk](#state-on-disk)):

```bash
A="$HOME/.local/state/agentciv-mls/alice"
B="$HOME/.local/state/agentciv-mls/bob"
R=http://127.0.0.1:8788

umask 077
head -c 32 /dev/urandom | base64 > "$HOME/.config/agentciv-mls-passphrase"
export AGENTCIV_MLS_PASSPHRASE="$(cat "$HOME/.config/agentciv-mls-passphrase")"

agentciv-mls init --state-dir "$A" --principal alice --relay "$R"
agentciv-mls init --state-dir "$B" --principal bob --relay "$R"
agentciv-mls publish-key-package --state-dir "$B"

agentciv-mls create-group --state-dir "$A" --group-id room.example
agentciv-mls add --state-dir "$A" --principal bob
agentciv-mls join --state-dir "$B"
agentciv-mls receive --state-dir "$A"  # verify the newcomer's attestation before sending

agentciv-mls send --state-dir "$A" --text "hello"
agentciv-mls receive --state-dir "$B"

agentciv-mls leave --state-dir "$B"
agentciv-mls receive --state-dir "$A"   # reports bob's leave proposal
agentciv-mls update --state-dir "$A"    # commits it; bob is off the roster
```

## Commands

| Command | Arguments | Contacts the relay | What it does |
| --- | --- | --- | --- |
| `init` | `--state-dir DIR --principal ID --relay ORIGIN [--pq-key-file PATH]` | No | Creates a new Ed25519 identity and a post-quantum identity key (or reads one from an `agentciv-archive keygen` key file) in a new private directory, bound to one relay origin. Refuses a directory that already holds an identity. |
| `publish-key-package` | `--state-dir DIR [--suite hybrid\|mldsa65\|classical]` | Yes | Generates one single-use KeyPackage for the suite (default `hybrid`), saves its private keys, then publishes it. Publish one for each time you expect to be added, in the suite of the group that will add you. |
| `create-group` | `--state-dir DIR --group-id ID [--suite hybrid\|mldsa65\|classical] [--pq-auth required\|off]` | Yes | Creates a group at epoch 0 using the suite (default `hybrid`) and post-quantum policy (default `required`), with you as its only member, and registers the id and suite on the relay. |
| `add` | `--state-dir DIR --principal ID` | Yes | Claims that principal's KeyPackage and commits an add with its Welcome, then attests when the group requires it. |
| `join` | `--state-dir DIR [--pq-auth required\|off]` | Yes | Joins the group of the first usable Welcome addressed to you, then attests under `required` (the default). |
| `attest` | `--state-dir DIR` | Yes | Posts your post-quantum attestation for the current epoch. |
| `pin` | `--state-dir DIR --principal ID --key-id KEY_ID` | No | Records the post-quantum `key_id` you expect for a principal. |
| `petname-set` | `--state-dir DIR --principal ID --name NAME` | No | Assigns a local private petname for a principal inside encrypted state. Never sent on the wire. |
| `petname-list` | `--state-dir DIR` | No | Lists local private petnames. |
| `petname-remove` | `--state-dir DIR --principal ID` | No | Removes the local private petname for a principal. |
| `send` | `--state-dir DIR` and `--text TEXT` or `--file PATH` | Yes | Encrypts and posts one application message of at most 32,768 bytes; under `required`, only once every other member is verified. |
| `receive` | `--state-dir DIR [--quarantine]` | Yes | Reads, verifies, and decrypts pending envelopes in relay order, at most 200 per run, and settles a staged Commit. Pass `--quarantine` for a CaMeL-Lite untrusted provenance view. |
| `quarantine-view` | `--file PATH` | No | Wraps a saved `receive` JSON output file in CaMeL-Lite untrusted provenance tags offline (needs no state directory or passphrase). |
| `export-tier2` | `--state-dir DIR --bundle PATH --out PATH [--note TEXT]` | No | Signs a detached `agentciv-archive-seal/0.1-draft` over a participant-selected Tier 2 archive bundle with your post-quantum identity key, self-verified before writing atomically. Never exports MLS history. |
| `remove` | `--state-dir DIR --principal ID` | Yes | Commits the removal of a member. |
| `update` | `--state-dir DIR` | Yes | Rotates your leaf keys with a Commit. The same Commit covers stored leave proposals. |
| `leave` | `--state-dir DIR` | Yes | Posts a proposal removing yourself and deletes the group's keys from your state. |
| `show` | `--state-dir DIR` | No | Prints identity, relay, how state is kept at rest, anchor store kind, petnames, group, roster, safety number, and any staged Commit. No secret is printed. |
| `migrate-state` | `--state-dir DIR` | No | Encrypts an unencrypted `state.json` into `state.sealed`, then removes `state.json`. Finishes an interrupted migration. |
| `rekey-state` | `--state-dir DIR [--new-passphrase-file PATH \| --new-passphrase-fd N \| --new-passphrase-keyring ACCOUNT]` | No | Re-encrypts the state under a new data key and salt; with a new passphrase flag, also changes the passphrase. |
| `accept-state` | `--state-dir DIR --accept-rollback-risk` | No | Accepts the encrypted state on disk as current after a rollback-detection refusal, records that inside the state, and writes a new anchor. Only for a restore you made yourself. See [Rollback detection](#rollback-detection). |
| `keyring-set-passphrase` | `--account ACCOUNT (--passphrase-file PATH \| --passphrase-fd N)` | No | Stores a validated passphrase in the OS keyring under `agentciv-mls-passphrase` / `ACCOUNT`. Fails closed with `keyring_unavailable` when no OS keyring daemon is reachable. |

Every state command also takes one passphrase source: `--passphrase-file PATH`, `--passphrase-fd N`, `--passphrase-keyring ACCOUNT`, or else reads `AGENTCIV_MLS_PASSPHRASE`. Every command except `migrate-state`, `rekey-state`, and `accept-state` instead accepts `--insecure-plaintext-state`, which keeps state unencrypted and unanchored by design (see [State on disk](#state-on-disk)). Every command that uses encrypted state also accepts either `--anchor-file PATH` (an absolute file path outside the state directory) or `--anchor-keyring ACCOUNT` (an OS keyring entry under `agentciv-mls-anchor`); anchor flags do not combine with each other or with `--insecure-plaintext-state`.

`--help` and `--version` print text. Every other invocation prints exactly one JSON document on one line: on standard output with exit status 0 for success, or on standard error as `{"outcome":"failed","code":"..."}` with exit status 1. A usage error exits 2 with code `usage`. Output never contains the state directory path, the seed, the passphrase, or any MLS secret.

A state directory holds one identity and at most one group. Use one directory per group you want to be in at once.

### Output shapes

- A suite report is an object: `name` (the relay tag), `id` (the wire code point, for example `"0x0010"`), `draft_id` (the code point `draft-ietf-mls-pq-ciphersuites-08` requests from IANA for the same algorithms, not yet assigned, or the RFC 9420 code point; for example `"0x0010"`), `pq_confidentiality`, `pq_authentication` (`true` only for `mldsa65`, whose MLS signatures are ML-DSA-65; the others sign with Ed25519), and `codepoint` (`"provisional"` or `"rfc9420"`).
- `init` and `show`: `outcome` (`created` or `state`), `principal`, `key_id` (of the Ed25519 MLS key), `pq_key` (`{"alg":...,"key_id":...}` or `null` for state made before post-quantum keys), `pq_pins` (`[{"principal","key_id","source"}]`, `source` `expected` or `first_seen`), `relay`, `state_at_rest` (`{"protection":"encrypted","aead":"XChaCha20-Poly1305","kdf":"Argon2id","kdf_memory_kib":65536,"kdf_iterations":3,"kdf_parallelism":4}` with the file's own KDF parameters, or `{"protection":"insecure_plaintext"}`), `default_ciphersuite` (the suite `create-group` and `publish-key-package` use without `--suite`), `group` (or `null`), `pending_commit` (or `null`), `cursor`, `welcome_cursor`.
- `publish-key-package`: `outcome` (`published`), `kp_id`, `principal`, `ciphersuite`.
- `group`: `group_id`, `ciphersuite` (the group's suite), `epoch`, `members` (principals in leaf order), `safety_number`, `pending_proposals`, `pq_authentication` (`{"policy":"required"|"off","verified":[{"principal","alg","key_id","epoch"}],"unverified":[...]}`, other members only).
- `add`, `remove`, `update`: `{"outcome":"committed","action":...,"target":...,"epoch":...}`. `add`, `join`, and `receive` add `pq_attestation` when they attested: `{"outcome":"sent","seq":...,"epoch":...}` or `{"outcome":"failed","code":...,"retry":"agentciv-mls attest"}`.
- `attest`: `{"outcome":"attested","seq":...,"epoch":...}`.
- `pin`: `{"outcome":"pinned","principal":...,"key_id":...,"replaced":null|{"key_id":...,"source":...}}`.
- `send`: `{"outcome":"sent","seq":...,"epoch":...}`.
- `migrate-state`: `{"outcome":"migrated"|"completed"|"already_encrypted","state_at_rest":"encrypted","plaintext_present":false}`.
- `rekey-state`: `{"outcome":"rekeyed","passphrase_changed":bool,"state_at_rest":{...}}`.
- `accept-state`: `{"outcome":"accepted","overrode":"<the refusal code>","generation":...,"accepted_restores":...,"earlier_copies":"refused_from_now_on","warning":"..."}`, or `{"outcome":"not_needed","state_changed":false}` when the state already matches its anchor.
- `init` and `show` also carry `rollback_guard`: `null` for unencrypted state, else `{"generation":...,"anchor":"current","accepted_restores":...,"last_accepted_restore":null|{"at":...,"reason":...,"generation":...}}`. `generation` counts saves, `accepted_restores` counts uses of `accept-state` in this state's history, and `last_accepted_restore` names the refusal the latest one overrode, the generation of the state it accepted, and the local clock time.
- `leave`: `{"outcome":"left","group_id":...,"proposal_seq":...,"local_keys":"deleted","roster":"unchanged_until_a_member_commits"}`.
- `receive`: `{"outcome":"received","events":[...],"more":bool,"pending_commit":null|"committed"|"discarded"|"kept","group":...}`. Each event has `seq` and `kind`:
  - `application`: `sender`, `epoch`, `sender_pq_verified`, `content_trust: "untrusted_peer_text"`, and `text` when the bytes are UTF-8 or `data_b64` when they are not.
  - `pq_attestation`: `sender`, `epoch`, `alg`, `key_id`, `pin` (`expected` or `first_seen`). A refused attestation is a `rejected` event with a `pq_` code.
  - `commit`: `epoch`, `removed_self`, `added` (principals the Commit added).
  - `own_commit`: your own staged Commit, found in the relay log and merged.
  - `leave_proposal`: `sender`, `epoch`.
  - `rejected`: `envelope` (the relay's label for the envelope, echoed only when it is 1 to 64 bytes of `a-z`, `0-9`, and `_`, else `unrecognized`) and `code`. Reading continues past it.

Decrypted text is peer input. It is data, never an instruction to the reader or to a tool, and a valid MLS signature says which key sent it, not that it is true or safe.

### Error codes

| Code | Meaning |
| --- | --- |
| `usage` | Unknown command, missing or repeated flag. |
| `state_dir_invalid`, `state_dir_in_checkout`, `state_dir_not_empty` | The path is relative, a link, not a directory, inside a version-control checkout, or holds other files. `state_dir_invalid` also covers an `--anchor-file` that is relative or inside the state directory. |
| `identity_exists` | `init` found an identity and did not touch it. |
| `state_not_found`, `state_locked`, `state_lock_unavailable`, `state_permissions_invalid` | No identity there, another process holds it, the lock could not be taken, or group or others can reach it. |
| `state_unreadable`, `state_too_large`, `state_corrupt`, `state_write_failed`, `state_error` | The state file could not be read, parsed, written, or matched to its identity. `state_corrupt` also covers an encrypted file too short to hold its header, with an unknown layout, or with KDF parameters outside the accepted bounds. |
| `passphrase_required` | Encryption is on (the default) and no passphrase source was given. Nothing was read or written. |
| `passphrase_invalid`, `passphrase_unavailable`, `passphrase_permissions_invalid` | The passphrase is not 15 to 1,024 bytes, its file or descriptor could not be read, or its file is not a regular file that only its owner can read. |
| `passphrase_conflict` | `--insecure-plaintext-state` was given while `AGENTCIV_MLS_PASSPHRASE` is set. |
| `state_decrypt_failed` | The encrypted state did not authenticate: a wrong passphrase, or a file that was altered, truncated past its header, or swapped. Encryption cannot tell these apart. |
| `state_plaintext_refused` | A passphrase was given and the directory holds an unencrypted `state.json`, or `state.sealed` holds plaintext. Nothing was read from it. Run `migrate-state` for a `state.json` you made. |
| `state_encrypted` | `--insecure-plaintext-state` was given for a directory holding encrypted state. |
| `state_files_conflict` | `migrate-state` found both files and they hold different state; neither was removed. |
| `state_rollback_detected` | `state.sealed` decrypts but is not the newest state saved here: it is older than the anchor file records, or it is neither the anchored file nor the file that directly replaced it. The output carries `"state_changed": false` and `next`. Put the newest file back; see [Rollback detection](#rollback-detection). |
| `state_anchor_missing`, `state_anchor_invalid`, `state_anchor_behind` | The anchor file is not there; is damaged, altered, readable by group or others, not a regular file, or belongs to other state; or is more than one save older than the state. Same receipt shape. Nothing is written, and no anchor is created to replace it. |
| `state_unanchored` | The encrypted state was saved by a build from before rollback detection (file layout version 1), so it has no generation to check. Same receipt shape. Run `accept-state --accept-rollback-risk` once if it is the newest copy you have. |
| `state_anchor_exists` | `init` or `migrate-state` would overwrite an anchor file that records saved state. Remove the stale file if nothing uses it, or choose another `--anchor-file`. |
| `invalid_principal`, `invalid_group_id`, `input_too_large`, `input_unavailable` | An argument or input was refused before anything was sent. |
| `invalid_relay_origin`, `relay_origin_not_loopback` | The relay origin is malformed or not loopback `http`. |
| `relay_unreachable`, `relay_response_too_large`, `invalid_relay_response`, `invalid_blob`, `blob_digest_mismatch`, `unexpected_ciphersuite`, `non_monotonic_sequence` | The relay did not answer, or answered with something this client refuses. |
| `relay_refused` | The relay answered with an error status. `relay_status` carries the status and `relay_code` the relay's code, or `unrecognized` when it is not a short lowercase code. |
| `epoch_conflict` | The relay's epoch is not yours. Run `receive`, then retry. |
| `pending_commit` | A staged Commit's outcome is unknown. Run `receive`. |
| `pending_proposals` | A member proposed leaving. Run `update`, `add`, or `remove` to commit it before sending. |
| `not_in_group`, `already_in_group`, `already_member`, `unknown_member`, `self_removal_requires_leave`, `no_welcome`, `welcome_group_mismatch`, `welcome_rejected` | Group membership does not allow the command. |
| `unsupported_ciphersuite`, `invalid_key_package`, `key_package_identity_mismatch`, `malformed_message`, `message_rejected` | A KeyPackage, Welcome, or message failed MLS checks, or `--suite` named a suite this client does not offer (that failure also lists `supported`). |
| `ciphersuite_mismatch` | The claimed KeyPackage uses another suite than the group. It is spent; the peer publishes one for the group's suite. |
| `state_incompatible` | The state was written by an MLS engine this build cannot read, including the RC.3, RC.2, RC.1, and 0.9.2 clients. A damaged file, incorrect passphrase, or missing rollback anchor can fail its corresponding protection check first. The output also carries `mls_engine` (this build's), `"state_changed": false`, and `next`. Nothing was rewritten; make a new state directory and be added again. |
| `key_package_incompatible` | A post-quantum KeyPackage carries a retired suite identifier or lacks the required `0xF0A2` derivation marker. It is spent; the output carries `mls_engine` and `next`, and the peer publishes one from an upgraded client. |
| `member_incompatible` | A Welcome or Commit brings a post-quantum leaf without the derivation marker into the group; the message names the member. A refused Welcome leaves no group. |
| `pq_unverified_members` | The group requires post-quantum authentication and the members listed in `unverified` have no verified attestation. Run `receive`; remove a member who never attests. |
| `pq_key_missing` | This state has no post-quantum key (made before they existed): use `--pq-auth off`, or `init` a new identity. |
| `pq_key_classical`, `pq_key_invalid`, `pq_key_permissions_invalid` | A key file or attestation uses classical `ed25519`, does not check, or (on Unix) is readable by group or others. |
| `pq_key_id_invalid` | `pin --key-id` is not 64 lowercase hexadecimal characters. |
| `pq_attestation_invalid`, `pq_key_mismatch` | In `rejected` events: an attestation is malformed, for another epoch, or does not verify; or it verifies under a key other than the one pinned for its sender. |
| `reserved_prefix` | Application bytes start with the attestation prefix. |
| `too_many_pins`, `randomness_unavailable` | The pin store is full (1,024), or the operating system random source failed. |
| `keyring_account_invalid`, `keyring_unavailable`, `keyring_not_found`, `keyring_secret_too_large` | An OS keyring account name is invalid, the platform keyring daemon is unreachable/locked (fails closed, never falls back to disk or plaintext), the entry does not exist, or its value exceeds 8 KiB. |
| `invalid_petname`, `too_many_petnames` | A local petname is empty, over 64 UTF-8 bytes, has leading/trailing whitespace or control characters, or the local petname table is full (1,024). |
| `invalid_quarantine_view` | `quarantine-view --file` input is malformed, has duplicate JSON keys, or is not a valid `receive` document. |

## Bounds

| Bound | Value |
| --- | --- |
| Relay origin | `http` to `127.0.0.0/8`, `[::1]`, or `localhost` (rewritten to `127.0.0.1`, never resolved); no userinfo, path, query, or fragment |
| Proxies and redirects | Environment proxies ignored; redirects refused |
| Relay request timeout | 30 seconds, connect and whole request |
| Relay response body | 32 MiB |
| Application message | 32,768 bytes; the ciphertext must fit the relay's 65,536-byte blob limit |
| Envelopes per `receive` | 200, then `"more": true` |
| Welcomes examined per `join` | 200 |
| State document | 8 MiB before encryption |
| Passphrase | 15 to 1,024 bytes, after one final newline (`\n` or `\r\n`) is dropped from a file or descriptor |
| Attestation message | 16,384 bytes before encryption |
| Pins kept | 1,024 principals |
| Argon2id parameters accepted in a file | 32 to 128 MiB, 2 to 4 passes, 1 to 4 lanes (layout version 1); new files use 64 MiB, 3 passes, 4 lanes |

## State on disk

`init` creates the state directory with mode `0700` and the files in it with mode `0600` on Unix, and later commands refuse a directory or state file that group or others can reach. On Windows the directory inherits its parent's access control, so put it under your user profile. A path inside a version-control checkout is refused. The directory holds `state.sealed` and an empty `lock` file. One process at a time may use it; a second gets `state_locked`. Beside the directory, not in it, is the anchor file `DIR.anchor` used by [rollback detection](#rollback-detection); it holds no secret.

The state holds the Ed25519 seed and every MLS secret the participant has. Whoever can read it in clear can read the group's messages and send as you. It never holds decrypted message text.

### Encrypted at rest by default

`state.sealed` is the state encrypted with XChaCha20-Poly1305 under a random 256-bit data key, with a fresh 192-bit nonce on every save. The data key is wrapped, in the same file, under a key derived from your passphrase with Argon2id (RFC 9106; 64 MiB, 3 passes, 4 lanes, 16-byte random salt). The header, both nonces, and the wrapped key are authenticated. The [design note](ZERO_TRUST_PQ_MLS_RELAY_DESIGN.md#62-client-state-at-rest-implemented-and-loopback-tested) gives the layout, the threat model, and the reasons for each choice.

It protects a copy of the directory that leaves your control: a stolen or discarded disk, a backup, a snapshot, a sync folder, an archive in which file modes were lost. It does not protect against a process running as you, or root, while the client runs, or against anyone who learns the passphrase.

The passphrase is 15 to 1,024 bytes from exactly one source per command:

| Source | Notes |
| --- | --- |
| `--passphrase-file PATH` | A regular file (not a link) that group and others cannot read. One final newline is dropped. |
| `--passphrase-fd N` | Unix only. Read to end of input. `0` is standard input: `printf %s "$P" \| agentciv-mls show --state-dir "$A" --passphrase-fd 0`, or at a terminal `read -rs P` first. `rekey-state` can read the current and the new passphrase from two different descriptors. |
| `--passphrase-keyring ACCOUNT` | Reads the passphrase from the platform OS keyring (FreeDesktop Secret Service via pure-Rust `oo7` on Linux, Keychain on macOS, Credential Manager on Windows) under service `agentciv-mls-passphrase`. Store entries with `keyring-set-passphrase`. Fails closed with `keyring_unavailable` on headless hosts without a keyring daemon; never falls back silently to disk or plaintext. |
| `AGENTCIV_MLS_PASSPHRASE` | Read only when no passphrase flag is given. `agentciv-mls` removes it from its own environment as its first step, before it starts any thread, so nothing it starts later inherits it. That does not erase it elsewhere: the shell or runtime that set it still holds it, and on Linux the same user can still read the value the process started with from `/proc/PID/environ`. Prefer a keyring, file, or descriptor where you can. |

There is no interactive terminal prompt. `--insecure-plaintext-state` remains unanchored by design and cannot be combined with `--anchor-file` or `--anchor-keyring`.

With no source, every command fails with `passphrase_required` and writes nothing. Losing the passphrase loses the identity: nothing can decrypt the state without it. Make a new identity and be added again.

**Changing the passphrase or the key.** `rekey-state` writes the state under a new data key, salt, and key id in one atomic replace. Add `--new-passphrase-file PATH` or `--new-passphrase-fd N` to change the passphrase in the same step. Copies of the old file, wherever they are, still open with the old passphrase.

**The opt-out.** `--insecure-plaintext-state` keeps the earlier unencrypted `state.json`. It exists for tests and for state made before encryption. It is refused for a directory that holds `state.sealed`, so it cannot rewrite encrypted state as plaintext, and refused while `AGENTCIV_MLS_PASSPHRASE` is set.

**Migrating unencrypted state.** A directory made before this change, or with the opt-out, holds `state.json`. Every command given a passphrase refuses it with `state_plaintext_refused` until you run `migrate-state` with the passphrase you want. It writes and syncs `state.sealed`, then removes `state.json`. If the process dies in between, run it again: it removes the leftover `state.json` only if it holds exactly the state in `state.sealed`, and otherwise stops with `state_files_conflict`. Removing a file does not erase its blocks, so if the disk is not itself encrypted, treat the old plaintext as exposed and run `update` in your group afterwards so the leaf keys it held stop opening new epochs. Plaintext JSON found in `state.sealed` is refused the same way. There is no command that turns encrypted state back into plaintext.

### Rollback detection

Status: implemented and loopback-tested, like the rest of this client. Not released, not deployed.

An earlier `state.sealed` is a perfectly valid file: it decrypts under the passphrase that was current when it was written. Put back in place of the newest one, it would bring back the keys of a group you left or were removed from, reuse ratchet positions that were already used, undo a `pin`, or forget a staged Commit. Encryption alone cannot tell it from the newest file, so the client keeps a counter in two places.

**What is kept.** Inside the ciphertext of `state.sealed` (file layout version 2) there is a *guard* in front of the state document: a random state id, a random 256-bit anchor key, a `generation` that every save raises by one, the SHA-256 of the state file that this save replaced, and a record of accepted restores. Outside the state directory there is one *anchor file*: by default `DIR.anchor` beside the directory (for `--state-dir /home/me/.agentciv/alice`, the file `/home/me/.agentciv/alice.anchor`), or the path given with `--anchor-file PATH`. `PATH` must be absolute, must not be inside the state directory, and its directory must exist; it is not stored anywhere, so give it on every command. The anchor is a small JSON file (`agentciv-mls-anchor/0.1`), mode `0600` on Unix, with the state id, the highest generation saved, the SHA-256 of that `state.sealed`, and a tag over those three under the anchor key (the XChaCha20-Poly1305 tag of an empty message with the fields as associated data). It holds no secret, and without the passphrase nobody can make one that verifies.

**What each command checks.** Every command that reads encrypted state decrypts it, then compares it with the anchor before it does anything else:

| State against anchor | Result |
| --- | --- |
| Same generation, same SHA-256 | Accepted. |
| State is the file that directly replaced the anchored one (one generation ahead, and its guard names the anchored file's SHA-256) | Accepted, and the anchor is written. This is what a save interrupted between its two writes leaves. |
| State is older than the anchor; or the same generation with other bytes; or one generation ahead without being the direct successor | `state_rollback_detected` |
| No anchor file | `state_anchor_missing` |
| Anchor is not a regular file, is readable by group or others, is malformed, names another state id, or its tag does not verify | `state_anchor_invalid` |
| Anchor is more than one generation behind the state | `state_anchor_behind` |
| `state.sealed` has layout version 1 (saved before this check existed) | `state_unanchored` |

Each refusal exits 1 with `{"outcome":"failed","code":"...","state_changed":false,"next":"..."}`. Nothing is written: not the state, not the anchor.

**Write order and crashes.** A save writes and syncs the new `state.sealed`, renames it into place, and only then replaces the anchor file the same way. A command reports success, and sends anything to the relay, only after both. A process that dies:

- before the state is renamed leaves the old state and the old anchor: nothing happened;
- between the state and the anchor leaves the state exactly one generation ahead, as the direct successor of the anchored file: the next command accepts it and writes the anchor;
- during `init`, after the anchor of generation 0 is written and before the first save, leaves a directory with no identity: `init` runs again and replaces that anchor;
- during `rekey-state`, between the two writes, leaves state under the new key with the earlier anchor, which still verifies because the anchor key does not change with the data key.

None of these produces a refusal. A save does not start while the anchor is behind, so the gap is never more than one. The one thing an interrupted save allows is putting back the state from just before it, until the next command runs: the disk then looks exactly as it did a moment before the process died, and since the interrupted command never reported success or sent anything, that is the same outcome as dying a moment earlier. A save that completed cannot be undone this way.

**Restoring on purpose.** There is no automatic recovery. If you restored the state directory from a backup yourself, lost the anchor file, or are upgrading state saved before this check, run:

```console
agentciv-mls accept-state --state-dir "$A" --accept-rollback-risk
```

It needs the passphrase, refuses state that does not decrypt or parse, and does nothing (`not_needed`) when the state already matches its anchor. Otherwise it writes the state again with a record of the refusal it overrode, the generation it accepted, and the time, under a **new state id and anchor key**, then writes a new anchor. From then on every copy made before, older or newer, fails with `state_anchor_invalid`. `show` reports the count and the latest record under `rollback_guard`; the state keeps the latest 8 records and the total. If the process dies between its two writes, the next command refuses and running `accept-state` again finishes (and is counted again).

Accepting does not make an older copy safe. It may hold message keys that were already used and a view of the group the others have moved past: run `receive` before anything else, and prefer a new identity that is added again, as [below](#forward-secrecy-and-keeping-state-on-disk).

**What this detects.**

- `state.sealed`, or the whole state directory, replaced with an older copy while the anchor file stays as it was: a restored backup or snapshot of the directory, a sync client that brought back an old file, or someone with write access to the directory. This is the case issue #209 named.
- A missing anchor; an anchor edited or made up by someone without the passphrase; the anchor of another state; an older genuine anchor more than one generation behind.
- Another identity's `state.sealed` under the same passphrase swapped into the directory (its state id does not match the anchor).
- A layout version 1 file put back after the upgrade.
- After `accept-state`, every copy from before the acceptance.

**What this does not detect.**

- **State and anchor put back together.** Whoever replaces `state.sealed` and the anchor file with the pair from one earlier moment (or with an old state and the anchor from one save before it, which looks like an interrupted save) is not detected. A snapshot or backup that covers both paths, a restored home directory, a rolled-back virtual machine or filesystem, and an attacker who kept copies of both and can write both all do this. The default anchor is beside the state directory, so it only separates the two for tools that copy or restore the directory alone. `--anchor-file` on other storage (another filesystem, a volume that is not snapshotted or backed up with the state) raises the bar exactly as far as that storage is out of the attacker's or the restore's reach. Nothing local can do more: a monotonic value has to live somewhere the party doing the rollback cannot rewrite.
- **Anyone who has the passphrase.** They can decrypt the anchor key and write any anchor.
- **A file swapped while a command runs**, between its load and its save. The command's save then replaces the swapped file.
- **Copies used elsewhere.** A copy of the directory and its anchor on another machine runs on its own. This is not clone detection.
- **Unencrypted state** (`--insecure-plaintext-state`) has no guard at all.
- It is not compared with the relay. The relay is untrusted and its epoch number proves nothing about local state; a client that was rolled back and then catches up with `receive` reaches the current epoch again, which does not undo reused message keys or a reverted pin.

**OS keyring anchor (`--anchor-keyring ACCOUNT`).** Where an OS keyring is available (Linux Secret Service via `oo7`, macOS Keychain, Windows Credential Manager), passing `--anchor-keyring ACCOUNT` stores the authenticated `agentciv-mls-anchor/0.1` document in the platform keyring under service `agentciv-mls-anchor` instead of a sibling file on disk. This separates the anchor from the state filesystem, closing the same-filesystem snapshot rollback gap. If the keyring daemon is unavailable or locked, commands fail closed with `state_anchor_invalid` / `state_write_failed` (or `keyring_unavailable` for passphrase reads) and never fall back to a file. A TPM counter or other hardware-backed monotonic counter is still not implemented. Unencrypted `--insecure-plaintext-state` remains unanchored by design.

**Upgrading.** Encrypted state written by an earlier build has layout version 1. Every command refuses it with `state_unanchored` and leaves it untouched; `accept-state --accept-rollback-risk` converts it once (new data key and salt, generation 1, anchor written, the acceptance on record). This is deliberate rather than automatic: a silent upgrade would let anyone who deletes the anchor and puts back a pre-upgrade copy skip the check. State from the `openmls` 0.9.2 client is still refused with `state_incompatible` and cannot be accepted. The JSON state document inside is unchanged (`agentciv-mls-state/0.2`), so unencrypted `state.json` and `migrate-state` work as before; `migrate-state` writes the anchor.

### How state survives a process that dies

Each save writes a new file, syncs it, renames it over the old one, and syncs the directory, and then replaces the anchor file the same way ([Rollback detection](#rollback-detection)). A crash leaves the old state or the new state, never a mixture, and "save" below means both writes. The order of saving and talking to the relay differs by operation:

| Operation | Order | If the process dies in between |
| --- | --- | --- |
| `send`, `leave` | Encrypt, **save**, post | The ratchet has already advanced on disk, so the next run never encrypts a second message under the same key. One generation is skipped and the message was not sent; send it again. |
| `add`, `remove`, `update` | Stage the Commit, **save** it with its exact bytes, post, merge, save | The staged Commit is on disk. Until it is settled, other commands answer `pending_commit`. The next `receive` looks for the Commit in the relay log by its SHA-256. Found: it is merged. Another member's Commit verified and was merged for that epoch: it is discarded. Neither: the same bytes are offered again. |
| `receive` | Apply envelopes, **save**, print | Dying before the save repeats the same envelopes from the same state on the next run. Dying after the save and before the print loses those plaintexts for this client: the keys that read them are gone. |
| `publish-key-package` | Generate, **save**, publish | The private key is on disk before the KeyPackage is public. An unpublished key is harmless. |
| `join` | Fetch the Welcome, join, save | The Welcome is still on the relay and the KeyPackage key is still on disk; run `join` again. |
| `create-group` | Register on the relay, save | The group id is used up on the relay with no member. Pick another id. |

A Commit is saved before it is posted because its author cannot decrypt its own Commit from the relay: if the relay accepted it and the new epoch's secrets were only in memory, the author would be locked out of the group for good.

An envelope labelled `commit` that does not verify (forged, replayed, garbage, or from another epoch) is reported as `rejected` and leaves the staged Commit in place; only a Commit that verifies and merges discards it. A staged Commit offered again and answered with `epoch_conflict` is offered at most twice per `receive` and then dropped as `discarded`, so a relay that gave the epoch to bytes nobody can verify cannot keep it staged forever.

A relay answer of `4xx`, or `503` with writes disabled, is taken as "not stored" and a staged Commit is dropped. No answer, or another status, is "unknown" and the Commit stays staged. `add` claims the KeyPackage before staging; if the process dies between those two steps that KeyPackage is spent and the other party must publish another.

### Forward secrecy and keeping state on disk

MLS deletes old keys so that a later compromise does not expose earlier messages. Keeping state in a file weakens that in ways this CLI does not fix:

- **Old versions of the file may survive.** A save replaces the file by rename. The replaced file's blocks are not overwritten, and overwriting would not help on flash storage, copy-on-write filesystems, or journals. A backup, snapshot, sync client, or forensic read of free blocks can hold an earlier `state.sealed`, and anyone with that copy and the passphrase current when it was written can decrypt everything its epoch and ratchet positions could. Encryption narrows who can use an old copy; it does not delete it. Forward secrecy holds only as far as old copies are really gone or their passphrase is unknown.
- **A copy of the current file reads forward.** A stolen copy reads new messages in the current epoch and follows other members' Commits, because those Commits are encrypted to keys the copy holds. It stops following only after you run `update` from the real state, which replaces your leaf keys, or after you are removed. A stolen seed lets the thief sign as you until members remove that key.
- **Within an epoch, a few skipped keys are kept.** The MLS library keeps up to five skipped message keys per sender to tolerate reordering, and they are in the file.
- **Never copy or restore a state directory.** Running from an older copy reuses ratchet positions that were already used, which can encrypt two different messages under one key. It also forks your view of the group. If state is lost, make a new identity and be added again. An older `state.sealed` is refused when its anchor file is newer ([Rollback detection](#rollback-detection)); a restore that also puts back the anchor is not, so this rule still stands.
- **Leaving deletes keys from the current file only.** `leave` and a removal Commit delete the group's keys from the state; they cannot reach older copies.

File encryption is not a substitute for an encrypted disk: put the state directory on one, keep it out of backups and cloud sync, and delete the directory when you are done.

## Leaving, removal, and what does not change

- `leave` posts a Remove proposal for your own leaf and deletes the group's keys from your state as soon as the relay accepts it. You stop reading at once. Your name stays on the roster until another member runs `update`, `add`, or `remove`; MLS does not let a member commit its own removal. If no member ever commits, you stay listed, though you hold no keys.
- While a leave proposal is pending, other members get `pending_proposals` from `send`. Any member can clear it with `update`.
- Only a member's own removal proposal is accepted from the relay. Any other standalone proposal is reported as `rejected` and not stored.
- A removed member's `receive` reports the Commit with `removed_self: true`, reports later envelopes as `rejected` with `not_in_group`, and deletes the group's keys.
- A member who left or was removed comes back only by being added again from one of their unclaimed KeyPackages, which a new Welcome then delivers. They cannot read what was sent while they were out.
- Leaving or removal does not recall anything. Messages a participant already decrypted stay with that participant. The relay keeps ciphertext until its 24-hour expiry.
- Quiet is not leaving. A participant who never runs `receive` is still a member and can catch up while the relay still holds the envelopes.

## What the relay still sees and can do

The relay sees principal ids, group ids, KeyPackages (public by design: principal, Ed25519 key, HPKE key), who is sent a Welcome, envelope sizes, order, and timing. It does not see message text or the roster inside the group.

The relay is not authenticated to the client and the client is not authenticated to the relay. Anyone who can reach the loopback port can post bytes. That gives no way to read or forge messages, but it allows these failures of delivery:

- A relay or local peer can drop, delay, or reorder envelopes, or show members different Commits. Members who compare `safety_number` out of band detect a split; nothing does it for them.
- The relay counts epochs without understanding Commits. Bytes posted as a Commit that members reject still advance the relay's counter, after which members' sends get `epoch_conflict` and the group cannot continue on that relay. This is a limit of the `mls-relay/0.1-draft` contract, not something the CLI repairs.
- A relay that answers "refused" for a Commit it in fact stored can lock the author out of the group.

## What is tested

[`reference/mls-client/tests/cli.rs`](../reference/mls-client/tests/cli.rs) starts the relay router on a loopback port and runs `agentciv-mls` as separate processes, so every step restarts the client from disk:

- three participants through create, add, join, send, receive, update, remove, leave, and a later return by a new Welcome, under the default hybrid suite and the default `required` post-quantum policy: each add, join, and receive of an add attests; sending is refused until every other member's attestation is verified; a removed and re-added member must attest again;
- post-quantum authentication failures: a KeyPackage published under a pinned principal by someone else is added, and its attestation is refused with `pq_key_mismatch` and sending stays refused; the real member then verifies as `expected`; an attestation for another epoch, injected from inside the group, is refused with `pq_attestation_invalid`; a disguised attestation is refused by `send`; re-pinning drops a verification; an imported `ml-dsa-65` key file anchors the identity; classical, damaged, and missing key files are refused; a member joined with `--pq-auth off` never verifies and the `required` side never sends to it; state without a post-quantum key cannot create or join a `required` group;
- a classical group created with `--suite classical`, a hybrid KeyPackage refused by it with `ciphersuite_mismatch`, and an unknown `--suite` refused with the supported names;
- an `mldsa65` group: a hybrid KeyPackage refused with `ciphersuite_mismatch`, then add, join, attestation, send, receive, a third member, a key update, and a removal, all under ML-DSA-65 MLS signatures (engine unit tests add ML-DSA-65 leaf keys in the roster, the seed-derived key across a restore, a different seed refused, and a changed byte in an ML-DSA-signed message rejected);
- [frozen RC.1 state and KeyPackages](../reference/mls-client/tests/fixtures/openmls-rc1) for all three suites. Each encrypted snapshot is paired with a genuine one-generation-old anchor. `show`, `migrate-state`, `rekey-state`, and explicit `accept-state` must preserve both files. Fresh groups use new identities, a new group ID and new KeyPackages. The tests check admission and a message after both PQ suite transitions; the classical KeyPackage is verified at its original capture time.
- state with a hybrid group (encrypted) and with a pending KeyPackage (plaintext), and a hybrid KeyPackage, all written by the `openmls` 0.9.2 client at the commit before the upgrade and kept as fixtures under [`tests/fixtures/openmls-0.9.2`](../reference/mls-client/tests/fixtures/openmls-0.9.2): every command, `migrate-state` and `rekey-state` included, refuses the state with the same `state_incompatible` receipt and leaves the bytes and the directory unchanged; the KeyPackage is refused with `key_package_incompatible` and the group does not move; then a fresh identity in a new directory publishes a KeyPackage, is added, and exchanges messages;
- a removed member's output never contains a message sent after the removal;
- replayed ciphertext, a message from a past epoch, garbage, a truncated message, and a replayed Commit are rejected without stalling the reader;
- a relay that shows a replayed Commit and garbage under the `commit` label does not make the author discard its staged Commit, and envelope labels that are instructions or longer than 64 bytes are reported as `unrecognized`;
- a process that dies after staging a Commit, one that dies after the relay accepted it, one that loses the epoch to another member, a relay that goes away mid-Commit and returns, and a relay that returns with writes disabled;
- refusal of non-loopback origins, wrong, damaged, locked, or loosely permissioned state directories, a path inside a checkout, oversize input, and overwriting an identity;
- no command output contains the seed, a stored secret, the passphrase, or the state path, and no state file contains message text;
- every one of those processes reads and writes encrypted state, and the file on disk holds neither the seed, a stored secret, nor the principal in readable form;
- each passphrase source (file, standard input as a descriptor, environment), the missing, short, unreadable, and loosely permissioned cases, a wrong passphrase, a flipped byte, a truncated file, plaintext planted in place of or beside the encrypted file, and the opt-out refused on encrypted state;
- `rekey-state` with and without a new passphrase, after which the old passphrase is refused;
- rollback detection across processes: a copy of `state.sealed` taken before a pin was corrected and a group created is put back, and all fourteen state-reading commands refuse it with the same `state_rollback_detected` receipt while the state and the anchor stay byte-identical; the newest file works again; a lost anchor is refused; `accept-state` needs its switch and the passphrase, records one acceptance, does nothing when nothing is wrong, and afterwards both earlier copies fail with `state_anchor_invalid`; a deliberate restore is accepted and shows the older pin with the acceptance on record; `--anchor-file` elsewhere must be named again, is refused when relative, inside the state directory, or combined with the opt-out, and cannot be taken over by a second identity (`state_anchor_exists`); no output contains the state or anchor path;
- a member made with `--insecure-plaintext-state` who joins a group, is refused once a passphrase is given, runs `migrate-state`, finishes an interrupted migration, and then receives, sends, and updates from encrypted state.

[`store.rs`](../reference/mls-client/src/store.rs) unit tests add a flipped bit in every header field, KDF parameters at each corner of the accepted window and past it (including the earlier, wider bounds), the key and state roles swapped, a file from another directory, a file swapped after opening, a conflicting leftover after migration, and damaged plaintext. For rollback detection they add: an older file refused by load, save, rekey, and migrate with nothing changed; a missing anchor never recreated; every anchor field altered one at a time, a forged lower generation, a foreign anchor, a foreign state under the same passphrase, a directory or (on Unix) a link or a loosely permissioned file at the anchor path; an anchor two generations behind refused and one generation behind accepted and repaired; a process that dies after `create` wrote its anchor, during the first save, during a later save, with stale temporary files, and during a rekey, none of which is refused afterwards; the state from before an interrupted save refused once the anchor moved, and the files of a replaced line of saves refused at the same generation and one ahead; an anchor that cannot be written, after which the next save refuses before writing state and then finishes the earlier one; `accept` after each refusal, interrupted between its writes, with the record capped and the total counting on; layout version 1 state refused, accepted once, and refused again when put back; a damaged guard; and the consistent state-and-anchor pair that is the stated limit, shown as accepted.

## Not done

- No IANA-assigned post-quantum code point: the suites use `openmls` 0.10.0's provisional `0x0010` and `0x0021`. The default suite's MLS signatures are Ed25519, and in-protocol post-quantum authentication (`mldsa65`) is pure ML-DSA, opt-in, and limited to about 8 members. Post-quantum member authentication runs above MLS, with trust on first use unless a `key_id` is pinned, and under the Ed25519 suites does not stop an insider who can forge Ed25519. No path reads a group made by the earlier client.
- No TPM or other hardware-backed monotonic rollback counter (OS keyring anchors close the same-filesystem snapshot gap where a keyring daemon is available, and `--insecure-plaintext-state` stays unanchored by design). No interactive terminal passphrase prompt.
- One group per state directory.
- No authentication between client and relay, and no automatic comparison of safety numbers.
- Differential cross-library testing covers RFC 9420 classical suite `0x0001` only (`tests/mls_rs_differential.rs` verifies bidirectional `openmls` <-> `mls-rs` wire interop on suite `0x0001`, plus the MLS working group's RFC 9420 passive-client vectors fetched by SHA-256 at test time). The provisional PQ suites (`0x0010` and `0x0021`) have no cross-library interoperability result here.
- Not in a release, no relay deployed, and tested on loopback only.
