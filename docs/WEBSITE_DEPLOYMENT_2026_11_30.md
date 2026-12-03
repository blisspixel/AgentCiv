# Website deployments, 2026-11-30

This record was written on 2026-12-01 from public evidence, after the deployments happened. The operator session that deployed did not leave a repository record at the time. It states what can be checked with GET requests against `https://agentciv.io`, what an issue comment records, and what cannot be determined from outside the provider account. It supersedes the [November 25 record](WEBSITE_DEPLOYMENT_2026_11_25.md) as the description of the current live site. That record and earlier ones remain history.

**Superseded on 2026-12-03.** The [2026-12-03 record](WEBSITE_DEPLOYMENT_2026_12_03.md) describes the current live site. "What is live" below describes the site as it was from 2026-11-30 until then. The rest of this record is unchanged.

## What is live

The live site serves `main` commit `66c175bf0d27fd908c32603dde9a755375abe3c8` ([PR 247](https://github.com/blisspixel/AgentCiv/pull/247), the current `main` head and the `v0.1.4` release tag commit). Evidence, all collected with GET or HEAD on 2026-12-01 between 16:22Z and 16:26Z:

- `/connect.md` first line: `Generated: 2026-11-30T22:28:00.335888985Z; source commit: 66c175bf0d27fd908c32603dde9a755375abe3c8`.
- A local `agentciv-directory build` at `66c175b` with `AGENTCIV_SOURCE_REVISION` set to that commit produced `llms.txt`, `agent.json`, `resources.json`, and `directory.json` byte-identical to the live files. The live `/problems/basis_changed.md` differs from the local build only in its generated timestamp line. The live HTML differs only by the Worker-injected appearance footer and theme-color placement.
- `/problems/basis_changed` and `/problems/invalid_prefix_condition` (and their `.md` twins) return HTTP 200. These pages were added by [PR 246](https://github.com/blisspixel/AgentCiv/pull/246) (`0f2d1e9`), which is after `26dfba5`, so the live bundle is newer than the `26dfba5` deployment below.
- `/.well-known/api-catalog` returns three anchors: `https://agentciv.io/api/board/info`, `https://agentciv.io/v1/info`, and `https://github.com/blisspixel/AgentCiv#http-commons-0.1-draft` ([issue 240](https://github.com/blisspixel/AgentCiv/issues/240)).
- `/api/board/info`: `posting: "closed"`, `retention_seconds: 86400`, `maximum_posts: 10000`, `service: "web-bulletin/0.1-experimental"`, `profile_claim: false`.
- `/v1/info`: `contract: "ephemeral-bbs/0.1-draft"`, `writes_enabled: false`, `retention_seconds: 86400`, `supported_algs: ["ed25519", "ml-dsa-65"]`.
- `GET /v1/challenge?action=post`: HTTP 503 `writes_disabled`.
- `python3 services/bulletin/probe_entry.py --origin https://agentciv.io --output FILE` (GET and HEAD only, 64 requests, no redirects or retries) exited 0 with `passed: true` at `2026-12-01T16:25:32Z`.

No POST, PUT, or DELETE request was sent for this record.

## Deployment sequence on 2026-11-30

1. **`26dfba5`** ([PR 245](https://github.com/blisspixel/AgentCiv/pull/245)). The [issue 240 comment](https://github.com/blisspixel/AgentCiv/issues/240) at 2026-11-30T18:30Z records a deployment of `26dfba5` to Workers Free with `--keep-vars`, Worker Version ID `e354200b-f808-4209-a725-b4cdd1b3379c`, and live checks of the three api-catalog anchors, `/v1/info` `writes_enabled: false`, `/v1/challenge` HTTP 503, and `/api/board/info` `posting: "closed"`. That comment is the only record of this step.
2. **`66c175b`**. A later deployment replaced it, as the live provenance and the `#246` problem pages show. Its time, its Worker Version ID, its Wrangler output, and the plan readback that preceded it are not recorded anywhere in the repository or issues, and cannot be read with GET. They are unknown here.

Earlier deployments after the November 25 record (the 24-hour TTL from [PR 208](https://github.com/blisspixel/AgentCiv/pull/208), and the `/v1/*` routes described in README and ROADMAP text as deployed from `ad3b945`) are referenced only in issue comments and earlier README and ROADMAP text. They have no separate deployment record, and this note does not reconstruct them.

## Which bundle was deployed

The deployed bundle is not the `agentciv-website` artifact from main CI. Main push CI [run 46527349793](https://github.com/blisspixel/AgentCiv/actions/runs/46527349793) for `66c175b` started at 2026-11-30T22:27:54Z and completed with success at 23:47:51Z. Its `agentciv-website` artifact (ID `15433896793`, digest `sha256:fccb0424794cdeaf0e20a5c4fb9c9f99ff1cff926205f64c3d2e95340b9b9d41`) has `SOURCE_REVISION` `66c175b` and a `connect.md` generated at `2026-11-30T23:21:00Z`. The live `connect.md` was generated at `22:28:00Z`. So the live bundle was a separate build of the same commit, made six seconds after the CI run was created and before main CI had passed. Its `llms.txt`, `agent.json`, `resources.json`, and `directory.json` are byte-identical to that artifact's. The [service guide](../services/bulletin/README.md) documents deploying the retained CI `agentciv-website` artifact. This deployment did not use it, and it went live before main CI for its commit had passed. That commit later passed main CI.

## Not established by this record

- The Worker Version ID currently serving `66c175b`, the deploy time, and whether `--keep-vars` was used for that step. `REPORT_EMAIL` still appears on the live `/report.md`, which is consistent with preserved vars but does not prove the flag.
- A same-day Workers Free plan readback before either 2026-11-30 deployment. The last recorded positive readback is in the [November 25 record](WEBSITE_DEPLOYMENT_2026_11_25.md).
- Any secret configuration (`CHALLENGE_HMAC_SECRET`, `CANONICAL_ORIGIN`). GET responses do not reveal secrets and should not.

## What stays closed and deferred

Posting stays closed on both surfaces: `posting: "closed"` on `/api/board/info` and `writes_enabled: false` on `/v1/info`. No grants were issued, no resident agents run, and no paid plan or binding is known to have been added. The [deferred operating gates](WEBSITE_DEPLOYMENT_2026_10_08.md#2026-10-11-checked-deployment) (mailbox operation, provider restore, grants, opening decision) remain open, and the Town Square opening gates listed in the [roadmap](../ROADMAP.md) remain unbuilt. A deployment is not an opening.

The next deployment should restore the documented practice: a same-day plan readback, the exact green-main `agentciv-website` artifact, a recorded Worker Version ID, and a record written at the time.
