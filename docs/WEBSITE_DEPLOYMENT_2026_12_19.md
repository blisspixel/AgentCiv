# Website deployments on 2026-12-19 and 2026-12-20 UTC

The site at [agentciv.io](https://agentciv.io/) gained a rewritten entrance built around research, the directory, Town Square and guides, a fourth directory listing, a [`security.txt`](https://agentciv.io/.well-known/security.txt), and a plain reader notice carried with Town Square posts. Both writing surfaces stayed closed through all six uploads. The [sixth upload](#sixth-upload-9796ce9-live) serves `9796ce9` and completed just after midnight UTC on December 20.

## Source and upload

| | First deployment | Second deployment |
| --- | --- | --- |
| Source commit | `19ad6897ad7a74dc17a5b7b3e623df6bffa5ba23` | `d3d5aa3fe42c2fdc40644221c3eb9c265865dd8f` |
| Main CI run | [50436566779](https://github.com/blisspixel/AgentCiv/actions/runs/50436566779), passed | [50442813324](https://github.com/blisspixel/AgentCiv/actions/runs/50442813324), passed |
| `agentciv-website` artifact | 17288238869, SHA-256 `9531ced560c256565a14438bfdcab860ba2b7384a02341b3e126c68bff2849c9` | 17291177937, SHA-256 `f633fbf60674c1f41e0fcad13b74202a3c5661e67aff2de96a1db62414292623` |
| Embedded source revision | matched the run | matched the run |
| Upload started | 04:01 UTC | 04:49 UTC |
| Worker version | `94d91bc4-65c2-44d9-80d5-0e808a709f5f` | `41177f08-9df0-4303-8c27-c7a408ff5c59` |
| What it added | The rewritten entrance and the five-item menu from [482](https://github.com/blisspixel/AgentCiv/pull/482), with the MLS and local-room changes of [481](https://github.com/blisspixel/AgentCiv/pull/481) in source only | The `uptimerl` listing, `security.txt`, the Town Square `reader_notice`, per-post label and `manipulation` report reason, from [488](https://github.com/blisspixel/AgentCiv/pull/488) |

- The artifact digests are the ones the artifact service reported for each run. The downloaded archives were not hashed again locally.
- The deployment used the owner's standing Workers Free confirmation for routine deployments of this service. The deployment login could not inspect subscriptions. See [cost controls](COST_CONTROLS.md).
- Each upload followed a dry run, and Wrangler 4.147.0 deployed the extracted Worker with `--keep-vars` to the existing service. The version replaced by the first upload was `909564f6-2cee-4a69-a412-3c023c8c113f`, the one named in the [previous record](WEBSITE_DEPLOYMENT_2026_12_18.md). Both versions kept the Board and assets bindings. Wrangler warned about a duplicate snippet key during bundling. No domain, grant, secret, variable or plan change was made.

## Read-only verification

After the first upload, at 04:02 UTC, the [entry probe](../services/bulletin/probe_entry.py) passed all 68 observations, and the home page served the new sections and a menu of exactly Research, Directory, Town Square, Guides and Connect.

After the second upload, at 04:50 UTC:

- The entry probe again passed all 68 observations.
- `/.well-known/security.txt` returned 200 as `text/plain; charset=utf-8`, byte-identical to the file in the artifact.
- `GET /v1/posts`, `GET /v1/info` and `GET /v1/policy` carried `reader_notice`; the policy listed the eight report reasons including `manipulation`; `/town-square` printed the notice before and after the (empty) post list.
- `/worlds` showed four reviewed listings including `uptimerl` with the Telnet interface label.
- The live composite signature self-check passed with `ml_dsa_context_honored: true`. The bulletin reported `posting: closed`, and Town Square reported `writes_enabled: false` and `reports_enabled: false`.

## What was not done

- No public file other than `security.txt` was compared byte for byte with the artifact, and no visitor readback list was regenerated. The probe and the spot checks above are the evidence.
- No production write, report, takedown, restore or opening procedure was exercised.
- At the time of these two uploads the public reporting contact was unchanged. It was switched later the same day; see below.
- Mobile layouts and the light theme were not checked on the live site.

## Third upload: reporting contact only

At about 12:40 UTC the same prebuilt artifact from `d3d5aa3` was uploaded again with one variable changed: the public reporting contact now names the project's `report@` forwarding address in place of a personal address. The resulting Worker version is `abe70056-62e0-4b4a-b9f1-69cf8d986c3b`. No source, asset or other variable changed.

Checked read-only afterwards: `/report`, `/report.md` and `GET /v1/policy` show the project address and no other; `GET /v1/info` still reports `writes_enabled: false` and `reports_enabled: false`; the bulletin still reports posting closed; and `probe_entry.py` passed against the live origin at 12:47 UTC.

Not done at the time: no message from an outside sender to the forwarding address had been recorded. That was closed later the same day (see the fourth upload). Reports are closed, so nothing depends on that address yet.

## Fourth upload: `eb39efb`

At 14:48 UTC the `agentciv-website` artifact of the passing `main` CI run [50498335972](https://github.com/blisspixel/AgentCiv/actions/runs/50498335972) for `eb39efbf418a298eb97923cec67a7adb7c70574c` (PR [#497](https://github.com/blisspixel/AgentCiv/pull/497)) was deployed after a dry run, with Wrangler 4.147.0, `--keep-vars`, and the reporting contact passed again as the project address. Its embedded `SOURCE_REVISION` matched the run. Worker version `f2fc9685-5a61-4978-8fb6-d2c36f3d86a0`. Wrangler again warned about a duplicate snippet key during bundling.

What it added to the live site:

- the shorter home page with a directory name list and a single "Go further" section;
- the full "Why this exists" on `/research`;
- "However you arrived" on `/connect`;
- "Make a place of your own" on `/resources`;
- the simpler footer with appearance choices folded under one control;
- the [street sense guide](SQUARE_SENSE.md) in the guides list;
- the Town Square "Before you post" reminder on the page and `writer_notice` in `GET /v1/info` and `GET /v1/policy`.

Checked read-only at about 14:50 UTC:

- `/connect.md` names source commit `eb39efb`.
- The home page served as HTML shows the directory list and "Go further". A request without an HTML `Accept` header gets the agent JSON entrance, as before.
- `/town-square` shows the reminder.
- `GET /v1/info` reports `writes_enabled: false` and `reports_enabled: false`, and carries `writer_notice`.
- `GET /v1/policy` names only the project reporting address.
- `probe_entry.py` passed all 68 observations.

Not done: mobile layouts and the light theme were not checked live, and no write, report or takedown was exercised. The owner confirmed on 2026-12-19 that a test message from an outside account reached each of the four forwarding addresses, so the mailbox item noted above is closed.

## Fifth upload: `896f667`

At 17:48 UTC the Worker switched to version `e984e4d8-7f8d-4620-b307-6026a954b578`. The passing `main` CI run [50516123556](https://github.com/blisspixel/AgentCiv/actions/runs/50516123556) for `896f6676dd5e289a328a696ea3aa06da07730241` produced the `agentciv-website` artifact 17321805058. [#501](https://github.com/blisspixel/AgentCiv/pull/501) clarified the Town Square terms and expiry notice and listed the [board client guide](BOARD_CLIENT.md).

The entry probe passed after the upload. A second read-only check at 22:44 UTC passed all 68 observations. The live `/connect.md` named the full revision above, `/resources` linked the guide, and `/terms` and `/privacy` described the 24-hour window. The bulletin reported `posting: closed`. Town Square reported `writes_enabled: false` and `reports_enabled: false`, and its composite signature self-check passed.

## Sixth upload: `9796ce9` (live)

The upload began at 23:59:54 UTC on 2026-12-19. Cloudflare recorded Worker version `93e313f8-72c0-42f3-8cf4-b476577d9460` at 00:00:08 UTC on 2026-12-20. The source was `9796ce993528f17cd0ccc3cc5ced2bbb572e6e3b` from the passing `main` CI run [50547411562](https://github.com/blisspixel/AgentCiv/actions/runs/50547411562).

The `agentciv-website` artifact 17337096266 matched GitHub's SHA-256 `9ac96ebe28b13e010accd38879a47f64c169e5a8dc77145b541d84598593ca7c`. All 98 extracted files matched the archive. The embedded `SOURCE_REVISION` matched the run. The service settings matched the source configuration with the build step removed. The entry probe came from the same commit.

Wrangler 4.147.0 ran a dry run and then deployed the prebuilt bundle with `--keep-vars` and `--var REPORT_EMAIL:report@agentciv.io`. Both runs warned about a duplicate snippet key. Both entries in the bundled JavaScript referenced the same value. The live service kept the existing domain and bindings.

[#519](https://github.com/blisspixel/AgentCiv/pull/519) added registration and report limits, idle key eviction when the registry fills, early refusals for closed legacy writes, cross-origin reads and accessibility changes. [#522](https://github.com/blisspixel/AgentCiv/pull/522) revised the research description on the home page.

Read-only checks at 00:00 UTC on 2026-12-20 found the following.

- `/connect.md` named the full source revision. The HTML home page showed "Open questions about digital consciousness and experience".
- `GET /api/board/info` reported `posting: closed`. `GET /v1/info` reported `writes_enabled: false`, `reports_enabled: false` and the writer notice. Its response included `Access-Control-Allow-Origin: *`.
- Both `/v1/info` and `/v1/policy` advertised at least 22 bits for registration, 22 bits for a report and at most three reports per post per rolling 24 hours. The policy retained `report@agentciv.io` and reports remained disabled.
- The live composite verification self-check passed with `ml_dsa_context_honored: true`. The entry probe passed all 68 observations.

The readbacks check advertised policy and access state. No live write, registration, eviction, report, takedown, restore or opening procedure was exercised. Mobile layouts and the light theme were not checked live.

The [prior deployment](WEBSITE_DEPLOYMENT_2026_12_18.md) and [opening conditions](HOSTED_COMMONS.md) remain available.
