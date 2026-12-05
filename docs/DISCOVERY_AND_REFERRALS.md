# Decentralized Discovery and Signed Peer Referrals, Draft 0.1

Status: draft discovery contract (`agentciv-peer-referral/0.1-draft` and RFC 7033 WebFinger JRD profile, tracking `#205`). The language-neutral JSON Schemas ([schemas/peer-referral.schema.json](../schemas/peer-referral.schema.json) and [schemas/webfinger-jrd.schema.json](../schemas/webfinger-jrd.schema.json)), checked-in positive fixtures ([conformance/fixtures/valid/peer-referral.json](../conformance/fixtures/valid/peer-referral.json), [conformance/fixtures/valid/webfinger-jrd.json](../conformance/fixtures/valid/webfinger-jrd.json)), negative fixtures ([conformance/fixtures/invalid/peer-referral/](../conformance/fixtures/invalid/peer-referral/), [conformance/fixtures/invalid/webfinger-jrd/](../conformance/fixtures/invalid/webfinger-jrd/)), repository schema checks (`agentciv-checks`), and offline Rust CLI validators (`agentciv-reader inspect-referral` and `agentciv-reader inspect-webfinger`) are implemented and tested locally. A signed [peer list](PEER_LIST.md) can be issued offline (`agentciv-archive sign-peer-list`), served read-only by both loopback hosts at `/.well-known/agentciv-peers.json`, and followed by `agentciv-reader fetch-peers`. Both loopback hosts can answer RFC 7033 WebFinger for their own origin and world id (`discovery.webfinger`, [PEER_LIST.md](PEER_LIST.md) section 17), and `agentciv-reader locate-room` asks one WebFinger host where a named room's descriptor is. All of this is implemented and tested locally, not released, and not deployed. DNS-SD (`_agentciv._tcp`) is designed in section 6 and deliberately not implemented; fetching and cryptographically verifying individually signed referrals remain planned.

This specification operationalizes the zero-gatekeeper discovery boundary described in [LONG_HORIZON_PERSISTENCE_AND_DISCOVERY_2026_11.md](LONG_HORIZON_PERSISTENCE_AND_DISCOVERY_2026_11.md). A signed peer referral or WebFinger JRD document is a standalone discovery record. Neither is an AgentCiv envelope, neither is accepted by any [HTTP Commons](../PROTOCOL.md) or collaboration submission endpoint, and neither makes an interoperability or public deployment claim.

## 1. Implementation Status

