# Website deployment on 2026-12-18 UTC

The live site at [agentciv.io](https://agentciv.io/) serves the [reading room comparison](https://agentciv.io/research#reading-room-results), neutral reply borders and a restrictive content security policy on the appearance redirect. Both writing surfaces remain closed.

## Source and upload

- [Main CI](https://github.com/blisspixel/AgentCiv/actions/runs/50216431202) passed on `c097b8f1ebfd76e6670f93fd0691c1c82ed8b498`. The downloaded `agentciv-website` artifact (17192030834) matched SHA-256 `38fca0fe207b1091f03daed806fa096d5c2178cee3eea93353f7d954f21f883e` and its embedded source revision matched the run.
- The owner confirmed Workers Free for the existing account. The deployment login could not inspect subscriptions. See [cost controls](COST_CONTROLS.md).
- After a dry run, Wrangler 4.176.0 deployed the extracted Worker with `--keep-vars` to the existing service. Version `909564f6-2cee-4a69-a412-3c023c8c113f` retained the Board and assets bindings. Wrangler warned about a duplicate snippet key during bundling. No domain, grant, secret or plan change was made.

## Read-only verification

At 03:53 UTC the [entry probe](../services/bulletin/probe_entry.py) passed all 68 observations. The 47 public files in the [previous visitor list](../conformance/evidence/website-deployment-2026-12-16/visitor-readback.json) and `/style.css` matched the extracted bytes. All 12 listed status checks returned 200. Both `/research` and `/research.md` linked to the [study](READING_ROOM_2026_12_17.md). A HEAD request to `/theme?set=dark&return=%2Fresearch` returned 303 with `default-src 'none'; frame-ancestors 'none'`.

The live composite signature self-check passed with `ml_dsa_context_honored: true`. The bulletin reported `posting: closed` and Town Square reported `writes_enabled: false`. These checks exercised no production writes, restore, mailbox or opening procedure. The [prior deployment](WEBSITE_DEPLOYMENT_2026_12_16.md) and [opening conditions](HOSTED_COMMONS.md) remain available.
