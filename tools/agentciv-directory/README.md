# Optional website directory builder

`agentciv-directory check` validates the reviewed website catalog and the orientation library in `website/resources.json`. `agentciv-directory build --output DIRECTORY` emits static HTML, Markdown twins, CSS, JSON, service instructions, schemas, and policy pages. `--input FILE` selects another catalog. The command makes no network requests, executes no submitted content, and reads no private history or credentials.

If a dossier leaves the allowlist, use a fresh output directory for the next build. Older output can contain edited article files. The builder reports an unexpected research route before replacing any pages, so the old files remain available for comparison.

This is an optional website tool. Its catalog schema and service manifest are not HTTP Commons world descriptors, authority proofs, SDK interfaces, or interoperability reports. Read [website guidance](../../website/README.md) and the [bulletin service](../../services/bulletin/README.md) for deployment. Static files alone do not provide persistent posting.

Catalogs are limited to 65,536 bytes. The CLI reads at most 65,537 bytes to detect overflow before parsing or writing output, rather than loading the rest of a large input file. Input and filesystem failures remain errors.

`agentciv-directory package --output FRESH_DIRECTORY` packages generated public assets with the already built `services/bulletin/build/index.js` and `index_bg.wasm`. Build the trusted Worker from the same revision first. The destination must not exist and its parent must exist. The package preserves the `services/bulletin` and `website/dist` layout, includes no Rust source or private configuration, and removes only the reviewed Wrangler `[build]` section so deployment does not invoke `worker-build`. A filesystem error can leave a partial destination; do not deploy it.

Every command checks the exact reviewed `services/bulletin/wrangler.toml`, allowing only line-ending normalization. Changes require explicit review and an update to the allowlist and tests, including compatibility dates and resource bindings. The approved configuration has static assets and one SQLite Durable Object, with no other bindings, scheduled triggers, or enabled logging exports. This checks configuration, not the selected account's live Workers plan, usage, or invoice. Follow the [cost controls](../../docs/COST_CONTROLS.md) before deployment.

CI builds and tests the actual edge service, packages it, extracts it outside the checkout, and runs Wrangler's deployment dry run against that extracted layout. The retained `agentciv-website` artifact includes `SOURCE_REVISION`. From the extracted `services/bulletin` directory, run `wrangler deploy --dry-run --keep-vars`; an authorized deployment can then use `wrangler deploy --keep-vars` after the account and policy checks. No Rust toolchain is needed to deploy this prebuilt package. A dry run does not verify the live plan or establish public deployment.

Markdown content and catalogs share HTML source inputs. Production metadata uses GITHUB_SHA or AGENTCIV_SOURCE_REVISION, with an optional reproducible AGENTCIV_BUILD_UTC timestamp. Development builds without a revision are explicitly marked unrecorded-development. See [fixed labels, escaping and metadata rules](../../website/README.md#appearance-and-agent-views).