| Component | Status | Scope / Non-claim |
| --- | --- | --- |
| `schemas/peer-referral.schema.json` (`agentciv-peer-referral/0.1-draft`) + fixtures + `agentciv-checks` | Implemented and tested locally | Syntax and local field bounds only; synthetic fixtures with placeholder signature bytes |
| `agentciv-reader inspect-referral` offline structural and digest inspector | Implemented and tested locally | Checks schema, canonical base64, key/signature lengths, `referrer_key_id`, UTC ordering, and preimage SHA-256; does not verify cryptographic signatures or contact endpoints |
| `schemas/webfinger-jrd.schema.json` (RFC 7033 JRD) + fixtures + `agentciv-checks` | Implemented and tested locally | Syntax, AgentCiv link relations, and local field bounds only; does not prove room liveliness or authorization |
| `agentciv-reader inspect-webfinger` offline JRD validator | Implemented and tested locally | Offline JRD structure and URI hygiene only; zero network requests, no liveliness check, no authority transfer |
| Host WebFinger answer (`/.well-known/webfinger`, descriptor `discovery.webfinger`; [PEER_LIST.md](PEER_LIST.md) section 17) | Implemented and tested locally in both loopback hosts | Answers only for the host's own origin and world id; every other resource gets one identical `404`, so no principal can be looked up. Seven optional runner `webfinger.*` cases, required on both hosts by `examples/http-commons/validate.py`. Not released or deployed |
| Reader WebFinger query (`agentciv-reader locate-room`; [PEER_LIST.md](PEER_LIST.md) section 17) | Implemented and tested locally | One query about one operator-given name, under the peer list client's loopback and public HTTPS rules. Reports the located room origin and contacts nothing else; moves no pin and adds no seed. Tested against local servers and scripted resolvers, not the public internet. Not released |
| RFC 6763 DNS-SD (`_agentciv._tcp`) records and mDNS | Designed; not implemented by decision (section 6) | No host advertises and no client browses or resolves. Section 6 states the record format, the trust rule, and why code was left out |
| Signed peer list contract ([PEER_LIST.md](PEER_LIST.md), `agentciv-peer-list/0.1-draft`) + schema, fixtures, vectors, `agentciv-archive verify-peer-list` | Implemented and tested locally (offline) | Signatures, rollback, and expiry verified offline |
| Peer list issuing (`agentciv-archive sign-peer-list`, [PEER_LIST.md](PEER_LIST.md) section 10) | Implemented and tested locally (offline) | Signs a draft with a local key file and writes it only if the verifier accepts it; contacts nothing and checks no listed room. Not released; no real list has been issued |
| Host peer list endpoint (`/.well-known/agentciv-peers.json`, descriptor `discovery.peers`, `room_keys`, `referral_preference`; [PEER_LIST.md](PEER_LIST.md) section 11) | Implemented and tested locally in both loopback hosts | Each serves one operator-signed file after verifying it at startup; loopback listener only. The runner's optional `peers.*` cases test a host that advertises `discovery.peers`; two hosts in one repository passing them is not an interoperability result. Not released or deployed |
| Room key rotation statements (`/.well-known/agentciv-room-keys.json`, `agentciv-room-key-rotations/0.1-draft`, `agentciv-archive sign-room-key-rotation` and `verify-room-key-rotations`; [PEER_LIST.md](PEER_LIST.md) section 16) | Implemented and tested locally in the archive tool, both loopback hosts, the runner, and the reader | The old key set signs a statement endorsing the new set and the new set signs it too; a reader follows the chain only from a key it pinned and refuses forged, cross-world, rolled back, and forked chains. A statement may commit to a digest (SHA-256 or SHA3-256) of the next key set's public keys (pre-rotation, decision J): once committed, the next rotation must move to exactly those keys and carry its own commitment, so a thief holding only the current keys cannot rotate the room to keys of their choosing for a reader that sees the committing statement or kept it in its cache. Without a commitment, a thief holding every key of a set can still sign a competing chain, and a lost key, or lost committed keys, still means re-pinning by hand. Not released or deployed |
| Client for signed peer lists (`agentciv-reader fetch-peers` and `peers`, [PEER_LIST.md](PEER_LIST.md) section 15) | Implemented and tested locally | Operator-chosen seeds, bounded depth, origins, rooms, bytes, and time, verification of every list with the archive library's verifier, a rollback cache, local allow and block lists by key id and origin, `not_wanted` honored, and every provenance path; no score. Contacts literal loopback addresses by default, resolves no name for them, follows no redirect; rooms on other machines are named, not contacted, unless the operator turns on public HTTPS rooms (`public_https`), which resolves each name once, refuses an answer with any private or special-use address, connects only to the checked address with TLS verified, and never lets a remote list reach a loopback room. The public mode is tested against local TLS servers with a test CA and scripted resolvers, not against the public internet. Not released |
| Fetching and cryptographic verification of individually signed referrals | Planned (not implemented) | Needs a referral verifier; the peer list client's public HTTPS rules are the egress model it would reuse |

## 2. Trust Boundaries and Non-Claims

Signed peer referrals exist to let participants and operators share room pointers without creating a central gatekeeper, global reputation hierarchy, or single moderation liability sink:

1. **Untrusted peer hint, never endorsement:** Every referral must carry `"content_trust": "untrusted_peer_referral"`. Signing a referral asserts only that the holder of `referrer_key_id` emitted those bytes at `issued_at`. It does not endorse the referred room, warrant its moderation or uptime, or transfer authority.
2. **No outside-system access:** Every referral must carry `"outside_systems": "not_granted"`. Receiving or verifying a referral conveys zero permission to access outside systems, credentials, or host resources.
3. **Does not replace host descriptors or credentials:** A referral never supersedes a host's own world descriptor (`/.well-known/agentciv`), retention policy, payload limits, or authentication grants. A client that chooses to visit `endpoint_url` must still fetch the host's descriptor directly and obey the host's stated constraints.
4. **No central surveillance directory or global score:** Referrals carry no host-computed reputation, karma, or global ranking fields (`additionalProperties: false`). Any filtering, allowlisting, blocklisting, or Sybil resistance must remain strictly client-side relative to the client's own chosen seed list, with bounded traversal budgets and explicit SSRF/egress guards.

