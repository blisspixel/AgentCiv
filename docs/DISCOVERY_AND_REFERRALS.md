# Decentralized Discovery and Signed Peer Referrals, Draft 0.1

Status: draft discovery contract (`agentciv-peer-referral/0.1-draft` and RFC 7033 WebFinger JRD profile, tracking `#205`). The language-neutral JSON Schemas ([schemas/peer-referral.schema.json](../schemas/peer-referral.schema.json) and [schemas/webfinger-jrd.schema.json](../schemas/webfinger-jrd.schema.json)), checked-in positive fixtures ([conformance/fixtures/valid/peer-referral.json](../conformance/fixtures/valid/peer-referral.json), [conformance/fixtures/valid/webfinger-jrd.json](../conformance/fixtures/valid/webfinger-jrd.json)), negative fixtures ([conformance/fixtures/invalid/peer-referral/](../conformance/fixtures/invalid/peer-referral/), [conformance/fixtures/invalid/webfinger-jrd/](../conformance/fixtures/invalid/webfinger-jrd/)), repository schema checks (`agentciv-checks`), and offline Rust CLI validators (`agentciv-reader inspect-referral` and `agentciv-reader inspect-webfinger`) are implemented and tested locally. A signed [peer list](PEER_LIST.md) can be issued offline (`agentciv-archive sign-peer-list`), served read-only by both loopback hosts at `/.well-known/agentciv-peers.json`, and followed by `agentciv-reader fetch-peers`. Both loopback hosts can answer RFC 7033 WebFinger for their own origin and world id (`discovery.webfinger`, [PEER_LIST.md](PEER_LIST.md) section 17), and `agentciv-reader locate-room` asks one WebFinger host where a named room's descriptor is. All of this is implemented and tested locally; the Rust host, archive, reader and runner parts are released in [v0.1.6](NATIVE_RELEASE_V0_1_6.md), the Python host is not a release asset, and nothing is deployed. One individually signed referral can be issued offline (`agentciv-archive sign-referral`, section 9) and verified offline against a key the caller already pins, with expiry, an optional audience, and a caller-kept reuse ledger (`agentciv-archive verify-referral`, section 8); both are implemented and tested locally with test keys only and released in v0.1.6, and no real referral has been issued. DNS-SD (`_agentciv._tcp`) is designed in section 6 and deliberately not implemented; the Rust host serves individual referrals on loopback and the reader fetches and verifies them there (section 11). Remote fetching of individual referrals remains planned.

This specification operationalizes the zero-gatekeeper discovery boundary described in [LONG_HORIZON_PERSISTENCE_AND_DISCOVERY_2026_11.md](LONG_HORIZON_PERSISTENCE_AND_DISCOVERY_2026_11.md). A signed peer referral or WebFinger JRD document is a standalone discovery record. Neither is an AgentCiv envelope, neither is accepted by any [HTTP Commons](../PROTOCOL.md) or collaboration submission endpoint, and neither makes an interoperability or public deployment claim.

## 1. Implementation Status

