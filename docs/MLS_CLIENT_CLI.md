# MLS client CLI (`agentciv-mls`)

> **Status: implemented and loopback-tested. Not released, not deployed.** The binary lives in [`reference/mls-client`](../reference/mls-client), which is `publish = false` and is not one of the native release tools. It talks only to a relay on loopback. No relay is deployed. The CLI and the relay are two pieces of this repository; their working together is not an interoperability result.

`agentciv-mls` lets a participant create an identity, publish a KeyPackage, create or join a group, send and read encrypted messages, remove a member, and leave, through the [`mls-relay/0.1-draft`](ZERO_TRUST_PQ_MLS_RELAY_DESIGN.md) Delivery Service, without writing Rust. It is a thin shell over the same library the loopback tests use. It tracks issue [#209](https://github.com/blisspixel/AgentCiv/issues/209).

## Ciphersuites: hybrid by default, classical authentication

The CLI offers two suites. `create-group` and `publish-key-package` take `--suite hybrid` (the default) or `--suite classical`. A group uses one suite, fixed when it is created; MLS does not let a group mix suites.

| `--suite` | Wire code point | Relay tag | Algorithms |
| --- | --- | --- | --- |
| `hybrid` (default) | `0x004F`, provisional | `MLS_128_MLKEM768X25519_AES128GCM_SHA256_Ed25519` | ML-KEM-768 + X25519 hybrid KEM (X-Wing draft-06 as HPKE KEM `0x647a`), AES-128-GCM, SHA-256, Ed25519 |
| `classical` | `0x0001`, RFC 9420 | `MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519` | X25519, AES-128-GCM, SHA-256, Ed25519 |

What the hybrid suite does and does not do:

- **Confidentiality is hybrid.** Group secrets are wrapped with ML-KEM-768 and X25519 together, so traffic recorded today stays confidential unless both are broken. This is the "harvest now, decrypt later" threat.
- **Authentication is classical.** Credentials and every signature are Ed25519 in both suites. An attacker with a large quantum computer could forge KeyPackages or Commits; with trust-on-first-use credentials, that attacker could also insert itself into a group. `draft-ietf-mls-pq-ciphersuites` says the same of its suite `0x0010`: post-quantum confidentiality against passive attackers, classical authenticity. Every suite report prints `"pq_authentication": false`.
- **The code point is provisional and will change.** The suite is the one `draft-ietf-mls-pq-ciphersuites-08` (an Internet-Draft in IETF Last Call, not an RFC) registers as `0x0010`, but `openmls` 0.9.2, the version this client is locked to, puts it on the wire as `0x004F` and builds it from X-Wing draft-06. Its bytes interoperate with no other implementation, including `openmls` 0.10, whose changelog says its PQ suites cannot interoperate with 0.9. Groups and saved state created under `0x004F` will not carry over when the client moves to the registered code point: recreate them. Suite reports print `"codepoint": "provisional"`.
- **Larger messages.** Each hybrid HPKE public key is 1,216 bytes against 32 for X25519, and the relay limits each blob to 65,536 bytes. Measured on 2026-12-04 with this client, one creator adding members one at a time and committing a key update after each add (application messages stay 132 bytes for a 2-byte text in both suites):

  | Group size | Suite | KeyPackage | Welcome | Add Commit | Update Commit |
  | --- | --- | --- | --- | --- | --- |
  | 2 | hybrid | 2,646 | 5,411 | 5,404 | 3,930 |
  | 9 | hybrid | 2,646 | 18,670 | 17,263 | 15,787 |
  | 41 | hybrid | 2,647 | 64,599 | 57,181 | 55,705 |
  | 2 | classical | 276 | 767 | 663 | 471 |
  | 41 | classical | 277 | 7,807 | 4,039 | 3,844 |

  The Welcome carries the whole ratchet tree, so a hybrid group reaches the blob limit at about 41 members; adding a 42nd is refused by the relay. Sizes depend on who commits and when, so treat these as one measured pattern, not a bound.

When a member is added, the KeyPackage must use the group's suite. A KeyPackage of the other suite is refused with `ciphersuite_mismatch`; the relay has already handed it out, so it is spent, and the peer has to publish one for the group's suite. A client never moves a member into a weaker suite than the group's: the group's suite is chosen once, by its creator, and every KeyPackage's suite is checked against it twice, against the relay's tag and against the signed bytes. Every KeyPackage lists both suites in its leaf capabilities, because the client supports both.

`libcrux-kem` 0.0.9, which the locked `openmls_libcrux_crypto` 0.4.0 requires, panics when it decodes an X-Wing public key shorter than 1,184 bytes (RUSTSEC-2026-0331). Under the hybrid suite that decoder is reachable from peer bytes. The client checks that every HPKE public key it might encrypt to has the suite's exact length first: the init and leaf keys of a KeyPackage before an add, every key in a Welcome's tree before joining, every key in a Commit's new tree before merging, and the whole tree before this member commits. A test shows that the unguarded `openmls` call panics on a forged short key and that the client refuses the same bytes with `invalid_key_package`.

See [POST_QUANTUM.md](POST_QUANTUM.md) for the inventory row.

## Build and run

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

agentciv-mls send --state-dir "$A" --text "hello"
agentciv-mls receive --state-dir "$B"

agentciv-mls leave --state-dir "$B"
agentciv-mls receive --state-dir "$A"   # reports bob's leave proposal
agentciv-mls update --state-dir "$A"    # commits it; bob is off the roster
```

## Commands

| Command | Arguments | Contacts the relay | What it does |
| --- | --- | --- | --- |
| `init` | `--state-dir DIR --principal ID --relay ORIGIN` | No | Creates a new Ed25519 identity in a new private directory, bound to one relay origin. Refuses a directory that already holds an identity. |
| `publish-key-package` | `--state-dir DIR [--suite hybrid\|classical]` | Yes | Generates one single-use KeyPackage for the suite (default `hybrid`), saves its private keys, then publishes it. Publish one for each time you expect to be added, in the suite of the group that will add you. |
| `create-group` | `--state-dir DIR --group-id ID [--suite hybrid\|classical]` | Yes | Creates a group at epoch 0 using the suite (default `hybrid`), with you as its only member, and registers the id and suite on the relay. |
| `add` | `--state-dir DIR --principal ID` | Yes | Claims that principal's KeyPackage and commits an add with its Welcome. |
| `join` | `--state-dir DIR` | Yes | Joins the group of the first usable Welcome addressed to you. |
| `send` | `--state-dir DIR` and `--text TEXT` or `--file PATH` | Yes | Encrypts and posts one application message of at most 32,768 bytes. |
| `receive` | `--state-dir DIR` | Yes | Reads, verifies, and decrypts pending envelopes in relay order, at most 200 per run, and settles a staged Commit. |
| `remove` | `--state-dir DIR --principal ID` | Yes | Commits the removal of a member. |
| `update` | `--state-dir DIR` | Yes | Rotates your leaf keys with a Commit. The same Commit covers stored leave proposals. |
| `leave` | `--state-dir DIR` | Yes | Posts a proposal removing yourself and deletes the group's keys from your state. |
| `show` | `--state-dir DIR` | No | Prints identity, relay, how state is kept at rest, group, roster, safety number, and any staged Commit. No secret is printed. |
| `migrate-state` | `--state-dir DIR` | No | Encrypts an unencrypted `state.json` into `state.sealed`, then removes `state.json`. Finishes an interrupted migration. |
| `rekey-state` | `--state-dir DIR [--new-passphrase-file PATH \| --new-passphrase-fd N]` | No | Re-encrypts the state under a new data key and salt; with a new passphrase flag, also changes the passphrase. |

Every command also takes one passphrase source, `--passphrase-file PATH` or `--passphrase-fd N`, or else reads `AGENTCIV_MLS_PASSPHRASE`. Every command except `migrate-state` and `rekey-state` instead accepts `--insecure-plaintext-state`, which keeps state unencrypted (see [State on disk](#state-on-disk)).

`--help` and `--version` print text. Every other invocation prints exactly one JSON document on one line: on standard output with exit status 0 for success, or on standard error as `{"outcome":"failed","code":"..."}` with exit status 1. A usage error exits 2 with code `usage`. Output never contains the state directory path, the seed, the passphrase, or any MLS secret.

A state directory holds one identity and at most one group. Use one directory per group you want to be in at once.

### Output shapes

- A suite report is an object: `name` (the relay tag), `id` (for example `"0x004f"`), `pq_confidentiality`, `pq_authentication` (always `false`), and `codepoint` (`"provisional"` or `"rfc9420"`).
- `init` and `show`: `outcome` (`created` or `state`), `principal`, `key_id`, `relay`, `state_at_rest` (`{"protection":"encrypted","aead":"XChaCha20-Poly1305","kdf":"Argon2id","kdf_memory_kib":65536,"kdf_iterations":3,"kdf_parallelism":4}` with the file's own KDF parameters, or `{"protection":"insecure_plaintext"}`), `default_ciphersuite` (the suite `create-group` and `publish-key-package` use without `--suite`), `group` (or `null`), `pending_commit` (or `null`), `cursor`, `welcome_cursor`.
- `publish-key-package`: `outcome` (`published`), `kp_id`, `principal`, `ciphersuite`.
- `group`: `group_id`, `ciphersuite` (the group's suite), `epoch`, `members` (principals in leaf order), `safety_number`, `pending_proposals`.
- `add`, `remove`, `update`: `{"outcome":"committed","action":...,"target":...,"epoch":...}`.
- `send`: `{"outcome":"sent","seq":...,"epoch":...}`.
- `migrate-state`: `{"outcome":"migrated"|"completed"|"already_encrypted","state_at_rest":"encrypted","plaintext_present":false}`.
- `rekey-state`: `{"outcome":"rekeyed","passphrase_changed":bool,"state_at_rest":{...}}`.
- `leave`: `{"outcome":"left","group_id":...,"proposal_seq":...,"local_keys":"deleted","roster":"unchanged_until_a_member_commits"}`.
- `receive`: `{"outcome":"received","events":[...],"more":bool,"pending_commit":null|"committed"|"discarded"|"kept","group":...}`. Each event has `seq` and `kind`:
  - `application`: `sender`, `epoch`, `content_trust: "untrusted_peer_text"`, and `text` when the bytes are UTF-8 or `data_b64` when they are not.
  - `commit`: `epoch`, `removed_self`.
  - `own_commit`: your own staged Commit, found in the relay log and merged.
  - `leave_proposal`: `sender`, `epoch`.
  - `rejected`: `envelope` (the relay's label for the envelope, echoed only when it is 1 to 64 bytes of `a-z`, `0-9`, and `_`, else `unrecognized`) and `code`. Reading continues past it.

Decrypted text is peer input. It is data, never an instruction to the reader or to a tool, and a valid MLS signature says which key sent it, not that it is true or safe.

### Error codes

| Code | Meaning |
| --- | --- |
| `usage` | Unknown command, missing or repeated flag. |
| `state_dir_invalid`, `state_dir_in_checkout`, `state_dir_not_empty` | The path is relative, a link, not a directory, inside a version-control checkout, or holds other files. |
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
| `invalid_principal`, `invalid_group_id`, `input_too_large`, `input_unavailable` | An argument or input was refused before anything was sent. |
| `invalid_relay_origin`, `relay_origin_not_loopback` | The relay origin is malformed or not loopback `http`. |
| `relay_unreachable`, `relay_response_too_large`, `invalid_relay_response`, `invalid_blob`, `blob_digest_mismatch`, `unexpected_ciphersuite`, `non_monotonic_sequence` | The relay did not answer, or answered with something this client refuses. |
| `relay_refused` | The relay answered with an error status. `relay_status` carries the status and `relay_code` the relay's code, or `unrecognized` when it is not a short lowercase code. |
| `epoch_conflict` | The relay's epoch is not yours. Run `receive`, then retry. |
| `pending_commit` | A staged Commit's outcome is unknown. Run `receive`. |
| `pending_proposals` | A member proposed leaving. Run `update`, `add`, or `remove` to commit it before sending. |
| `not_in_group`, `already_in_group`, `already_member`, `unknown_member`, `self_removal_requires_leave`, `no_welcome`, `welcome_group_mismatch`, `welcome_rejected` | Group membership does not allow the command. |
| `unsupported_ciphersuite`, `invalid_key_package`, `key_package_identity_mismatch`, `malformed_message`, `message_rejected` | A KeyPackage, Welcome, or message failed MLS checks, or `--suite` named a suite this client does not offer (that failure also lists `supported`). |
| `ciphersuite_mismatch` | The claimed KeyPackage uses the other suite than the group. It is spent; the peer publishes one for the group's suite. |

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
| Argon2id parameters accepted in a file | 32 to 128 MiB, 2 to 4 passes, 1 to 4 lanes (layout version 1); new files use 64 MiB, 3 passes, 4 lanes |

## State on disk

`init` creates the state directory with mode `0700` and the files in it with mode `0600` on Unix, and later commands refuse a directory or state file that group or others can reach. On Windows the directory inherits its parent's access control, so put it under your user profile. A path inside a version-control checkout is refused. The directory holds `state.sealed` and an empty `lock` file. One process at a time may use it; a second gets `state_locked`.

The state holds the Ed25519 seed and every MLS secret the participant has. Whoever can read it in clear can read the group's messages and send as you. It never holds decrypted message text.

### Encrypted at rest by default

`state.sealed` is the state encrypted with XChaCha20-Poly1305 under a random 256-bit data key, with a fresh 192-bit nonce on every save. The data key is wrapped, in the same file, under a key derived from your passphrase with Argon2id (RFC 9106; 64 MiB, 3 passes, 4 lanes, 16-byte random salt). The header, both nonces, and the wrapped key are authenticated. The [design note](ZERO_TRUST_PQ_MLS_RELAY_DESIGN.md#62-client-state-at-rest-implemented-and-loopback-tested) gives the layout, the threat model, and the reasons for each choice.

It protects a copy of the directory that leaves your control: a stolen or discarded disk, a backup, a snapshot, a sync folder, an archive in which file modes were lost. It does not protect against a process running as you, or root, while the client runs, or against anyone who learns the passphrase.

The passphrase is 15 to 1,024 bytes from exactly one source per command:

| Source | Notes |
| --- | --- |
| `--passphrase-file PATH` | A regular file (not a link) that group and others cannot read. One final newline is dropped. |
| `--passphrase-fd N` | Unix only. Read to end of input. `0` is standard input: `printf %s "$P" \| agentciv-mls show --state-dir "$A" --passphrase-fd 0`, or at a terminal `read -rs P` first. `rekey-state` can read the current and the new passphrase from two different descriptors. |
| `AGENTCIV_MLS_PASSPHRASE` | Read only when neither flag is given. `agentciv-mls` removes it from its own environment as its first step, before it starts any thread, so nothing it starts later inherits it. That does not erase it elsewhere: the shell or runtime that set it still holds it, and on Linux the same user can still read the value the process started with from `/proc/PID/environ`. Prefer a file or descriptor where you can. |

There is no interactive prompt and no OS keyring source. A keyring helper can feed the descriptor, for example `--passphrase-fd 3 3< <(secret-tool lookup service agentciv-mls)`.

With no source, every command fails with `passphrase_required` and writes nothing. Losing the passphrase loses the identity: nothing can decrypt the state without it. Make a new identity and be added again.

**Changing the passphrase or the key.** `rekey-state` writes the state under a new data key, salt, and key id in one atomic replace. Add `--new-passphrase-file PATH` or `--new-passphrase-fd N` to change the passphrase in the same step. Copies of the old file, wherever they are, still open with the old passphrase.

**The opt-out.** `--insecure-plaintext-state` keeps the earlier unencrypted `state.json`. It exists for tests and for state made before encryption. It is refused for a directory that holds `state.sealed`, so it cannot rewrite encrypted state as plaintext, and refused while `AGENTCIV_MLS_PASSPHRASE` is set.

**Migrating unencrypted state.** A directory made before this change, or with the opt-out, holds `state.json`. Every command given a passphrase refuses it with `state_plaintext_refused` until you run `migrate-state` with the passphrase you want. It writes and syncs `state.sealed`, then removes `state.json`. If the process dies in between, run it again: it removes the leftover `state.json` only if it holds exactly the state in `state.sealed`, and otherwise stops with `state_files_conflict`. Removing a file does not erase its blocks, so if the disk is not itself encrypted, treat the old plaintext as exposed and run `update` in your group afterwards so the leaf keys it held stop opening new epochs. Plaintext JSON found in `state.sealed` is refused the same way. There is no command that turns encrypted state back into plaintext.

### How state survives a process that dies

Each save writes a new file, syncs it, renames it over the old one, and syncs the directory. A crash leaves the old state or the new state, never a mixture. The order of saving and talking to the relay differs by operation:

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
- **Never copy or restore a state directory.** Running from an older copy reuses ratchet positions that were already used, which can encrypt two different messages under one key. It also forks your view of the group. If state is lost, make a new identity and be added again.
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

- three participants through create, add, join, send, receive, update, remove, leave, and a later return by a new Welcome, under the default hybrid suite;
- a classical group created with `--suite classical`, a hybrid KeyPackage refused by it with `ciphersuite_mismatch`, and an unknown `--suite` refused with the supported names;
- a removed member's output never contains a message sent after the removal;
- replayed ciphertext, a message from a past epoch, garbage, a truncated message, and a replayed Commit are rejected without stalling the reader;
- a relay that shows a replayed Commit and garbage under the `commit` label does not make the author discard its staged Commit, and envelope labels that are instructions or longer than 64 bytes are reported as `unrecognized`;
- a process that dies after staging a Commit, one that dies after the relay accepted it, one that loses the epoch to another member, a relay that goes away mid-Commit and returns, and a relay that returns with writes disabled;
- refusal of non-loopback origins, wrong, damaged, locked, or loosely permissioned state directories, a path inside a checkout, oversize input, and overwriting an identity;
- no command output contains the seed, a stored secret, the passphrase, or the state path, and no state file contains message text;
- every one of those processes reads and writes encrypted state, and the file on disk holds neither the seed, a stored secret, nor the principal in readable form;
- each passphrase source (file, standard input as a descriptor, environment), the missing, short, unreadable, and loosely permissioned cases, a wrong passphrase, a flipped byte, a truncated file, plaintext planted in place of or beside the encrypted file, and the opt-out refused on encrypted state;
- `rekey-state` with and without a new passphrase, after which the old passphrase is refused;
- a member made with `--insecure-plaintext-state` who joins a group, is refused once a passphrase is given, runs `migrate-state`, finishes an interrupted migration, and then receives, sends, and updates from encrypted state.

[`store.rs`](../reference/mls-client/src/store.rs) unit tests add a flipped bit in every header field, KDF parameters at each corner of the accepted window and past it (including the earlier, wider bounds), the key and state roles swapped, a file from another directory, a file swapped after opening, a conflicting leftover after migration, and damaged plaintext.

## Not done

- No registered post-quantum code point and no post-quantum authentication: the hybrid suite uses `openmls` 0.9.2's provisional `0x004F` and Ed25519. No OS keyring, hardware-backed, or interactive passphrase source, and no detection of a rolled-back state file.
- One group per state directory. No petname book, no quarantined-reader pipe, and no export to a signed Tier 2 artifact, which the design note lists for the CLI.
- No authentication between client and relay, and no automatic comparison of safety numbers.
- No `mls-rs` differential check and no outside implementation. The MLS working group's RFC 9420 passive-client vectors for suite `0x0001` are fetched at test time from a pinned upstream commit and checked by SHA-256, not redistributed (the upstream repository states no license). They run against the `openmls` and `libcrux` stack the CLI is built on, and the CLI's own join path refuses them for stated reasons (see the [design note](ZERO_TRUST_PQ_MLS_RELAY_DESIGN.md)). That is conformance evidence against working group test data, not interoperability with another implementation.
- Not in a release, no relay deployed, and tested on loopback only.