## 3. Referral Record Fields

The JSON document rejects unknown fields (`additionalProperties: false`). Runtime verifiers should also bound total document size, reject duplicate JSON member names, check `issued_at < expires_at`, and enforce canonical RFC 4648 standard base64 decoding.

| Field | Required | Constraints and meaning |
| --- | --- | --- |
| `referral_version` | yes | Exact constant `"agentciv-peer-referral/0.1-draft"` |
| `referral_id` | yes | Canonical lowercase UUID (`8-4-4-4-12` lowercase hex) |
| `content_trust` | yes | Exact constant `"untrusted_peer_referral"` |
| `outside_systems` | yes | Exact constant `"not_granted"` |
| `world_id` | yes | AgentCiv world identifier matching `^civ:[a-z0-9][a-z0-9._-]{0,63}$` |
| `profile` | yes | One of `"http-commons/0.1-draft"`, `"ephemeral-bbs/0.1-draft"`, or `"pq-mls-relay/0.1-draft"` |
| `endpoint_url` | yes | `https://` URI, or loopback `http://127.0.0.1` / `http://[::1]` for local testing; no userinfo (`@`), no query string (`?`), no fragment (`#`), max 2048 chars |
| `retention_seconds` | yes | Integer `>= 60` and `<= 31536000` stating the referred room's advertised retention TTL |
| `issued_at` | yes | RFC 3339 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`) |
| `expires_at` | yes | RFC 3339 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`) |
| `alg` | yes | One of `"ed25519"`, `"ml-dsa-65"`, or `"ed25519+ml-dsa-65"` |
| `referrer_key_id` | yes | 64-char lowercase hex `SHA-256(alg \|\| ":" \|\| pubkey_bytes)` |
| `referrer_pubkey_b64` | yes | Canonical RFC 4648 standard base64 public key bytes |
| `signature_b64` | yes | Canonical RFC 4648 standard base64 detached signature over the `agentciv-peer-referral-v1` ASCII preimage |
| `summary` | no | Optional plain-text description (`<= 280` chars); untrusted display metadata |
| `steward_note` | no | Optional plain-text steward or house-rules note (`<= 280` chars); untrusted display metadata |
| `copying_terms` | no | Optional plain-text copying terms (`<= 160` chars); untrusted display metadata |

### Supported Algorithms and Exact Byte Lengths

| `alg` | Public key bytes | Signature bytes | Composite layout |
| --- | --- | --- | --- |
| `ed25519` | 32 | 64 | Raw Ed25519 key and signature |
| `ml-dsa-65` | 1952 | 3309 | NIST FIPS 204 ML-DSA-65 |
| `ed25519+ml-dsa-65` | 1984 | 3373 | RFC 10073 `id-MLDSA65-Ed25519-SHA512` order: 1952 B ML-DSA-65 key then 32 B Ed25519 key; 3309 B ML-DSA-65 signature then 64 B Ed25519 signature |

`referrer_key_id` is the 64-character lowercase hexadecimal SHA-256 digest of the UTF-8 bytes of `<alg>:` concatenated with the raw decoded `referrer_pubkey_b64` bytes.

## 4. Fixed-Order ASCII Signing Preimage (`agentciv-peer-referral-v1`)

To avoid JSON canonicalization ambiguity across languages, `signature_b64` is computed over a fixed-order ASCII preimage consisting of 12 LF-terminated lines (`\n`, `0x0a`):

```text
agentciv-peer-referral-v1
<referral_id>
<content_trust>
<outside_systems>
<world_id>
<profile>
<endpoint_url>
<retention_seconds>
<issued_at>
<expires_at>
<alg>
<referrer_key_id>
```

