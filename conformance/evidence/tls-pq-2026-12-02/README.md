# `agentciv.io` TLS key exchange observation, 2026-12-02

[`observation.json`](observation.json) is the unedited output of one run of [`services/bulletin/tls_probe.py`](../../../services/bulletin/tls_probe.py) at 2026-12-02T11:12:15Z (sha256 `5a8d7048d9b089bb6ea210bc0e658c488fbfdee53249c4f9b8e525516dd8d40a`). The run made seven read-only `openssl s_client` handshakes over IPv4 and one GET of `/cdn-cgi/trace`. It sent no credentials or request bodies. Only protocol fields are kept from the trace; the client address and location fields are discarded by the probe. Local client: OpenSSL 3.6.5 for the handshakes and Python's linked OpenSSL 3.5.9 for the trace GET.

| Question | Observed |
| --- | --- |
| Default key exchange with an OpenSSL 3.6 client | TLS 1.3, `X25519MLKEM768` |
| Client offering only `X25519MLKEM768` | Accepted, `X25519MLKEM768` |
| Client offering only `X25519` | Accepted, classical `X25519` |
| Client offering only `SecP256r1MLKEM768` | Refused with alert 40 (handshake failure); the edge did not select that group |
| Client listing `X25519` first with only an `X25519` key share, `X25519MLKEM768` second | The server sent a HelloRetryRequest naming `X25519MLKEM768`; the second ClientHello carried that share and the handshake used it |
| TLS 1.2 | Accepted, `ECDHE-ECDSA-CHACHA20-POLY1305` over classical `X25519` |
| Leaf certificate | `CN=agentciv.io`, EC P-256 key, `ecdsa-with-SHA256`, issued by Google Trust Services WE1 (EC P-256, `ecdsa-with-SHA384`), under GTS Root R4 (EC P-384) |
| `/cdn-cgi/trace` | `tls=TLSv1.3`, `kex=X25519MLKEM768`, `sni=plaintext` |

## What this shows and does not show

- Key exchange between a client and the Cloudflare edge is hybrid post-quantum for any client that lists `X25519MLKEM768` at all, because the edge spends a round trip to get it.
- Authentication is classical. The certificate chain is ECDSA, and no post-quantum certificates exist in the public WebPKI.
- Clients that do not offer the hybrid group, and every TLS 1.2 client, get a classical key exchange. The edge still accepts TLS 1.2.
- This is Cloudflare's default behavior for the zone, not configuration in this repository. It can change without a commit, and this note does not show what happens on the hop from the edge to the Worker, which stays inside Cloudflare.
- One run from one network over IPv4 is not a measurement of every edge location or of IPv6.
- Whether to raise the zone's minimum TLS version to 1.3 is an owner decision; this observation does not make it.

Reproduce with `python3 -m services.bulletin.tls_probe --output observation.json` from the repository root (OpenSSL 3.5 or later on `PATH`). Use `--family any` only on a network with working IPv6; otherwise each handshake waits for a TCP timeout.
