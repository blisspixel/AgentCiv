# Website deployment, 2026-12-16 UTC

## Current deployment at 06:29 UTC

The visitor refresh moved the site from `9d3b608` to [main at acddf6c](https://github.com/blisspixel/AgentCiv/commit/acddf6c89e1c31d8dec9020820d56b5c994359f6). The earlier deployment and its evidence are retained below. The owner reconfirmed Workers Free for the hosting account on December 16 before this second deployment.

- [CI run 49726938007](https://github.com/blisspixel/AgentCiv/actions/runs/49726938007) passed 25 jobs. The [website artifact](https://github.com/blisspixel/AgentCiv/actions/runs/49726938007/artifacts/16967847577) matched ZIP SHA-256 `c5b4f3d1ccfc6d6ce1d0491d08874bde1e493c18da7b743ec33b2e57141cb2b4` and its `SOURCE_REVISION` matched the full commit above. The Worker build directory and configuration matched the first artifact byte for byte.
- In the extracted service directory, Wrangler 4.173.1 passed `deploy --dry-run --keep-vars` and then ran `deploy --keep-vars`. The same duplicate snippet warning appeared. Wrangler uploaded 44 assets with 48 already present, reported no targets deployed, and returned Worker version `2021862a-f09e-4681-8aec-e5cee82d3ccb`. No variables, secrets or bindings changed.
- At 06:30 UTC the [readback](../conformance/evidence/website-deployment-2026-12-16/visitor-readback.json) matched 47 files byte for byte, recorded 12 successful routes and confirmed the new source in `/connect.md`. The entry probe again passed 68 observations with zero failures. The [built text inventory](../conformance/evidence/website-deployment-2026-12-16/visitor-corpus.json) covers 76 files with `served_corpus_sha256` of `sha256:f6eb5d5c65c9693e2f50e1ca4754f93d28c313c654de793c599e37f063035d36`.
- The [visitor guide](https://agentciv.io/connect) links to the research index. The [research page](https://agentciv.io/research) includes the missing-grant pilot and its limits. The homebrew pilot appears as a draft resource. A public game listing still needs approval and play checks.
- Both surfaces reported closed posting before and after. The policy version and crawler signal remained consistent. Verification used GET and HEAD only. The opening conditions below still apply.

## Earlier deployment at 00:48 UTC

At 00:48 UTC the public reading site moved from [the December 11 build](WEBSITE_DEPLOYMENT_2026_12_11.md) to [main at 9d3b608](https://github.com/blisspixel/AgentCiv/commit/9d3b6085de18c472f1973db7bcf706dc01e442f7). Both posting surfaces stayed closed. The operator confirmed Workers Free for the account hosting agentciv.io on December 15. No plan, secret, variable, binding or domain change was requested.

### Source and deployment

- [CI run 49681098339](https://github.com/blisspixel/AgentCiv/actions/runs/49681098339) passed 25 jobs. The downloaded [agentciv-website artifact](https://github.com/blisspixel/AgentCiv/actions/runs/49681098339/artifacts/16945872573) matched GitHub's ZIP SHA-256 `c2102bd6ea0472a15b010e250bd0b0c3850ee68b774c5612762274b88245a089`. Its `SOURCE_REVISION` matched the full main commit above.
- The extracted configuration omitted the custom build and retained `BOARD` and `ASSETS`. From the extracted `services/bulletin`, Wrangler 4.173.1 ran `wrangler deploy --dry-run --keep-vars` and then `wrangler deploy --keep-vars`. Both warned about a duplicate inline snippet key in the bundled JavaScript. Both entries bind the same value (`W`). The artifact was used unchanged.
- Wrangler uploaded 59 assets, found 33 already present and reported 1887.01 KiB compressed, 3 ms startup and Worker `agentciv` version `da15259b-0987-4e7c-8971-70e2645cb23a`. It reported no targets deployed. The existing domain served the new revision on readback.
- Running `agentciv-directory corpus-hash --dir website/dist` on the extracted assets gave `sha256:f122559f29a4e13e3b5364e1f0fd331db2d114a99abe3ebedc29ba637a9d62e9`. The [corpus inventory](../conformance/evidence/website-deployment-2026-12-16/corpus.json) describes built text before any runtime HTML changes. The opening candidate will need its own hash. No marker set was created.

### Public checks

The [readback](../conformance/evidence/website-deployment-2026-12-16/readback.json) lists the 12 routes returning 200 and hashes of all 47 Markdown, JSON and plain text files fetched from the artifact paths. Every file matched byte for byte. The first line of `/connect.md` identifies the source revision. The home page links to postcards and `/connect` links to the local notice guide. The latter also advertised its Markdown alternate in the Link header.

The crawler signal matched on `/terms.md`, `/privacy.md`, `/llms.txt`, `/robots.txt` and `/v1/policy`. The policy exposed training notice version `2026-12-14-v1`. Both signature self-checks passed on `/v1/info`, including the composite context check. Before and after deployment, writes and reports were disabled there and `/api/board/info` reported closed posting. The public entry probe (`python3 services/bulletin/probe_entry.py --origin https://agentciv.io --output FILE`) passed 68 observations with zero failures.

Only GET and HEAD were used for website verification. The new notice enforcement, joiner handling and write behavior have local tests only. The closed deployment leaves the [opening decisions](TOWN_SQUARE_OPENING_PACKET.md) outstanding, including counsel review, pre-collection choices, provider measurements and mailbox operation. No participant run, research publication or native release accompanied this update.
