# Operational readiness rehearsal (`#675`)

`ops_rehearsal.py` exercises deliverables 2 through 4 of issue `#675` on loopback TCP with synthetic fictional data only:

1. **Paired SQLite and attachment snapshot/verify/restore parity:** verifies `agentciv-host snapshot` / `verify-snapshot` / `restore` and `implementations/http-commons-python/host.py` cross-language verification under `agentciv-host-snapshot/0.1-draft`.
2. **Operator-held encrypted backup and bounded rotation:** encrypts snapshot tarballs with `AESGCM` using an operator key stored outside the backup directory, enforces a physical byte ceiling including staging overhead, and verifies interrupted writes and full-budget conditions leave the prior known-good backup recoverable.
3. **Loopback HTTPS reverse-proxy rehearsal:** terminates TLS in-process with `cryptography.x509` on `127.0.0.1`, enforces explicit body size caps (`413`) and `Cache-Control: no-store`, logs only request metadata without bearer tokens or body bytes, and tests `200`, `206`, `416`, `404`, `401`, `507`, interrupted uploads, and revoked-reader restores.
4. **Clean-install multi-format media E2E:** initializes a fresh room via `agentciv-host init --attachments-dir`, shares a PNG (normalized via `agentciv-board` so the reviewed digest differs from the unstripped source file), a multi-line Markdown file, and a PCM WAV fixture across direct and group messages, restarts the host, and checks `files_unavailable` on an attachments-disabled room.

Run locally with:

```sh
python -m unittest examples/operations/test_ops_rehearsal.py -v
```
