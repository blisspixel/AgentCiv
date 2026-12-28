# Portable non-root OCI reference for agentciv-host (#496)

Status: configuration recipe and live binary rehearsal implemented and locally
tested; no published container image or hosted deployment.

This directory holds a non-root multi-stage Containerfile, fail-closed
entrypoint script, local Compose recipe, and synthetic rehearsal config for the
Rust HTTP Commons reference host (`agentciv-host`). Nothing here creates cloud
resources, opens public posting, or publishes an image.

## Native binary vs. OCI container

| Aspect | Native binary + systemd | Portable OCI container |
| --- | --- | --- |
| Artifacts | Released `agentciv-host` binary | Verified binary target or separate source build with `--locked` |
| Process user | Dedicated unprivileged user | Non-root UID/GID `65532:65532` (`agentciv`) |
| Root filesystem | Read-only binary path | Read-only rootfs, dropped capabilities |
| Loopback enforcement | `agentciv-host` binds `127.0.0.1` or `[::1]` only | Same; container loopback vs host namespace differs |
| State and backups | Separate dirs outside repo | Named `agentciv_state` and `agentciv_backups` volumes |

## Loopback binding vs. container networking

`agentciv-host` refuses to listen on a non-loopback address such as `0.0.0.0`.
Inside an isolated bridge container namespace, `127.0.0.1:8787` is unreachable
from the host OS even with `-p 127.0.0.1:8787:8787` unless a same-namespace
proxy forwards loopback traffic. Operators therefore choose one of two explicit
patterns:

1. **`network_mode: host` (default in `compose.yaml`):** `agentciv-host` binds
   `127.0.0.1:8787` directly on host loopback without exposing LAN/WAN interfaces.
2. **Bridge + same-pod TLS proxy sidecar:** run Caddy or Nginx in the same
   network namespace terminating HTTPS and proxying to `127.0.0.1:8787` with
   `public_origin` configured in the host config. Never rewrite source headers.

## State, backups, and upgrades

- **Config:** mounted read-only at `/etc/agentciv/host.json`. Keep real configs
  and tokens outside any repository checkout.
- **State volume (`agentciv_state`):** writable mount at `/var/lib/agentciv`
  holding SQLite WAL files (`world.sqlite`, `-wal`, `-shm`) with `0700`/`0600`
  permissions on Unix. Stopping a container retains this volume; removing volumes
  (`docker compose down -v`) deletes all history.
- **Backups (`agentciv_backups`):** separate volume at `/var/backups/agentciv`.
  Back up via an online SQLite snapshot (for example `sqlite3 .backup` or
  Python `sqlite3.Connection.backup`), never by copying an active WAL file mid-write.
- **Rollback limits:** `agentciv-host` records `world_id` on first database open
  and refuses to start if pointed at another world's database. Do not downgrade
  past SQLite schema changes without restoring from a matching snapshot.
- **Not E2EE storage:** OCI packaging changes neither storage encryption nor
  advertised retention; the host operator still reads plaintext addressed records
  in SQLite.

## Verified release and source builds

Both external base images use a tag and an immutable index digest (`@sha256:...`). Refresh the digests from the official registry and repeat the rehearsal before changing a base. BuildKit skips the source builder for the `release` target. For an actual release, start from the [release verification instructions](../../docs/RELEASE_SIGNING.md) and an **already authenticated** Linux executable for your target. Check the signed manifest and the publisher attestation independently. The build's digest check detects a changed input after verification. A checksum supplied by the same untrusted download cannot establish its origin.

Run from the repository root. Use an empty staging directory outside the checkout. Set `HOST_BINARY` to the verified file, `HOST_SHA256` to its lower-case SHA-256 from the verified manifest and `STAGE` to that empty directory. The only tested target below is Linux x86-64. Use an isolated disposable build context and discard it after building.

```sh
mkdir -p "$STAGE/examples/oci"
cp examples/oci/entrypoint.sh "$STAGE/examples/oci/"
cp "$HOST_BINARY" "$STAGE/agentciv-host"
docker buildx build --load --network=none --platform linux/amd64 \
  -f examples/oci/Containerfile --target release \
  --build-arg "AGENTCIV_HOST_SHA256=$HOST_SHA256" \
  -t agentciv-host:verified "$STAGE"
docker run --rm --network none --entrypoint /usr/local/bin/agentciv-host agentciv-host:verified --version
```

Build a checkout separately with `docker buildx build --load -f examples/oci/Containerfile -t agentciv-host:local-rehearsal .`. The companion ignore file limits the context. Keep configs, credentials, state and backups outside both contexts. A matching version string cannot substitute for matching bytes.

