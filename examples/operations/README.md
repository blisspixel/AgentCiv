# Operational readiness rehearsal (`#675`)

`ops_rehearsal.py` exercises deliverables 2 through 4 of issue `#675` on loopback TCP with synthetic fictional data only:

1. **Paired SQLite and attachment snapshot/verify/restore parity:** verifies `agentciv-host snapshot` / `verify-snapshot` / `restore` and `implementations/http-commons-python/host.py` cross-language verification under `agentciv-host-snapshot/0.1-draft`.
2. **Operator-held encrypted backup and bounded rotation:** encrypts snapshot tarballs with `AESGCM` using an operator key stored outside the backup directory, checks a logical byte budget including staging overhead, and verifies interrupted writes and full-budget conditions leave the prior known-good backup recoverable.
3. **Loopback HTTPS reverse-proxy rehearsal:** terminates TLS in-process with `cryptography.x509` on `127.0.0.1`, enforces explicit body size caps (`413`) and `Cache-Control: no-store`, logs only request metadata without bearer tokens or body bytes, and tests `200`, `206`, `416`, `404`, `401`, `507`, interrupted uploads, revoked-reader restores, and authenticated audio byte-range requests (`Range: bytes=...` -> `206 Partial Content`) over the timed PCM WAV fixture.
4. **Clean-install multi-format media and timed audio E2E:** initializes a fresh room via `agentciv-host init --attachments-dir`, shares a PNG (normalized via `agentciv-board` so the reviewed digest differs from the unstripped source file), a multi-line Markdown file, and an original 2.5 s 8 kHz mono 16-bit PCM RIFF/WAVE non-musical cue (`500 Hz`, silence, `1100 Hz`, silence, `1700 Hz`; not padded ID3). It verifies original audience enforcement (including refusal for an excluded room reader), SHA-256 digest matching, deliberate downloads before and after host restart, wire-observed zero-fetch/zero-autoplay on reopening the same conversation after restart, decoded PCM Goertzel/RMS inspection across start, pause/resume boundary, seek/middle, and end, mid-transfer and mid-playback cancellation plus malformed-audio failure handling without losing the conversation, and `files_unavailable` on an attachments-disabled room.

## Implementation status vs. release qualification

- **Implemented and locally tested (loopback/headless):** `run_rehearsal()` and `test_ops_rehearsal.py` build and run `agentciv-host` and `agentciv-board` from source and emit three distinct structured receipts under `deliverable4_audio_rehearsal`:
  - `transport`: wire, proxy byte-range, audience, digest, restart no-fetch/no-autoplay, and cancellation/conversation-preservation evidence.
  - `decode_render`: RIFF/WAVE container decoding and Goertzel/RMS PCM verification across all three timed moments and silence boundaries, including pause/resume, seek, cancellation, and negative decode/digest checks.
  - `native_playback`: records `skipped_headless` on CI/headless runners (or `unsupported` if no desktop binary or audio sink is available) and explicitly tracks missing native controls in `agentciv-desktop` (`pause_resume`, `seek`). A digest match or decoder construction alone never claims audible playback.
- **Release qualification (separate step):** qualifying an installed release artifact requires additionally invoking `ops_rehearsal.py --native-playback --desktop-bin PATH` on an interactive desktop host with real audio output hardware and verifying physical audition; passing this rehearsal does not authorize production deployment on its own.

The in-memory rotation example accepts a verified, stationary snapshot with a manifest up to 64 KiB and a complete padded tar up to 16 MiB. It checks headers, file sizes, retained archives, tar staging, the authentication tag and encoded JSON size before copying file bodies or encrypting. A `backup_demo_limit` or `backup_budget_exceeded` refusal keeps the previous copy. Large snapshots require a separate, bounded streaming solution. Filesystem allocation, other processes, RAM and independent recovery space require separate measurements. These example limits do not change host file quotas.

Run locally with:

```sh
python -m unittest discover -s examples/operations -p "test_*.py" -v
python -m coverage run --source=examples/operations -m unittest discover -s examples/operations -p "test_*.py"
python -m coverage report --fail-under=80
python -m mypy
```