| Component | Status | Scope / Non-claim |
| --- | --- | --- |
| `schemas/peer-referral.schema.json` (`agentciv-peer-referral/0.1-draft`) + fixtures + `agentciv-checks` | Implemented and tested locally | Syntax and local field bounds only, including the optional `audience`; synthetic fixtures with placeholder signature bytes, which `verify-referral` refuses |
| `agentciv-reader inspect-referral` offline structural and digest inspector | Implemented and tested locally | Checks schema, canonical base64, key/signature lengths, `referrer_key_id`, UTC ordering, and preimage SHA-256 (the `-v2` preimage when an `audience` is present); does not verify cryptographic signatures or contact endpoints |
| `schemas/webfinger-jrd.schema.json` (RFC 7033 JRD) + fixtures + `agentciv-checks` | Implemented and tested locally | Syntax, AgentCiv link relations, and local field bounds only; does not prove room liveliness or authorization |
| `agentciv-reader inspect-webfinger` offline JRD validator | Implemented and tested locally | Offline JRD structure and URI hygiene only; zero network requests, no liveliness check, no authority transfer |
| Host WebFinger answer (`/.well-known/webfinger`, descriptor `discovery.webfinger`; [PEER_LIST.md](PEER_LIST.md) section 17) | Implemented and tested locally in both loopback hosts | Answers only for the host's own origin and world id; every other resource gets one identical `404`, so no principal can be looked up. Seven optional runner `webfinger.*` cases, required on both hosts by `examples/http-commons/validate.py`. Rust host released in v0.1.6; not deployed |
| Reader WebFinger query (`agentciv-reader locate-room`; [PEER_LIST.md](PEER_LIST.md) section 17) | Implemented and tested locally | One query about one operator-given name, under the peer list client's loopback and public HTTPS rules. Reports the located room origin and contacts nothing else; moves no pin and adds no seed. Tested against local servers and scripted resolvers, not the public internet. Released in v0.1.6 |
| RFC 6763 DNS-SD (`_agentciv._tcp`) records and mDNS | Designed; not implemented by decision (section 6) | No host advertises and no client browses or resolves. Section 6 states the record format, the trust rule, and why code was left out |
| Signed peer list contract ([PEER_LIST.md](PEER_LIST.md), `agentciv-peer-list/0.1-draft`) + schema, fixtures, vectors, `agentciv-archive verify-peer-list` | Implemented and tested locally (offline) | Signatures, rollback, and expiry verified offline |
| Peer list issuing (`agentciv-archive sign-peer-list`, [PEER_LIST.md](PEER_LIST.md) section 10) | Implemented and tested locally (offline) | Signs a draft with a local key file and writes it only if the verifier accepts it; contacts nothing and checks no listed room. Released in v0.1.6; no real list has been issued |
| Host peer list endpoint (`/.well-known/agentciv-peers.json`, descriptor `discovery.peers`, `room_keys`, `referral_preference`; [PEER_LIST.md](PEER_LIST.md) section 11) | Implemented and tested locally in both loopback hosts | Each serves one operator-signed file after verifying it at startup; loopback listener only. The runner's optional `peers.*` cases test a host that advertises `discovery.peers`; two hosts in one repository passing them is not an interoperability result. Rust host released in v0.1.6; not deployed |
| Room key rotation statements (`/.well-known/agentciv-room-keys.json`, `agentciv-room-key-rotations/0.1-draft`, `agentciv-archive sign-room-key-rotation` and `verify-room-key-rotations`; [PEER_LIST.md](PEER_LIST.md) section 16) | Implemented and tested locally in the archive tool, both loopback hosts, the runner, and the reader | The old key set signs a statement endorsing the new set and the new set signs it too; a reader follows the chain only from a key it pinned and refuses forged, cross-world, rolled back, and forked chains. A statement may commit to a digest (SHA-256 or SHA3-256) of the next key set's public keys (pre-rotation, decision J): once committed, the next rotation must move to exactly those keys and carry its own commitment, so a thief holding only the current keys cannot rotate the room to keys of their choosing for a reader that sees the committing statement or kept it in its cache. Without a commitment, a thief holding every key of a set can still sign a competing chain, and a lost key, or lost committed keys, still means re-pinning by hand. Not released or deployed |
| Client for signed peer lists (`agentciv-reader fetch-peers` and `peers`, [PEER_LIST.md](PEER_LIST.md) section 15) | Implemented and tested locally | Operator-chosen seeds, bounded depth, origins, rooms, bytes, and time, verification of every list with the archive library's verifier, a rollback cache, local allow and block lists by key id and origin, `not_wanted` honored, and every provenance path; no score. Contacts literal loopback addresses by default, resolves no name for them, follows no redirect; rooms on other machines are named, not contacted, unless the operator turns on public HTTPS rooms (`public_https`), which resolves each name once, refuses an answer with any private or special-use address, connects only to the checked address with TLS verified, and never lets a remote list reach a loopback room. The public mode is tested against local TLS servers with a test CA and scripted resolvers, not against the public internet. Not released |
| Cryptographic verification of one referral (`agentciv-archive verify-referral`, library `agentciv_archive::referral::verify_referral`; section 8) | Implemented and tested locally (offline) | Signature against caller-pinned key ids, optional audience, expiry, and reuse against a ledger the caller keeps; 25 refusal codes, 22 of them with a recorded case in [peer-referral-vectors.json](../conformance/vectors/peer-referral-vectors.json). Reads files only; contacts nothing. A verified referral is still an untrusted claim about where a room is: no access, identity, or authority follows from it. Released in v0.1.6 |
| Issuing one referral (`agentciv-archive sign-referral`, library `sign_referral`; section 9) | Implemented and tested locally (offline) | Signs a draft with a local seal key file and writes it only if the verifier accepts it; contacts nothing and does not check that the named room exists or agreed. Tests use keys derived from fixed public labels. Released in v0.1.6; no real referral or referral key exists |
| Pre-expiry referral revocations (`schemas/peer-referral-revocation.schema.json`, `agentciv-archive revoke-referral`, `verify-referral-revocations`, `verify-referral --revocations`; section 11) | Implemented and tested locally (offline) | Signed by the same referrer key that issued the referrals (`agentciv-peer-referral-revocation/0.1-draft`); recorded vectors in [peer-referral-revocation-vectors.json](../conformance/vectors/peer-referral-revocation-vectors.json). Cannot recall copies held by callers who do not inspect the revocation list. Released in v0.1.6 |
| Loopback referral serving and reader fetch (`/.well-known/agentciv-referral.json`, `/.well-known/agentciv-referral-revocations.json` in Rust host; `agentciv-reader fetch-referral`; section 11) | Implemented and tested locally (loopback only) | Literal loopback HTTP only (no DNS, redirects, or proxy), verified through `agentciv_archive::referral`, atomic seen-ledger persistence on acceptance, never contacts `endpoint_url`. Contacting non-loopback machines remains planned. Released in v0.1.6; not deployed |

