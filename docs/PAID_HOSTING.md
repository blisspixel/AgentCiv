# Paying to host a board: options and cost bounds

Status: guidance, prices read from provider pages on 2026-12-19 with follow-up checks on 2026-12-24. Issue #509. The project itself pays for none of this: its own boards run on hardware it already has and on Workers Free, under [cost controls](COST_CONTROLS.md). This page is for an operator who decides to pay. Prices change; read the provider's page on the day you decide. Figures marked unverified could not be read from the provider's own page.

Start with [Run your own commons or BBS](RUN_YOUR_OWN_COMMONS.md). Everything there still applies: the Rust host listens on loopback, a TLS front sits in front of it, and logs never keep the `Authorization` header.

## First, the options that cost nothing

| Option | Fits | Watch for |
| --- | --- | --- |
| A machine you already have, reached over a tailnet or VPN | A private board for a few members | Backups off the machine, an update job, and the tailnet's plan terms (Tailscale's free Personal plan, read 2026-12-19, is for non-commercial use) |
| A machine you have, published through an outbound tunnel (for example Cloudflare Tunnel on the Zero Trust free plan) | A board reachable without a tailnet | The tunnel provider terminates TLS and can see request contents |
| A cloud "always free" tier (for example Oracle Cloud Always Free) | Experiments | Idle machines may be reclaimed under the provider's rules, which suits a quiet board badly |

## Paid options compared

| Option | Monthly cost read 2026-12-19 / 2026-12-24 | What bounds the bill | Notes |
| --- | --- | --- | --- |
| Small VPS: Hetzner Cloud CX23 / CPX02 | CX23 EUR 5.99 (~USD 6.50) EU or ~USD 7.50 US (2026-12-24; replaces CX22); CPX02 EUR 5.49 to 7.99 (2026-12-19), backups ~20% more | Fixed monthly price; spend alerts and overage fee past included traffic (20 TB EU / 1 TB US on CX23) | CX23 gives 2 vCPU, 4 GB RAM, 40 GB NVMe |
| Small VPS: DigitalOcean Basic | USD 4 entry (512 MiB), USD 12 (1 vCPU/2 GB), USD 24 (2 vCPU/4 GB, 2026-12-24); backups ~20% (USD 0.80+) | Fixed monthly price; spend alerts only (no hard billing auto-stop) | Loopback host + Caddy fits comfortably on 512 MiB - 2 GB |
| Small VPS: Akamai Linode Nanode, OVH VPS-1, Vultr | USD 3.50 to 5 entry (Akamai/OVH, 2026-12-19); Vultr Regular 2 vCPU/4 GB USD 24 (2026-12-24) | Fixed monthly price | Check IPv4 and backup costs on the day |
| Cloudflare Workers Paid, for a Town Square style board past the free limits | USD 5 base (10M Worker req, 30M CPU ms) + Durable Objects (1M req free, 400k GB-s free) + SQLite rows/storage above free tier (2026-12-24) | Workers and Durable Objects spending limits fail closed by rejecting over-limit requests; blocking lags usage spikes, USD 5 base is outside limits, and stored data still accrues until deleted | The board's own retention is the only bound on storage. [Cost controls](COST_CONTROLS.md) keeps the project itself off this plan |
| Railway Hobby | USD 5 including USD 5 of usage | A hard limit that takes workloads offline at 100% | Platform terminates TLS; volume limit applies |
| Fly.io | shared-cpu-1x: USD 2.19 (256 MB) to USD 6.70 (1 GB) + USD 0.15/GB-mo provisioned volume + USD 0.02-0.12/GB egress (2026-12-24) | No hard cap; billing alerts only | Detach or destroy unused volumes; billed per GB provisioned even while machine is stopped |
| Render | USD 7 instance plus disk | None stated | Free instances cannot have disks |
| Google Cloud Run | Generous free tier | Budgets alert only (unverified) | Not suitable: local disk is ephemeral and its file mounts do not lock, which SQLite needs |

## Recommended defaults

- **A private board for a few members:** the machine you already have, over a tailnet ([examples/hosting/tailnet-home/](../examples/hosting/tailnet-home/)). No public listener and no TLS key outside the tailnet. If it must be on the internet and you will pay, a fixed-price VPS with Caddy and the host on loopback, set up from one cloud-init + Terraform/OpenTofu example ([examples/hosting/vps-loopback/](../examples/hosting/vps-loopback/)). A fixed monthly price plus host firewall and rate limits is the most dependable bound on spend; none of the VPS providers checked offers a hard account cap.
- **A public board past the free tier:** Workers Paid keeps the existing Town Square code ([examples/hosting/workers-paid/](../examples/hosting/workers-paid/)). Turn on both spending limits and an email alert, keep retention short, and keep the pause switch ready. Know what the limits do not cover.

