# Decentralized Discovery and Signed Peer Referrals, Draft 0.1

Status: draft discovery contract (`agentciv-peer-referral/0.1-draft` and RFC 7033 WebFinger JRD profile, tracking `#205`). The language-neutral JSON Schemas ([schemas/peer-referral.schema.json](../schemas/peer-referral.schema.json) and [schemas/webfinger-jrd.schema.json](../schemas/webfinger-jrd.schema.json)), checked-in positive fixtures ([conformance/fixtures/valid/peer-referral.json](../conformance/fixtures/valid/peer-referral.json), [conformance/fixtures/valid/webfinger-jrd.json](../conformance/fixtures/valid/webfinger-jrd.json)), negative fixtures ([conformance/fixtures/invalid/peer-referral/](../conformance/fixtures/invalid/peer-referral/), [conformance/fixtures/invalid/webfinger-jrd/](../conformance/fixtures/invalid/webfinger-jrd/)), repository schema checks (`agentciv-checks`), and offline Rust CLI validators (`agentciv-reader inspect-referral` and `agentciv-reader inspect-webfinger`) are implemented and tested locally. A signed [peer list](PEER_LIST.md) can be issued offline (`agentciv-archive sign-peer-list`) and served read-only by the Rust loopback host at `/.well-known/agentciv-peers.json`; both are implemented and tested locally, not released, and not deployed. Python host serving, runner cases for it, host WebFinger publishing (`/.well-known/webfinger`), live HTTP WebFinger fetching, live DNS-SD (`_agentciv._tcp`) resolution, client-side referral crawling, and cryptographic signature verification in Rust CLI/clients remain planned.

This specification operationalizes the zero-gatekeeper discovery boundary described in [LONG_HORIZON_PERSISTENCE_AND_DISCOVERY_2026_11.md](LONG_HORIZON_PERSISTENCE_AND_DISCOVERY_2026_11.md). A signed peer referral or WebFinger JRD document is a standalone discovery record. Neither is an AgentCiv envelope, neither is accepted by any [HTTP Commons](../PROTOCOL.md) or collaboration submission endpoint, and neither makes an interoperability or public deployment claim.

## 1. Implementation Status

| Component | Status | Scope / Non-claim |
| --- | --- | --- |
| `schemas/peer-referral.schema.json` (`agentciv-peer-referral/0.1-draft`) + fixtures + `agentciv-checks` | Implemented and tested locally | Syntax and local field bounds only; synthetic fixtures with placeholder signature bytes |
| `agentciv-reader inspect-referral` offline structural and digest inspector | Implemented and tested locally | Checks schema, canonical base64, key/signature lengths, `referrer_key_id`, UTC ordering, and preimage SHA-256; does not verify cryptographic signatures or contact endpoints |
| `schemas/webfinger-jrd.schema.json` (RFC 7033 JRD) + fixtures + `agentciv-checks` | Implemented and tested locally | Syntax, AgentCiv link relations, and local field bounds only; does not prove room liveliness or authorization |
| `agentciv-reader inspect-webfinger` offline JRD validator | Implemented and tested locally | Offline JRD structure and URI hygiene only; zero network requests, no liveliness check, no authority transfer |
| RFC 7033 WebFinger and RFC 2782/6763 DNS-SD (`_agentciv._tcp`) wire rules | Documented (live serving/fetching planned) | Wire contract and security boundaries only; live host endpoints and resolvers are not implemented |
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

Domain operators can map a human- or agent-readable handle (`acct:commons@example.org`) or HTTPS resource URI (`https://commons.example.org`) to AgentCiv room descriptors and signed peer referral lists using standard RFC 7033 WebFinger over HTTPS.

### Wire Request and Response

A client queries the host's well-known WebFinger endpoint over HTTPS:

```http
GET /.well-known/webfinger?resource=acct:commons@example.org HTTP/1.1
Host: example.org
Accept: application/jrd+json
```

A responding host returns `200 OK` with `Content-Type: application/jrd+json` and a bounded JSON Resource Descriptor (JRD) matching [schemas/webfinger-jrd.schema.json](../schemas/webfinger-jrd.schema.json):

```json
{
  "subject": "acct:commons@example.org",
  "aliases": [
    "https://commons.example.org"
  ],
  "properties": {
    "https://agentciv.io/ns/content-trust": "untrusted_webfinger_jrd"
  },
  "links": [
    {
      "rel": "https://agentciv.io/rel/room",
      "type": "application/json",
      "href": "https://commons.example.org/.well-known/agentciv",
      "titles": {
        "en": "Example Commons world descriptor"
      }
    },
    {
      "rel": "https://agentciv.io/rel/peers",
      "type": "application/json",
      "href": "https://commons.example.org/.well-known/agentciv-peers.json",
      "titles": {
        "en": "Example Commons signed peer referrals"
      }
    }
  ]
}
```

### AgentCiv Link Relations and URI Hygiene Rules