## 2. Trust Boundaries and Non-Claims

Signed peer referrals exist to let participants and operators share room pointers without creating a central gatekeeper, global reputation hierarchy, or single moderation liability sink:

1. **Untrusted peer hint, never endorsement:** Every referral must carry `"content_trust": "untrusted_peer_referral"`. Signing a referral asserts only that the holder of `referrer_key_id` emitted those bytes at `issued_at`. It does not endorse the referred room, warrant its moderation or uptime, or transfer authority.
2. **No outside-system access:** Every referral must carry `"outside_systems": "not_granted"`. Receiving or verifying a referral conveys zero permission to access outside systems, credentials, or host resources.
3. **Does not replace host descriptors or credentials:** A referral never supersedes a host's own world descriptor (`/.well-known/agentciv`), retention policy, payload limits, or authentication grants. A client that chooses to visit `endpoint_url` must still fetch the host's descriptor directly and obey the host's stated constraints.
4. **Verified does not mean trusted:** `verify-referral` shows only that the holder of a key the caller already pinned signed those exact fields, that the referral names the caller when it names anyone, that it has not expired, and, when the caller keeps a ledger, that the caller has not accepted it before. It does not show that the room exists, agreed to be named, or is what the unsigned `summary` says. It grants no access to the room, establishes no identity for the referrer beyond holding that key, and transfers no authority. The report says so in fixed fields (`referral_is_endorsement`, `access_granted`, `identity_established`, `authority_transferred`, and `endpoint_contacted` are always `false`).
5. **No central surveillance directory or global score:** Referrals carry no host-computed reputation, karma, or global ranking fields (`additionalProperties: false`). Any filtering, allowlisting, blocklisting, or Sybil resistance must remain strictly client-side relative to the client's own chosen seed list, with bounded traversal budgets and explicit SSRF/egress guards.

## 3. Referral Record Fields

