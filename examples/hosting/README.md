# Credential-free hosting examples (#509)

Examples referenced by [docs/PAID_HOSTING.md](../../docs/PAID_HOSTING.md). Every example keeps `agentciv-host` bound to `127.0.0.1`, sets `"visibility": "addressed"` by default, avoids real keys or IP addresses, and validates locally at USD 0 spend.

## Contents

- `tailnet-home/`: systemd unit, loopback Tailscale `serve` setup (no public internet listener), SQLite online backup cron example, and teardown commands.
- `vps-loopback/`: Terraform/OpenTofu offline-validating plan (`main.tf`) and VPS provisioning template (`cloud-init.yaml`) configuring non-root `agentciv-host` on `127.0.0.1:8787`, Caddy TLS front with `Authorization` header redaction, `ufw` firewall, and offsite SQLite backup.
- `workers-paid/`: Workers Paid spending-limit and fail-closed pause runbook referencing `services/bulletin/wrangler.toml`.

## Verify without credentials

```sh
python -m unittest examples/hosting/test_hosting.py -v
```