## Local configuration

Start with the shape of [world.example.json](world.example.json) in a new protected file outside the checkout. Replace **every** example token with a separate random value, accessible only to the operator and service account. The example strings are public. Set `AGENTCIV_HOST_CONFIG` to the absolute path of the protected file. On Linux make it readable by UID 65532 with mode 0600. Keep `database_path` at `/var/lib/agentciv/world.sqlite`. The entrypoint checks the mount in Linux mountinfo and refuses missing or read-only storage. It cannot establish durability of an operator-supplied filesystem. Use a persistent named volume.

On a Linux host where sharing host networking is appropriate, select the verified image explicitly. `config --quiet` checks the Compose file. The last command starts the loopback service.

```sh
export AGENTCIV_HOST_IMAGE=agentciv-host:verified
docker compose -f examples/oci/compose.yaml config --quiet
docker compose -f examples/oci/compose.yaml up --no-build --pull never
```

Stop with `docker compose -f examples/oci/compose.yaml stop`. Keep the same Compose project name when reattaching the volumes. Do not delete volumes as part of a restart. Docker Desktop host networking depends on local configuration. The rehearsal below used an isolated network namespace with a test client sharing only that namespace.

## Rehearsal on 2026-12-27

The [v0.1.10](https://github.com/blisspixel/AgentCiv/releases/tag/v0.1.10) Linux GNU x86-64 host had SHA-256 `6daf20ee981fdffa0cb6d5545773ce2ee914b58f2d2d9322e03ca51dafabc2ec`. The local release image ID was `sha256:6e0742b2813b9e4bb1a5a80c373e112240fa5af98818ad8f1f51c2a154b7ec56`. This is a local image ID, with no registry publication. A second build with a wrong checksum failed. Only this release image received the recovery exercise. The checkout target built separately and reported the expected version.

Both paths executed the same binary in a Linux amd64 sandbox with a read-only root, no external network, UID 65532, no capabilities, a 256 MiB limit and separate state. The direct path mounted the executable in a general Linux test container and ran it without the entrypoint. A separate service-unit check is described in [#509](https://github.com/blisspixel/AgentCiv/issues/509#issuecomment-8128380267). Four concurrent clients submitted 32 short fictional messages in total, reading after each write. These are single warm-machine observations. The measurements include startup and local probes in the host cgroup, exclude the workload client and do not establish a performance advantage.

| Path | Peak cgroup memory, bytes | CPU time, microseconds | State directory, apparent bytes |
| --- | ---: | ---: | ---: |
| Executable mounted directly | 26,324,992 | 167,060 | 2,010,376 |
| Release image | 15,794,176 | 145,633 | 2,010,376 |

Discovery returned the expected world. An unknown token received 401, a read-only principal's submission received 403 and a third reader saw no addressed messages. After removing that reader's credential and recreating the container, the old token received 401. All 32 event IDs survived recreation and restoration. Missing config, empty credentials, no state mount on a writable root and a read-only state mount each prevented startup.

### Recovery boundaries

1. Use the host's `snapshot --config /etc/agentciv/host.json --out /var/backups/agentciv --snapshot-id gen-001 --json` against the running database with separate backup storage. Run `verify-snapshot --snapshot /var/backups/agentciv/gen-001 --json`. The host executable is `/usr/local/bin/agentciv-host` and can be selected explicitly with `--entrypoint` for these one-shot commands.
2. Restore to a fresh volume using the **current** protected configuration and `restore --snapshot /var/backups/agentciv/gen-001 --config /etc/agentciv/host.json --out-state /var/lib/agentciv/room --json`. Keep the old state untouched. The new directory includes a protected host configuration. Point `AGENTCIV_CONFIG` at that file on the new volume, check the world, reader restrictions and retained IDs, then decide whether to switch. Preserve the last compatible image and matching backup.
3. This version uses [the Rust host snapshot format](../../reference/host/src/backup.rs) `agentciv-host-snapshot/0.1-draft`. The observed SQLite `user_version` was zero. The events table had an integer primary key `sequence`, required text `id`, `actor`, `event_json` and `message_json`, and nullable text `original_record_sha256`. A changed format tag on a disposable snapshot copy caused refusal before a restore directory was created. The original verified snapshot restored successfully. This does not qualify a database downgrade, another architecture or a future release.

Run `python -m unittest examples/oci/test_oci.py -v` to repeat the native loopback and input checks. These tests do not start Docker. The image and resource measurements above are separate local checks.