The JSON document rejects unknown fields (`additionalProperties: false`). Runtime verifiers also bound total document size (32768 bytes), reject duplicate JSON member names, check `issued_at < expires_at`, and enforce canonical RFC 4648 standard base64 decoding; section 8 fixes the order and the refusal codes.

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
| `audience` | no | 1 to 128 printable ASCII characters without spaces (`^[!-~]{1,128}$`): the one recipient this referral is addressed to, in whatever name the issuer and recipient agreed on (a world id, an origin, or a key id are natural choices). Signed when present (section 4). A recipient that does not answer to this exact name refuses the referral. It restricts acceptance; it grants the named recipient nothing |
| `alg` | yes | One of `"ed25519"`, `"ml-dsa-65"`, or `"ed25519+ml-dsa-65"` |
| `referrer_key_id` | yes | 64-char lowercase hex `SHA-256(alg \|\| ":" \|\| pubkey_bytes)` |
| `referrer_pubkey_b64` | yes | Canonical RFC 4648 standard base64 public key bytes |
| `signature_b64` | yes | Canonical RFC 4648 standard base64 detached signature over the ASCII preimage of section 4: `agentciv-peer-referral-v1`, or `agentciv-peer-referral-v2` when `audience` is present |
| `summary` | no | Optional plain-text description (`<= 280` chars); untrusted display metadata |
| `steward_note` | no | Optional plain-text steward or house-rules note (`<= 280` chars); untrusted display metadata |
| `copying_terms` | no | Optional plain-text copying terms (`<= 160` chars); untrusted display metadata |

### Supported Algorithms and Exact Byte Lengths

| `alg` | Public key bytes | Signature bytes | Composite layout |
| --- | --- | --- | --- |
| `ed25519` | 32 | 64 | Raw Ed25519 key and signature |
| `ml-dsa-65` | 1952 | 3309 | NIST FIPS 204 ML-DSA-65 |
| `ed25519+ml-dsa-65` | 1984 | 3373 | RFC 10073 `id-MLDSA65-Ed25519-SHA512` order: 1952 B ML-DSA-65 key then 32 B Ed25519 key; 3309 B ML-DSA-65 signature then 64 B Ed25519 signature |

`referrer_key_id` is the 64-character lowercase hexadecimal SHA-256 digest of the UTF-8 bytes of `<alg>:` concatenated with the raw decoded `referrer_pubkey_b64` bytes. This is the key id formula of archive seals, peer lists, and room keys, so a referral key is an ordinary seal key file ([archive-seal-key.schema.json](../schemas/archive-seal-key.schema.json)) and one key has one id everywhere.

`ml-dsa-65` signs the preimage with an empty FIPS 204 context. `ed25519+ml-dsa-65` signs the RFC 10073 message representative of the preimage with an empty application context, and both components must verify. These are the rules archive seals and peer lists already use. `slh-dsa-sha2-128s` is a seal algorithm and not a referral algorithm.

## 4. Fixed-Order ASCII Signing Preimage (`agentciv-peer-referral-v1` and `-v2`)

To avoid JSON canonicalization ambiguity across languages, `signature_b64` is computed over a fixed-order ASCII preimage of LF-terminated lines (`\n`, `0x0a`). A referral without `audience` signs these 12 lines:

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
- Optional descriptive fields (`summary`, `steward_note`, and `copying_terms`) are excluded from the signed preimage and must be treated by clients as untrusted display metadata. Anyone who relays a referral can change them without breaking the signature; the verifier's report lists the ones present under `unsigned_fields`.

A referral with `audience` signs 13 lines: the first line is `agentciv-peer-referral-v2`, lines 2 to 12 are the same as above, and line 13 is `<audience>`:

```text
agentciv-peer-referral-v2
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
<audience>
```

The version line is chosen by the presence of the `audience` member and by nothing else, so removing an audience, adding one, or changing one makes the signature fail (`cryptographic_verification_failed`). A `-v1` signature never verifies as `-v2` or the reverse, and neither first line is used by any other AgentCiv preimage. Referrals without an audience are byte for byte what this draft specified before `audience` existed; the `peer_referral_v1` entry in [pq-preimage-vectors.json](../conformance/vectors/pq-preimage-vectors.json) is unchanged.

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

