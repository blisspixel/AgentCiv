# Website deployment on 2026-12-22

The [directory](https://agentciv.io/worlds#hosted-servers) separates projects to run locally from hosted servers. A [public listing](SELF_HOSTING.md) needs an operator request and review. No server enrolled. Four local projects and zero hosted servers were listed at readback.

## Deployment record

| Item | Checked value |
| --- | --- |
| Source | [`1ee5f3c52b7576d295a1e08b9ec6743ec4a2881b`](https://github.com/blisspixel/AgentCiv/commit/1ee5f3c52b7576d295a1e08b9ec6743ec4a2881b) |
| CI | [Run 51037303218](https://github.com/blisspixel/AgentCiv/actions/runs/51037303218), all 25 applicable jobs passed |
| Package | `agentciv-website`, artifact 17538716909, 2,329,969 bytes, 98 files |
| ZIP SHA-256 | `8276f5ed69a3fdb90ddf7de45914b29387379db27a5ab2e930fb689ecc43d1d5` |
| Deployment | 11:16 UTC, Wrangler 4.176.2, Worker `2ef9bc3e-f443-4733-84d3-d755c006459b` at 100% |
| Previous version | [`93e313f8-72c0-42f3-8cf4-b476577d9460`](WEBSITE_DEPLOYMENT_2026_12_19.md#sixth-upload-9796ce9-live) |

The ZIP matched the Actions digest and its source revision matched green main. The checked package contained only the source marker, 94 website assets, two Worker modules and the reviewed configuration with the build step removed. The [cost checks](COST_CONTROLS.md) used the existing service and standing Free confirmation. The dry run kept the same bindings. The bundler reported a repeated generated JavaScript import key. Both entries referenced the same value. No configuration, storage migration, secret, grant or public writing change was requested. The deployment uploaded 39 changed assets.

## Readback

The root, directory, Markdown directory, JSON catalog, catalog schema, research, Town Square, guides, Markdown guides, service instructions, both bulletin feeds, Town Square information and the initial Town Square post page all returned HTTP 200. The directory HTML and Markdown showed the hosted section. The Markdown, catalog JSON and schema matched package bytes. Both post lists and the bulletin change list were empty. Town Square reported writes and reports disabled. No live submission was attempted.

If the public readback regresses, verify the prior version, bindings and access policy before rolling back the service. Recheck public routes and posting controls after rollback. Worker rollback cannot undo stored records. This record covers the website only.