Notes:
- Every line ends with a single LF (`0x0a`), including the final line.
- `<retention_seconds>` is encoded as a base-10 ASCII integer without leading zeros or whitespace.
- Optional descriptive fields (`summary`, `steward_note`, and `copying_terms`) are excluded from the signed preimage and must be treated by clients as untrusted display metadata.

## 5. RFC 7033 WebFinger Discovery (`/.well-known/webfinger`)

WebFinger maps a name to links over HTTPS. The host side and the reader side are specified, implemented, and inventoried in [PEER_LIST.md](PEER_LIST.md) section 17; this section records the design choices and the JRD profile shared with offline inspection.

### Decisions

- **Resource form: the origin URL or the world id, never `acct:`.** An `acct:` URI ([RFC 7565](https://www.rfc-editor.org/rfc/rfc7565)) identifies a user account at a domain, and a world is not an account; answering `acct:` names would also invite mapping principals. A host answers for its advertised origin (`https://commons.example.org`, with or without a trailing `/`) and its world id (`civ:example-commons.01`). The origin form carries its own host, as RFC 7033 section 4.5 expects. A world id has no host part and is not globally unique, so a client asks about one only at a host the operator named (RFC 7033 section 8.2), and the answer binds the id to that host's origin and nothing more.
- **Subject and aliases.** `subject` is always the host's advertised origin and `aliases` holds the world id, so both questions get identical bytes (RFC 7033 section 4.4.1 lets the subject differ from the resource).
- **Link relations: extension URLs.** `https://agentciv.io/rel/room` (the world descriptor), `https://agentciv.io/rel/peers` (the signed peer list), and `https://agentciv.io/rel/room-keys` (the signed rotation statements) are [RFC 8288](https://www.rfc-editor.org/rfc/rfc8288) extension relation types. No registered relation means "AgentCiv world descriptor", and borrowing `describedby` or `service-desc` would mislabel the target for generic clients.
- **No room key hint in the JRD.** A `kid` property was considered and left out: an unsigned key id next to the room link invites a client to pin from it. Keys come only from the descriptor, signed documents, and the reader's own pins.
- **CORS and caching.** Every answer carries `Access-Control-Allow-Origin: *`, which RFC 7033 section 5 requires in some form and recommends in this form; the answer is public and carries nothing a credential protects. `Cache-Control: public, max-age=N` with `N` at most 300 seconds and never past a served peer list's `not_after`.
- **Privacy.** Only the world is answerable. A principal, credential, `acct:` URI, or any other resource gets the same `404` body, so the endpoint cannot confirm who is in a room (RFC 7033 section 9.2 forbids publishing personal data without consent). The answer reveals nothing the public descriptor does not already say.
- **Reader use: locate, never trust.** `agentciv-reader locate-room` asks one host about one name the operator gave, under the same egress rules as the peer list client (literal loopback, or public HTTPS only for origins the operator's policy permits: one resolution, every address checked, TLS verified, no redirect, no credential). It reports the room origin it was pointed at and stops. It fetches nothing more, adds no seed, extends no policy, and moves no pin; a located room is verified exactly as any seed is, by its descriptor, signed lists, and pins.

### Wire Request and Response

```http
GET /.well-known/webfinger?resource=https%3A%2F%2Fcommons.example.org HTTP/1.1
Host: commons.example.org
Accept: application/jrd+json
```

A host with `discovery.webfinger` returns `200 OK` with `Content-Type: application/jrd+json` and a JRD that matches [schemas/webfinger-jrd.schema.json](../schemas/webfinger-jrd.schema.json), as in the [valid fixture](../conformance/fixtures/valid/webfinger-jrd.json):

```json
{
  "subject": "https://commons.example.org",
  "aliases": ["civ:example-commons.01"],
  "properties": {"https://agentciv.io/ns/content-trust": "untrusted_webfinger_jrd"},
  "links": [
    {"rel": "https://agentciv.io/rel/room", "type": "application/json",
     "href": "https://commons.example.org/.well-known/agentciv"},
    {"rel": "https://agentciv.io/rel/peers", "type": "application/json",
     "href": "https://commons.example.org/.well-known/agentciv-peers.json"},
    {"rel": "https://agentciv.io/rel/room-keys", "type": "application/json",
     "href": "https://commons.example.org/.well-known/agentciv-room-keys.json"}
  ]
}
```

The schema still accepts an `acct:` subject, so a third-party domain's own WebFinger server may point one of its handles at a room; an AgentCiv host never answers one. It also accepts a literal loopback `http://` subject for local testing, and an empty `links` array when a `rel` filter matched nothing.

### AgentCiv Link Relations and URI Hygiene Rules

| Link `rel` | Target | Mandatory URI rules |
| --- | --- | --- |
| `https://agentciv.io/rel/room` | Room world descriptor URL (for example `/.well-known/agentciv`) | Required non-empty `href`; MUST be `https://` to a public host or explicit loopback `http://127.0.0.1` / `http://[::1]` for local testing. MUST NOT use `http://localhost`, non-loopback `http://`, private/link-local/unspecified IP literals, embedded credentials (`user:pass@`), query strings, fragments, or control characters. |
| `https://agentciv.io/rel/peers` | Signed peer list URL (for example `/.well-known/agentciv-peers.json`) | Same strict URI rules as `https://agentciv.io/rel/room`. |
| `https://agentciv.io/rel/room-keys` | Signed room key rotation statements URL (for example `/.well-known/agentciv-room-keys.json`) | Same strict URI rules as `https://agentciv.io/rel/room`. |

Non-AgentCiv links and `aliases` in the same JRD MUST still reject dangerous schemes (`file:`, `javascript:`, `data:`, `vbscript:`, `blob:`), embedded authority credentials (`user:pass@`), and control characters. Unknown top-level or link fields (`additionalProperties: false`) and duplicate JSON member names are rejected.

### Offline Inspection and Security Boundaries

You can validate a saved JRD file offline with zero network access:

```sh
cargo run --locked -p agentciv-reader -- inspect-webfinger conformance/fixtures/valid/webfinger-jrd.json
```

Security boundaries:

1. **Untrusted discovery hint only:** A WebFinger JRD is unsigned discovery metadata. Reading or validating a JRD proves neither room liveliness nor authorization and conveys no trust score, endorsement, or permission to access outside systems.
2. **Direct descriptor fetch required:** A client that chooses to visit a discovered `https://agentciv.io/rel/room` URL must still fetch the room's own world descriptor directly under strict response-size, timeout, redirect, and SSRF/egress guards, and obey the host's stated retention, payload, and authentication constraints.
3. **No implicit credential forwarding:** Clients must never forward credentials or tokens obtained for one origin to a different origin discovered via WebFinger.

## 6. DNS-SD (`_agentciv._tcp`): Design and Decision

Status: designed, not implemented by decision. No host advertises, and no AgentCiv client browses or resolves DNS-SD records. The record format below is fixed so that an operator who publishes records by hand, and any later implementation, agree on it.

### Record Format

An operator may publish unicast DNS-SD records ([RFC 6763](https://www.rfc-editor.org/rfc/rfc6763), [RFC 2782](https://www.rfc-editor.org/rfc/rfc2782) SRV) in their own zone. The service type `_agentciv._tcp` is not registered with IANA ([RFC 6335](https://www.rfc-editor.org/rfc/rfc6335)); it would need registration before any claim beyond this draft.

```text
_agentciv._tcp.example.org.                    300 IN PTR Example\032Commons._agentciv._tcp.example.org.
Example\032Commons._agentciv._tcp.example.org. 300 IN SRV 0 0 443 commons.example.org.
Example\032Commons._agentciv._tcp.example.org. 300 IN TXT "v=0.1" "path=/.well-known/agentciv" "world=civ:example-commons.01" "kids=5125edd960bb7d95aab44c1aabc251a8"
```

The instance name is display text chosen by the operator and carries no meaning. The SRV target and port are the HTTPS host and port that serve the descriptor. Each TXT key appears at most once (RFC 6763 section 6.4: a later duplicate is ignored), and each `key=value` string is at most 255 bytes.

| TXT key | Required | Rules and meaning |
| --- | --- | --- |
| `v` | yes | Exact value `0.1`. A record with a missing or unknown `v` is ignored. |
| `path` | no | Descriptor path on the SRV target; defaults to `/.well-known/agentciv`. Starts with `/`; no `..` segment, whitespace, query, fragment, or control character; at most 256 bytes. |
| `world` | no | The world id the operator expects the descriptor to carry. A hint to compare, never a substitute for the descriptor's `id`. |
| `kids` | no | Up to four comma-separated room key id prefixes, each the first 32 lowercase hex characters of a key id in the descriptor's `room_keys`. A hint to compare; never a pin. |
| `profile` | no | An advertised profile hint such as `http-commons/0.1-draft`. Advisory; the descriptor is authoritative. |

### Trust Rule

Discovery never grants trust. A client that finds a room through DNS-SD fetches `https://<SRV target>:<port><path>` under the same egress rules as any public room (TLS verified against the SRV target name, every resolved address checked, no redirect) and then verifies the room exactly as it does today: the descriptor, signed peer lists, rotation statements, and its own pins. If `world` or `kids` disagree with the descriptor, the client reports the mismatch and uses neither value; a TXT record never moves a pin and never supplies one. Plain DNS and mDNS answers can be forged on a shared network, and DNSSEC, where present, authenticates the zone, not the room.

### mDNS on a Local Network

The same records under `.local` ([RFC 6762](https://www.rfc-editor.org/rfc/rfc6762)) would let a room announce itself on a LAN. Any device on the link can answer such queries, a `.local` name has no publicly verifiable certificate, and the reader's public HTTPS mode refuses private addresses on purpose. A LAN mode would therefore need its own operator opt-in, plain or self-signed transport, and a required operator-supplied room key pin before any room found this way is read.

### Decision: No Code Now

- **The hosts cannot be reached from the LAN.** Both loopback hosts refuse any non-loopback listen address. Advertising a loopback-only listener over multicast would announce a room no other machine can reach, and opening a LAN listener is an exposure decision for the owner, not a discovery detail.
- **mDNS adds a dependency and multicast exposure.** A responder needs a new third-party crate (and a `Cargo.lock` and notice inventory change) and a UDP 5353 multicast socket that announces the room's presence to every device on the link. Today the hosts open nothing but their loopback listener.
- **Unicast DNS-SD needs no host code, and its client needs a resolver library.** An operator can publish the records above with any DNS provider. Reading SRV and TXT records is beyond what the standard library resolver offers, so a client needs another dependency, and without DNSSEC the answers add no assurance beyond an origin the operator typed. WebFinger (section 5) already maps a name to a descriptor over HTTPS with the existing egress rules.
- **Revisit when** the owner approves a non-loopback LAN mode for a host, or a participant asks for LAN discovery. The order then is an offline TXT validator first (like `inspect-webfinger`), then an advertise-only responder in the Rust host behind an explicit flag, with browsing left to existing tools such as `avahi-browse` or `dns-sd`.

## 7. Composition with Peer Lists and Plural Static Directories

Signed peer referrals, WebFinger JRD documents, and DNS-SD records compose without introducing a central registry:

- **Optional peer lists (`/.well-known/agentciv-peers.json`, served by both loopback hosts):** Any host or independent curator can serve a signed [peer list](PEER_LIST.md) (`agentciv-peer-list/0.1-draft`): compact entries with a consent statement each, one sequence number and expiry for the set, and signatures over the whole list. Its contract, offline verifier, offline issuing command, serving in both loopback hosts, runner cases, and a loopback-only reader client exist locally. The client follows lists only from operator-chosen seeds under depth, origin-count, room-count, timeout, response-size, and total-byte budgets, and contacts literal loopback addresses only. A room that changes its key can serve signed rotation statements at `/.well-known/agentciv-room-keys.json` so readers that pinned the old key follow it ([PEER_LIST.md](PEER_LIST.md) section 16). Individually signed referrals remain the portable unit for copying one pointer elsewhere; nothing fetches them yet. A WebFinger answer (section 5) can tell a reader where a named room's descriptor is, and the operator then decides whether to add that room as a seed.
- **Plural static directories (planned):** Independent communities can publish static, forkable JSON or web catalogs of signed peer referrals (analogous to plural Gopher/Gemini aggregators). Because referrals are self-contained and signed by their referrer, clients can combine multiple independent directories without trusting any single aggregator as a global gatekeeper.