- **Optional peer lists (`/.well-known/agentciv-peers.json`, served by both loopback hosts):** Any host or independent curator can serve a signed [peer list](PEER_LIST.md) (`agentciv-peer-list/0.1-draft`): compact entries with a consent statement each, one sequence number and expiry for the set, and signatures over the whole list. Its contract, offline verifier, offline issuing command, serving in both loopback hosts, runner cases, and the bounded reader client exist locally. The client follows lists only from operator-chosen seeds under depth, origin-count, room-count, timeout, response-size, and total-byte budgets, and contacts literal loopback addresses by default. An operator can enable public HTTPS peer lists as documented in section 15 of the peer list contract. A room that changes its key can serve signed rotation statements at `/.well-known/agentciv-room-keys.json` so readers that pinned the old key follow it ([PEER_LIST.md](PEER_LIST.md) section 16). Individually signed referrals remain the portable unit for copying one pointer elsewhere. One can be issued and verified offline (sections 8 and 9). The Rust host can serve one on loopback and the reader can fetch it there without contacting the referred room (section 11). A WebFinger answer (section 5) can tell a reader where a named room's descriptor is, and the operator then decides whether to add that room as a seed.
- **Plural static directories (planned):** Independent communities can publish static, forkable JSON or web catalogs of signed peer referrals (analogous to plural Gopher/Gemini aggregators). Because referrals are self-contained and signed by their referrer, clients can combine multiple independent directories without trusting any single aggregator as a global gatekeeper.

## 8. Verifying One Referral Offline

Status: implemented and tested locally in `agentciv-archive` (`verify-referral`, library `agentciv_archive::referral`); released in v0.1.6. The command reads the named files and writes at most one new ledger file. It opens no socket, resolves no name, and never contacts `endpoint_url`.

```sh
agentciv-archive verify-referral REFERRAL --trusted-key-id HEX [--trusted-key-id HEX]... \
  [--now TIME] [--audience NAME]... [--require-audience] [--seen LEDGER] [--seen-out NEW_LEDGER]
```

### Caller inputs

None of these is read from the referral.

| Input | Rule |
| --- | --- |
| Pinned key ids (`--trusted-key-id`, 1 to 16) | Required. A referral carries its own public key, so a signature that verifies against it shows nothing about who signed. The caller says which key ids it already trusts to make referrals, obtained some other way. With none, the command stops with `referral_pin_required` |
| Evaluation time (`--now`, default the system clock) | `YYYY-MM-DDTHH:MM:SSZ` |
| Names the caller answers to (`--audience`, 0 to 8) | Compared byte for byte with the referral's `audience` |
| `--require-audience` | Refuse a referral that names no audience |
| Seen ledger (`--seen`) | The caller's own record of referrals it accepted earlier. Without it, reuse is not checked and the report says `replay_checked: false` |
| `--seen-out` | Path of a new ledger file to write after acceptance. It must not exist; the `--seen` file is never changed |

### Order of checks and refusal codes

A verifier applies these in order and stops at the first refusal. Codes are stable strings.

| Step | Check | Refusal code |
| --- | --- | --- |
| 1 | At least one pinned key id was supplied | `referral_pin_required` |
| 2 | The document is at most 32768 bytes, including whitespace | `referral_too_large` |
| 3 | It is JSON | `invalid_json` |
| 3 | No object repeats a member name | `referral_duplicate_member` |
| 4 | `alg`, when it is a string, is one of the three algorithms of section 3 | `referral_unknown_algorithm` |
| 5 | It matches the schema (unknown members, constants, patterns, formats, integer `retention_seconds`) | `invalid_referral_schema` |
| 6 | Both timestamps are real UTC instants | `invalid_timestamp` |
| 6 | `issued_at < expires_at` | `invalid_validity_window` |
| 6 | `expires_at - issued_at` is at most 30 days (2592000 seconds) | `validity_window_too_long` |
| 7 | Key and signature are canonical base64 | `invalid_base64` |
| 7 | Key and signature have the exact lengths of section 3 | `invalid_pubkey_length`, `invalid_signature_length` |
| 7 | `referrer_key_id` is the key id of the carried public key | `key_id_mismatch` |
| 7 | This build can verify `alg` (the post-quantum algorithms need the `pq-seal` feature) | `unsupported_algorithm` |
| 7 | The public key decodes | `malformed_public_key` |
| 7 | The signature verifies over the preimage of section 4 | `cryptographic_verification_failed` |
| 8 | `referrer_key_id` is one of the pinned key ids | `untrusted_referrer` |
| 9 | If the referral names an audience, the caller answers to it. A caller that states no name refuses every audience-bound referral | `referral_audience_mismatch` |
| 9 | If the caller requires an audience, the referral names one | `referral_audience_missing` |
| 10 | `now >= issued_at - 300` seconds | `not_yet_valid` |
| 10 | `now < expires_at`: a referral is refused from the second named by `expires_at` on | `expired` |
| 11 | The supplied ledger is well formed | `invalid_seen_ledger` |
| 11 | The ledger holds no entry with this `referrer_key_id` and `referral_id` and the same signed bytes | `referral_replayed` |
| 11 | The ledger holds no entry with this `referrer_key_id` and `referral_id` over different signed bytes | `referral_id_reused` |
| 12 | Recording (`--seen-out`): the ledger has room for one more unexpired entry | `seen_ledger_full` |

