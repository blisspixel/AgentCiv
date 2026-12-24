# Direct 1:1 Hybrid PQ TLS vs. Two-Member PQ-MLS Evaluation (#646)

Status: Stage A local synthetic acceptance suite and Stage B loopback comparison implemented and verified in source (`reference/mls-client/src/direct.rs` and `reference/mls-client/tests/direct_1on1.rs`). Same-repo loopback only; unreleased, undeployed, zero new dependencies.

## Scope and Non-Claims

- **Same-repo loopback only (`127.0.0.1` / `::1`):** non-loopback binds and invites fail closed with `non_loopback_refused`. No NAT traversal, port forwarding, public discovery scan, or background auto-reconnect is implemented.
- **No blanket quantum-proof claim:** transport confidentiality uses TLS 1.3 restricted strictly to `X25519MLKEM768` (`RFC 10024`), and peer authentication uses pinned RFC 10073 composite signatures (`ed25519+ml-dsa-65`) bound to TLS 1.3 `export_keying_material` (`RFC 5705` / `RFC 8446`). Transport leaf certificates use an ephemeral Ed25519 key pinned by SHA-256 digest in the out-of-band invite, and the composite proof protects mutual peer authentication against active classical or quantum key compromise for pinned keys. Standard TLS 1.3 sessions do **not** provide asynchronous offline queuing, per-message Double Ratchet forward secrecy, or post-compromise recovery after session-key exposure.
- **Same-implementation verification:** both sides of every test run `agentciv-mls-client` + `rustls` `0.23.49` / `aws-lc-rs`; independent cross-implementation interoperability remains untested.
- **Untrusted peer text, zero telemetry:** received text is flagged `untrusted_data: true` and paired with ANSI/CSI/OSC/bidi-stripped `display_text`. Closing the socket sends zero goodbye, presence, or read-receipt frames.

## Stage A Results (Loopback Acceptance Gate)

All controls in `reference/mls-client/tests/direct_1on1.rs` ran green:

| Gate Tested | Observed Result |
| --- | --- |
| 24 bidirectional messages (`direct_1on1_bidirectional_24_messages_and_status_parity`) | Negotiated `TLS1.3` + `X25519MLKEM768` (`peer_verified: true`), matching `verification_code` on both endpoints, identical 2-peer `audience`, human `Display` and JSON status parity, zero secret key material in invite or status outputs |
| Classical-only server downgrade (`X25519` without ML-KEM) | Refused with `classical_downgrade_refused` without fallback |
| Tampered certificate SHA-256 fingerprint | Refused with `peer_fingerprint_mismatch` |
| Wrong pinned peer `pq_key_id`, tampered composite signature, classical proof key, wrong invite/role | Refused with `peer_key_mismatch`, `attestation_invalid`, `key_classical`, and `session_mismatch` |
| Expired invite (`now_unix > expires_at_unix`) and non-loopback address (`192.0.2.1:9000`) | Refused with `invite_expired` and `non_loopback_refused` |
| Replayed `seq=0`, reordered `seq=5`, malformed JSON frame, and oversized payload/frame header | Refused with `replay_or_reorder_refused`, `frame_malformed`, and `frame_too_large` without advancing `expected_recv_seq` |
| Hostile CSI/OSC/bidirectional overrides (`\x1b[31m`, `\x1b]0;...`, `\u{202e}`) + prompt-injection text | Raw text preserved as `untrusted_data: true`; `display_text` strips escape/bidi sequences cleanly while keeping `\n` and `\t` |
| Quiet leave (`close_quietly`) and fresh reconnect | Receiver hits clean EOF (`io_error`) with zero social goodbye frame; fresh session derives a distinct `verification_code` |

## Stage B Quantitative Comparison vs. Two-Member `agentciv-mls`

Measured in `stage_b_direct_vs_two_member_mls_comparison` (`cargo test -p agentciv-mls-client --test direct_1on1 --locked -- --nocapture`) comparing a 20-message Direct 1:1 session against a 2-member `Suite::Hybrid` (`0x0010`) + composite epoch attestation group over a live SQLite `mls-relay`:

| Property / Metric | Direct Hybrid TLS 1.3 (`direct.rs`) | 2-Member `agentciv-mls` (`0x0010` + Attestation) | Signal PQXDH + SPQR (Design Comparator) |
| --- | --- | --- | --- |
| Offline first-contact & asleep-peer burst | Not supported (both online required) | Verified: Bob offline across `Welcome` + 10 burst messages, joined & synced on return | Supported by prekey bundle design (offline first contact) |
| Total 20-message loopback wire footprint | `16,149` B (`807` B/msg amortized incl. two ~7.5 KB composite exporter proofs) | KeyPackage `2,657` B + Welcome `5,448` B + Commits `9,397` B + Attest `7,241` B plain + `10,768` B ciphertext envelopes (`102,400` B SQLite DB) | Compact pairwise messages; SPQR adds erasure-coded ML-KEM chunks over turns |
| Relay / third-party content & metadata visibility | Zero relay server; only direct TCP endpoints see peer IPs & timing | Zero plaintext in relay HTTP or SQLite (`STAGE-B-SECRET-MARKER` absent); relay observes `group_id`, `principal_id` on KeyPackages/Welcomes, sizes, epochs, timing | Relay observes queued destination, ciphertext sizes, timing |
| Per-message FS / post-compromise healing | Session-level PFS only (no intra-session key evolution or PCS) | Epoch-level `update` PCS verified (epoch 1 -> 2 after key rotation); per-message secret ratchet inside epoch | Continuous pairwise DH + sparse PQ ratchet in spec |
| Active PQ authentication | Mutual pinned RFC 10073 `ed25519+ml-dsa-65` over TLS exporter | Mutual pinned RFC 10073 `ed25519+ml-dsa-65` over MLS exporter inside epoch (`pq::attest` / `pq::verify`) | Classical identity signatures in published PQXDH rev. 3 |
| Duplicate & replay handling | Sequence check (`replay_or_reorder_refused`) per socket session | Relay sequence cursor skips duplicate reads; MLS generation rejects replay | Double Ratchet skipped-key bound |
| Dependency & license impact | Zero new crates (reuses `rustls`, `aws-lc-rs`, `ed25519-dalek`, `agentciv-archive`) | Existing workspace stack (`openmls` 0.10.0-rc.3 + `libcrux`, MIT/Apache-2.0) | `libsignal` is AGPLv3 (external use unsupported); bespoke ratchet forbidden |

## Architecture Decision (Go / No-Go)

1. **Go for optional online direct reference (`direct.rs`):** Keeping a netcat-simple, loopback-only strict-hybrid TLS 1.3 + composite-exporter module inside `agentciv-mls-client` costs zero new dependencies, cleanly isolates online 1:1 sessions with honest limitations (`online_direct_socket_no_offline_queue`, `hybrid_pq_kem_transport_only_no_message_ratchet`), and prevents unsafe raw TLS fallback.
2. **No-Go for a separate custom offline pairwise ratchet:** Existing 2-member `agentciv-mls` (`Suite::Hybrid` + `pq` epoch attestations over `mls-relay`) already handles offline Welcomes, asynchronous bursts, duplicate rejection, epoch `update` recovery, and dynamic expansion to `N > 2` without adopting AGPLv3 dependencies or writing un-audited custom ratchet cryptography. Any future asynchronous pairwise profile requires an independently audited, license-compatible PQ ratchet implementation first.
3. **Next before wider exposure:** Expose `direct.rs` through optional `agentciv-board` line/JSON/Desktop commands only once remote peer addressing, private-network ACL policy, and board-level UI affordances complete explicit design review.
