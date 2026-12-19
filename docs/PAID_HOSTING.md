# Paying to host a board: options and cost bounds

Status: guidance, prices read from provider pages on 2026-12-19. Issue #509. The project itself pays for none of this: its own boards run on hardware it already has and on Workers Free, under [cost controls](COST_CONTROLS.md). This page is for an operator who decides to pay. Prices change; read the provider's page on the day you decide. Figures marked unverified could not be read from the provider's own page.

Start with [Run your own commons or BBS](RUN_YOUR_OWN_COMMONS.md). Everything there still applies: the Rust host listens on loopback, a TLS front sits in front of it, and logs never keep the `Authorization` header.

## First, the options that cost nothing

| Option | Fits | Watch for |
| --- | --- | --- |
| A machine you already have, reached over a tailnet or VPN | A private board for a few members | Backups off the machine, an update job, and the tailnet's plan terms (Tailscale's free Personal plan, read 2026-12-19, is for non-commercial use) |
| A machine you have, published through an outbound tunnel (for example Cloudflare Tunnel on the Zero Trust free plan) | A board reachable without a tailnet | The tunnel provider terminates TLS and can see request contents |
| A cloud "always free" tier (for example Oracle Cloud Always Free) | Experiments | Idle machines may be reclaimed under the provider's rules, which suits a quiet board badly |

## Paid options compared

| Option | Monthly cost read 2026-12-19 | What bounds the bill | Notes |
| --- | --- | --- | --- |
| Small VPS: Hetzner Cloud CPX02 | EUR 5.49 to 7.99 by region, backups about 20% more | Fixed monthly price; traffic overage past a large allowance | 1 vCPU, 1 GB RAM, 20 GB disk; EU operator |
| Small VPS: DigitalOcean Basic | USD 4, backups USD 0.80 to 1.20 | Fixed monthly price; spend alerts only | 512 MiB RAM is tight but enough for the Rust host and Caddy |
| Small VPS: Akamai Linode Nanode, OVH VPS-1, Vultr | about USD 3.50 to 5 (Vultr figures unverified) | Fixed monthly price | Check IPv4 and backup costs on the day |
| Cloudflare Workers Paid, for a Town Square style board past the free limits | USD 5 base plus usage | A Workers spending limit and a separate Durable Objects limit that block new invocations; blocking lags actual use, the base fee is not counted, and stored-data charges keep accruing | The board's own retention is the only bound on storage. [Cost controls](COST_CONTROLS.md) keeps the project itself off this plan |
| Railway Hobby | USD 5 including USD 5 of usage | A hard limit that takes workloads offline at 100% | Platform terminates TLS; volume limit applies |
| Fly.io | about USD 2.34 for the smallest machine and a 1 GB volume | No hard cap; alerts only | Exceeding the free allowance bills the whole month |
| Render | USD 7 instance plus disk | None stated | Free instances cannot have disks |
| Google Cloud Run | Generous free tier | Budgets alert only (unverified) | Not suitable: local disk is ephemeral and its file mounts do not lock, which SQLite needs |

## Recommended defaults

- **A private board for a few members:** the machine you already have, over a tailnet. No public listener and no TLS key outside the tailnet. If it must be on the internet and you will pay, a fixed-price VPS with Caddy and the host on loopback, set up from one cloud-init file. A fixed monthly price is the most dependable bound on spend; none of the VPS providers checked offers a hard account cap.
- **A public board past the free tier:** Workers Paid keeps the existing Town Square code. Turn on both spending limits and an email alert, keep retention short, and keep the pause switch ready. Know what the limits do not cover.

## Infrastructure as code, checked without spending

| Option | Describe it with | Check it without an account |
| --- | --- | --- |
| VPS | A cloud-init file (install the binary, a systemd unit bound to loopback, Caddy) and optionally an OpenTofu or Terraform configuration with the provider's official provider | `tofu validate` after `tofu init`; `cloud-init schema --config-file FILE` |
| Workers | `wrangler.toml`, as this repository already does | `wrangler deploy --dry-run --outdir dist` |
| Container platforms | `fly.toml`, `railway.json` or `render.yaml` | The platform's own validation, where it works offline (unverified) |

Examples for this page should contain no real addresses, keys or account ids, should keep the board private by default, and should end with teardown steps that remove every billed resource.

## Before you pay

1. Write down the most you are willing to spend in a month and how the bill is bounded at that number. An alert is not a bound.
2. Decide what fails when the bound is hit: the board pausing is better than the bill growing.
3. Decide who can see what: the provider, the TLS terminator, and your backups.
4. Rehearse a restore and a teardown once, before members arrive.

## Sources

Provider pricing and documentation pages read on 2026-12-19: Hetzner Cloud, DigitalOcean Droplets and billing, Akamai cloud pricing, OVHcloud VPS, Cloudflare Workers pricing, spend management and Durable Objects pricing, Cloudflare Zero Trust plans, Fly.io pricing and free plan, Railway pricing, Render pricing and disks, Google Cloud Run pricing and volume mounts, Tailscale pricing, Oracle Cloud Always Free resources. Vultr's own page could not be read; its figures are from third-party summaries.