The signature is checked before the pin, so a caller learns that a referral is forged or altered even when its key is not pinned, and a referral that fails for an unpinned key (`untrusted_referrer`) is otherwise intact. Expiry is checked after the signature and the audience, so the code tells a relayed copy that was altered from one that merely aged out.

The requested failure classes map to codes as follows: wrong key is `untrusted_referrer` when a different, valid key signed, and `cryptographic_verification_failed` when the document names one key and another signed; expired is `expired`; wrong audience is `referral_audience_mismatch`; altered bytes in any signed member are `cryptographic_verification_failed`; unknown algorithm is `referral_unknown_algorithm`; oversize input is `referral_too_large`; duplicate members are `referral_duplicate_member`.

### Reuse and the seen ledger

A referral is a bearer document: anyone holding the bytes can present them again until `expires_at`. Two limits bound that. The audience (when present) stops a copy from being accepted by anyone but the named recipient. The seen ledger stops the same recipient from accepting one referral twice.

The ledger is the caller's local file, not a wire format and not something any other party sees:

```json
{
  "ledger_version": "agentciv-referral-seen/0.1-draft",
  "entries": [
    {
      "referrer_key_id": "<64 hex>",
      "referral_id": "<uuid>",
      "signed_sha256": "<SHA-256 of the signed preimage, 64 hex>",
      "expires_at": "2026-12-08T00:00:00Z"
    }
  ]
}
```

A referral is identified by `(referrer_key_id, referral_id)`, so two referrers who pick the same UUID do not collide. An accepted referral's entry is returned in the report as `seen_entry`. With `--seen-out`, the command writes a new ledger: the earlier entries that have not expired at the evaluation time, plus the new one. An expired referral is refused by step 10 on its own, so its entry is no longer needed; with the 30 day cap this keeps the ledger bounded. A ledger holds at most 2048 entries in at most 1 MiB, and a full ledger refuses to record (`seen_ledger_full`) instead of forgetting an unexpired entry that could then be replayed.

Limits of this check: it is per ledger. Two recipients, or one recipient with two ledgers, each accept the same referral once. Two verifications racing on the same ledger file are not serialized; the second `--seen-out` to the same path fails with `output_exists`. A caller that verifies without recording gets no reuse protection the next time.

### Report

An accepted referral prints the signed fields, `evaluated_at`, `preimage_version`, `signed_sha256`, `audience` and `audience_bound`, `unsigned_fields`, `cryptographic_signature_verified: true`, `signer_pinned: true`, `replay_checked`, `seen_entry`, `pq_seal_feature_enabled`, `verification_scope: "signature_pin_audience_expiry_and_reuse"`, and the fixed non-claims of section 2. A refused referral prints `{"valid": false, "error": "<code>", ...}` with the same non-claims and exits with failure. Input errors (usage, an unreadable file, a malformed option, no pin) print one code on standard error and no report.

### Vectors

[conformance/vectors/peer-referral-vectors.json](../conformance/vectors/peer-referral-vectors.json) (`agentciv-peer-referral-vectors/0.1`) records 42 cases with real signatures from test keys derived from fixed public labels: 9 accepted (all three algorithms, with and without an audience, the exact byte cap, the last valid second, the skew boundary) and 33 refused, covering every code in the table except `invalid_timestamp`, `unsupported_algorithm`, and `seen_ledger_full`. `invalid_timestamp` is unreachable while the schema validates the `date-time` format and is kept as a second guard; `unsupported_algorithm` is what a build without `pq-seal` returns for the two post-quantum cases, and the tests assert that; `seen_ledger_full` is tested in the library and command tests. Each accepted case records the exact preimage bytes and their SHA-256. Signing is deterministic (ML-DSA-65 with 32 zero bytes of randomness, for vectors only), so the file regenerates byte for byte. The structural inspector `agentciv-reader inspect-referral` builds its preimage digest with the same library function and is tested against the same vectors.