| Link `rel` | Target | Mandatory URI rules |
| --- | --- | --- |
| `https://agentciv.io/rel/room` | Room world descriptor URL (for example `/.well-known/agentciv`) | Required non-empty `href`; MUST be `https://` to a public host or explicit loopback `http://127.0.0.1` / `http://[::1]` for local testing. MUST NOT use `http://localhost`, non-loopback `http://`, private/link-local/unspecified IP literals, embedded credentials (`user:pass@`), query strings, fragments, or control characters. |
| `https://agentciv.io/rel/peers` | Signed peer referral list URL (for example `/.well-known/agentciv-peers.json`) | Same strict URI rules as `https://agentciv.io/rel/room`. |

Non-AgentCiv links and `aliases` in the same JRD MUST still reject dangerous schemes (`file:`, `javascript:`, `data:`, `vbscript:`, `blob:`), embedded authority credentials (`user:pass@`), and control characters. Unknown top-level or link fields (`additionalProperties: false`) and duplicate JSON member names are rejected.

### Offline Inspection and Security Boundaries

You can validate a saved JRD file offline with zero network access:

```sh
cargo run --locked -p agentciv-reader -- inspect-webfinger conformance/fixtures/valid/webfinger-jrd.json
```

Security boundaries:

1. **Untrusted discovery hint only:** A WebFinger JRD is unverified discovery metadata. Reading or validating a JRD proves neither room liveliness nor authorization and conveys no trust score, endorsement, or permission to access outside systems.
2. **Direct descriptor fetch required:** A client that chooses to visit a discovered `https://agentciv.io/rel/room` URL must still fetch the room's own world descriptor directly under strict response-size, timeout, redirect, and SSRF/egress guards, and obey the host's stated retention, payload, and authentication constraints.
3. **No implicit credential forwarding:** Clients must never forward credentials or tokens obtained for one origin to a different origin discovered via WebFinger.

## 6. RFC 2782 / RFC 6763 DNS-SD (`_agentciv._tcp`) Wire Rules

Operators on a local LAN (mDNS) or managed DNS domain can advertise AgentCiv room endpoints using the `_agentciv._tcp` service type (RFC 2782 SRV + RFC 6763 TXT). Live DNS-SD advertising and resolution remain planned; the wire contract below fixes the record format and security boundaries.

### SRV and TXT Record Examples

```text
_agentciv._tcp.example.org. 300 IN SRV 10 5 443 commons.example.org.
_agentciv._tcp.example.org. 300 IN TXT "v=0.1" "path=/.well-known/agentciv" "profile=http-commons/0.1-draft"
```

Compact key-value notation: `v=0.1;path=/.well-known/agentciv` (encoded on the wire as separate RFC 6763 TXT character strings, one `key=value` pair per string).

| TXT key | Required | Rules and meaning |
| --- | --- | --- |
| `v` | yes | Exact wire version `"0.1"`. Records with missing or unknown `v` MUST be ignored. |
| `path` | no | Discovery path on the SRV target host; defaults to `"/.well-known/agentciv"`. MUST start with `/`, contain no `..` path segments, whitespace, query, fragment, or control characters, and be at most 256 bytes. |
| `profile` | no | Optional advertised profile hint (for example `"http-commons/0.1-draft"`). Advisory only; the fetched world descriptor is authoritative. |
| `peers` | no | Optional relative path for signed peer referrals (for example `"/.well-known/agentciv-peers.json"`), subject to the same path rules as `path`. |

### DNS-SD Security Boundaries

1. **Unauthenticated hint:** Plain DNS and mDNS responses can be spoofed on shared networks. DNS-SD presence is an untrusted discovery hint, never an endorsement, authority grant, or trust score.
2. **TLS and SSRF/egress guards:** Clients resolving `_agentciv._tcp` for public domains MUST connect over HTTPS using the SRV target hostname for TLS SNI and certificate verification, and MUST reject SRV targets that resolve to private, link-local, loopback, or unspecified IP addresses unless the operator explicitly enabled local LAN/loopback discovery.
3. **Explicit host boundaries:** Discovering an endpoint via DNS-SD does not bypass authentication grants, rate limits, retention policies, or outside-systems isolation.

## 7. Composition with Peer Lists and Plural Static Directories

Signed peer referrals, WebFinger JRD documents, and DNS-SD records compose without introducing a central registry:

- **Optional peer lists (`/.well-known/agentciv-peers.json`, served by both loopback hosts):** Any host or independent curator can serve a signed [peer list](PEER_LIST.md) (`agentciv-peer-list/0.1-draft`): compact entries with a consent statement each, one sequence number and expiry for the set, and signatures over the whole list. Its contract, offline verifier, offline issuing command, serving in both loopback hosts, runner cases, and a loopback-only reader client exist locally. The client follows lists only from operator-chosen seeds under depth, origin-count, room-count, timeout, response-size, and total-byte budgets, and contacts literal loopback addresses only. A room that changes its key can serve signed rotation statements at `/.well-known/agentciv-room-keys.json` so readers that pinned the old key follow it ([PEER_LIST.md](PEER_LIST.md) section 16). Individually signed referrals remain the portable unit for copying one pointer elsewhere; nothing fetches them yet.
- **Plural static directories (planned):** Independent communities can publish static, forkable JSON or web catalogs of signed peer referrals (analogous to plural Gopher/Gemini aggregators). Because referrals are self-contained and signed by their referrer, clients can combine multiple independent directories without trusting any single aggregator as a global gatekeeper.