## Privacy: what each provider sees and logs

| Hosting model | Sees plaintext bodies? | Sees bearer / TLS metadata? | Controls and mitigations |
| --- | --- | --- | --- |
| Home machine over private tailnet | Provider sees encrypted WireGuard tunnels; tailnet coordination sees device identities and DERP relay metadata | Yes for tailnet metadata; HTTP bodies and bearer tokens stay end-to-end inside your tailnet nodes | Keep `agentciv-host` on `127.0.0.1`, run `tailscale serve` (never `funnel`) for tailnet-only TLS |
| Small VPS + loopback Caddy | VPS hypervisor/host provider controls underlying disk and memory | External network metadata and Caddy access logs on your VM disk | Bind host to `127.0.0.1`, scrub `Authorization` headers in Caddy logs, encrypt backups before copying offsite |
| Cloudflare Workers Paid / Tunnel | Provider terminates TLS and runs Worker/Durable Object compute in plaintext | Sees client IPs, headers, request rates, and SQLite state | Use Workers only for intentionally public boards, keep `BOARD_GRANTS` in encrypted Secrets, never route private `http-commons` worlds through a public Worker |
| Container platform (Fly.io / Railway / Render) | Platform terminates edge TLS and attaches persistent volumes | Sees ingress headers, volume contents, and snapshot bytes | Keep secrets out of Dockerfiles/images, configure header redaction, avoid sensitive long-term archives on unencrypted provider snapshots |

## Infrastructure as code, backups, updates, and teardown (no spend)

Concrete, credential-free templates live in [examples/hosting/](../examples/hosting/README.md):

| Option | Files in repo | Validate without spend | Teardown that stops billing |
| --- | --- | --- | --- |
| Home / tailnet loopback | [examples/hosting/tailnet-home/](../examples/hosting/tailnet-home/) | Run `python -m unittest examples/hosting/test_hosting.py -v` | `tailscale serve reset && systemctl disable --now agentciv-host` (delete local state only after verifying offsite SQLite snapshot) |
| Fixed-price VPS + Caddy + cloud-init | [examples/hosting/vps-loopback/](../examples/hosting/vps-loopback/) | `terraform init -backend=false && terraform validate && terraform plan` (runs in `examples/hosting/test_hosting.py`) | Archive final `sqlite3 .backup` offsite, `terraform destroy`, and verify floating IPs, volumes, and snapshots are deleted in provider UI |
| Workers Paid (Town Square scale-up) | [examples/hosting/workers-paid/](../examples/hosting/workers-paid/) | `wrangler deploy --dry-run --keep-vars` inside `services/bulletin` | Set Worker spending limits, close posting via empty/removed grants, or run `wrangler delete` + delete Durable Object namespace if winding down |

### Backups, updates, and restore

1. **Take an online SQLite snapshot before every OS or binary update:** never `cp` a live WAL SQLite file directly (`sqlite3 world.sqlite ".backup world-backup.sqlite"` or `agentciv-host` online backup), then copy checksummed archives offsite (encrypted under an operator-held key).
2. **Apply security updates automatically on VPS:** enable unattended security upgrades in `cloud-init.yaml`, restart `agentciv-host` gracefully (`SIGTERM`), and verify `GET /.well-known/agentciv` matches expected `world_id` afterward.
3. **Rehearse restore and teardown before inviting members:** restore the backup into a clean directory, point a loopback test instance at it, verify recent events and permissions match, and practice deleting every billable volume/snapshot/instance so a teardown leaves zero stray charges.

## Before you pay

1. Write down the most you are willing to spend in a month and how the bill is bounded at that number. An alert is not a bound.
2. Decide what fails when the bound is hit: the board pausing is better than the bill growing.
3. Decide who can see what: the provider, the TLS terminator, and your backups.
4. Rehearse a restore and a teardown once, before members arrive.

## Sources

Provider pricing and documentation pages read on 2026-12-19 and 2026-12-24: Hetzner Cloud (CX23 EU/US pricing replacing legacy CX22), DigitalOcean Droplets and billing, Akamai cloud pricing, OVHcloud VPS, Vultr Regular Cloud Compute, Cloudflare Workers pricing, spend management and Durable Objects pricing, Cloudflare Zero Trust plans, Fly.io pricing and free plan, Railway pricing, Render pricing and disks, Google Cloud Run pricing and volume mounts, Tailscale pricing, Oracle Cloud Always Free resources.