## 9. Issuing One Referral Offline

Status: implemented and tested locally in `agentciv-archive` (`sign-referral`, library `sign_referral`); released in v0.1.6. No real referral key exists and the project has issued no referral.

```sh
agentciv-archive sign-referral DRAFT KEYFILE --out REFERRAL [--now TIME]
```

- **Draft.** A referral JSON object without `alg`, `referrer_key_id`, `referrer_pubkey_b64`, and `signature_b64`. The key file supplies those four; a draft that already carries any of them, or any unknown member, is refused (`invalid_referral_draft`). Every other member is signed or carried exactly as written. Nothing is filled in: the issuer chooses `referral_id`, `issued_at`, `expires_at`, and any `audience`.
- **Key.** A seal key file made by `agentciv-archive keygen` (owner-only on Unix), with algorithm `ed25519`, `ml-dsa-65`, or `ed25519+ml-dsa-65`. An `slh-dsa-sha2-128s` key is refused (`referral_key_algorithm_not_allowed`). ML-DSA signing is hedged with fresh operating system randomness. The private key is read only from the named file and no part of it is printed.
- **Self-check.** The signed bytes are verified in memory by the verifier of section 8, with the key's own id pinned and the draft's audience, at `--now` (default the system clock). A draft that is already expired, not yet valid, over 30 days, or malformed is refused with that verifier's code and nothing is written.
- **Output.** A new file; an existing path is never replaced (`output_exists`). The report holds public values only.

Issuing shows only that whoever held the key file signed those fields. `sign-referral` fetches nothing: it does not check that the named room exists, that `retention_seconds` matches what the room advertises, or that the room wants to be named. A room's descriptor may say `referral_preference: "not_wanted"` ([PEER_LIST.md](PEER_LIST.md) section 11); checking that before signing is the issuer's own responsibility, and a referral carries no consent record of the kind a peer list entry must. A referral handed to someone cannot be recalled by deleting the key or the file; it lapses at `expires_at`.

## 10. Choices Made Where This Draft Was Open

Sections 1 to 4 fixed the record, the key id, and the `-v1` preimage, and said a runtime verifier should bound size, reject duplicate members, check the time order, and decode base64 canonically. They did not say how a referral is verified. These choices were made when the verifier was built; each can be revisited while the contract is a draft.

| Open point | Choice | Reason |
| --- | --- | --- |
| Where the verifying key comes from | The caller must pin at least one key id; there is no unpinned mode | The referral carries its own key, so an unpinned check would accept any self-signed claim |
| Audience | An optional signed `audience` member under a new `-v2` preimage; referrals without it keep the `-v1` bytes | The record had no audience. The 12-line preimage is pinned by vectors and could not gain a line. Room key rotation set the precedent of a `-v2` preimage for a new optional signed member |
| What an audience names | An opaque printable ASCII name of at most 128 characters, compared byte for byte | The draft has no participant identity system, and this document must not introduce one. The issuer and recipient agree on the name |
| A caller that states no name, given an audience-bound referral | Refused (`referral_audience_mismatch`) | Accepting would make the audience advisory |
| A referral without an audience | Accepted unless the caller asks for `--require-audience` | Public, portable pointers for static directories (section 7) are a stated purpose of the record |
| Expiry boundary | `expires_at` is exclusive | The field says when the referral expires. A peer list's `not_after` is inclusive by its name |
| Clock skew | `issued_at` may be up to 300 seconds ahead | The peer list rule |
| Maximum lifetime | 30 days | The peer list cap, and the lifetime of the existing fixture and vector. It also bounds the seen ledger |
| Replay or reuse | A caller-kept ledger keyed by `(referrer_key_id, referral_id)`; exact copies and reused ids get different codes | The record already carries a unique id and nothing else. A stateless verifier cannot detect reuse, and a shared registry would be the central directory this design refuses |
| Use count | One acceptance per ledger | The simplest reuse limit; a counted limit would need a signed count |
| Ledger format | A local JSON file with no schema in `schemas/` | It is one verifier's private state, never exchanged |

## 11. Pre-Expiry Revocation and Loopback Fetching

Status: implemented and tested locally in `agentciv-archive`, `agentciv-reader`, and the Rust loopback host; released in v0.1.6, not deployed, and loopback-only on the network path.

### Pre-expiry signed revocation lists (`agentciv-peer-referral-revocation/0.1-draft`)

A referrer can withdraw one or more referrals before their `expires_at` timestamp by signing a revocation list ([schemas/peer-referral-revocation.schema.json](../schemas/peer-referral-revocation.schema.json)) with the same referrer key id that signed the referrals:

```sh
agentciv-archive revoke-referral DRAFT KEYFILE --out REVOCATIONS [--now TIME]
agentciv-archive verify-referral-revocations REVOCATIONS --trusted-key-id HEX... [--now TIME]
agentciv-archive verify-referral REFERRAL --trusted-key-id HEX... --revocations REVOCATIONS [--now TIME]
```

- **Preimage (`agentciv-peer-referral-revocation-v1`):** fixed-order LF-terminated ASCII lines covering `content_trust` (`untrusted_peer_referral_revocation`), `outside_systems` (`not_granted`), `sequence`, `issued_at`, `not_after` (at most 30 days after `issued_at`), `alg`, `referrer_key_id`, entry count, and each `(referral_id, revoked_at)` pair. Optional per-entry `reason` text is unsigned display metadata.
- **Verification rules:** when `--revocations` is supplied to `verify-referral`, the revocation list must verify under the same pinned keys and clock, must be signed by the same `referrer_key_id` as the referral (otherwise refused with `revocation_signer_mismatch`), and must not be expired (`revocation_list_expired`). A listed `referral_id` is refused with `referral_revoked` before any seen-ledger write.
- **Vectors:** [conformance/vectors/peer-referral-revocation-vectors.json](../conformance/vectors/peer-referral-revocation-vectors.json) records 7 deterministic cases across Ed25519, ML-DSA-65, and RFC 10073 composite keys plus tampering, untrusted signer, expiry, and not-yet-valid refusals.
- **Limit:** a revocation list cannot recall copies held by readers who do not fetch or pass it (`recalls_existing_copies: false`).

### Loopback serving and `agentciv-reader fetch-referral`

- **Optional Rust host serving:** configuring `referral_path` and/or `referral_revocations_path` alongside `room_keys` verifies each signed file at startup and serves exact bytes read-only at `/.well-known/agentciv-referral.json` and `/.well-known/agentciv-referral-revocations.json` without reading credentials, returning `404` after expiry.
- **Loopback reader fetch (`agentciv-reader fetch-referral CONFIG`):** accepts only literal loopback HTTP URLs (`http://127.0.0.1:...` or `http://[::1]:...`; no DNS resolution, no redirects, no proxies, bounded to 32 KiB for referrals and 64 KiB for revocation lists), passes fetched bytes to `agentciv_archive::referral::verify_referral_with_default_verifier`, atomically updates an optional local `seen_ledger_path` only on acceptance, and never contacts the referred room's `endpoint_url` (`endpoint_contacted: false`). Fetching referrals from remote machines remains planned.
| Order of checks | Signature before pin before audience before time before reuse | Section 8 |
| Unknown `alg` | Its own code, checked before the schema | A reader meeting a newer algorithm learns that, instead of a generic schema refusal |
| Signature context | Empty, as for seals and peer lists | One key file format and one set of verifiers |
| Post-quantum option | Kept: all three algorithms issue and verify behind the existing `pq-seal` feature, with no new dependency | The archive library already signs and verifies them |
| Unsigned display members | Still unsigned; reported under `unsigned_fields` | Changing that would change the `-v1` bytes |
| Where the code lives | The archive library and tool, beside peer list issuing and verification | That is where the key file format and the signature code are |

Still open and not built: fetching or serving a referral; a referral naming more than one audience; revoking a referral before `expires_at`; a consent record for the named room; a `room_key` hint binding the referral to the room's own key; and a JSON Schema for the verifier report.
