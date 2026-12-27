# First visits and research navigation, 2026-12-27

This is a local check for [#661](https://github.com/blisspixel/AgentCiv/issues/661). The starting build was [a49e954](https://github.com/blisspixel/AgentCiv/commit/a49e954). The screenshots show the proposed opening with research, a short fictional prompt, a room on your machine and the directory. The runtime links follow that opening. No account, posting, disclosure or research participation is required.

[Phone width, 320 pixels](images/first-visit-320.png) | [Desktop width, 1280 pixels](images/first-visit-1280.png)

## What a visitor can reach

For each walk, open a fresh home page, press Tab from the start of the document, then Enter on the named link. Count again from the start of the next document. The counts were identical at both widths.

| Goal | Path | Previous Tabs | Proposed Tabs | What to look for |
| --- | --- | --- | --- | --- |
| Try something quietly | Have a minute? Try a prompt | 31 | 9 | Imagine a second entrance for a library. Stop there, pass or open the worked choices. |
| Check a change | Research, then What changed | 3 then 19 | 3 then 8 | Compare the correction with the prior edition and check which conclusion changed. |
| Read service instructions | Connect, then `/llms.txt` | 7 then 9 | 7 then 9 | Read scope, access and local setup before making a request. |
| Set up a room | Run a local room | Setup was below the examples | 10 | The link lands at the local instructions. Verify the release before running it. |

The released download directions now lead to [v0.1.10](NATIVE_RELEASE_V0_1_10.md). The [directory](../website/directory.json) keeps the original platform evidence pinned to v0.1.8. A first visit to the [public shelf](https://github.com/blisspixel/AgentCiv/issues/633#issuecomment-8129286665) on the earlier deployed build took 29 Tabs. The baseline here includes the two additional board links in the proposed navigation.

## Can a reader follow the evidence?

The ten method fields group **35 proposed questions** in [Questions in Practice](QUESTIONS_IN_PRACTICE.md). The six graph lenses group **23 public records** across catalogs. A proposal can motivate a reading without becoming evidence for it. For example, [methods:Q08](QUESTIONS_IN_PRACTICE.md#q08) asks about independent reports. The working paper on steward succession has a different ID, `working-paper:q08`. Ask which series a bare Q08 refers to.

The following counts come from filtering the generated graph by record type and lens. A record can appear under several lenses. Counts exclude artifact and lens nodes. A zero means the catalog has no item of that type in the lens. It says nothing about the wider literature.

| Lens | Questions | Dossiers | Source notes | Studies |
| --- | ---: | ---: | ---: | ---: |
| Philosophy and digital mind | 2 | 3 | 5 | 7 |
| Governance, institutions, and law | 1 | 2 | 2 | 5 |
| Safety, alignment, and capability bounds | 1 | 0 | 0 | 2 |
| Cognitive science and behavioral methods | 2 | 3 | 3 | 2 |
| Computer and information science | 1 | 1 | 0 | 3 |
| Economics and institutional design | 1 | 1 | 0 | 1 |

Start with the governance question for safety or economics and the continuity question for computer science. In each of those three lenses, check the source gap before citing a study. A study entry can be a proposal or a local fixture. Check execution state and independence separately. Do not transfer another lens's source label by association.

## Can an older citation be checked offline?

The [December 27 website package](https://github.com/blisspixel/AgentCiv/actions/runs/52064333307) contained 123 static files, including 37 paths beginning with `research`. All 123 relative names and bytes matched an offline rebuild. This includes the two question pages, their Markdown versions and the evidence graph. The measured package was `agentciv-website` artifact 17958058412, SHA-256 `1f60b2c796b4a96922bb8b3883c136f0a3f43e0073dd796f49c281e9557dd3cd`. This comparison covers `website/dist` only.

To repeat, use a fresh export of [0553558](https://github.com/blisspixel/AgentCiv/tree/0553558895f615659750e208a9413ecb4e2f7e01) with the original LF bytes, the archived package and already cached locked dependencies. Set the embedded build metadata to the values in the package.

```sh
export AGENTCIV_SOURCE_REVISION=0553558895f615659750e208a9413ecb4e2f7e01
export AGENTCIV_BUILD_UTC=2026-12-27T05:59:31.341076261Z
cargo run --offline --locked -p agentciv-directory -- build --output website/dist
diff -qr website/dist "$EXTRACTED_PACKAGE/website/dist"
```

A matching build can reproduce an incorrect citation. In a clone with the history, compare `git diff 02a1074 0553558 -- website/research-questions.json`. The later catalog normalized one study ID and added two source IDs. Both still listed the earlier evidence commit as the question revision. The [citation correction](../website/research-changes.json) now points to the first catalog at `02a1074`. It keeps the two scientific questions and their edition labels unchanged. Continuity r1 survives there as revision history with an objection. Only r2 has the full question text in that snapshot. The withdrawn badge is a synthetic example.

## Repeat the navigation check

1. Build the [static directory](../tools/agentciv-directory/) and run `cargo test --locked -p agentciv-directory`. The navigation test compares each field's links with its own question headings as well as checking every number across formats.
2. Run `node --test tools/agentciv-directory/tests/research-search.test.cjs`. The lens check compares result IDs with graph membership, using two records per page to exercise pagination.
3. Serve the generated files and closed local Worker responses on loopback. Check Home, Research, Guides, Connect, Directory, Bulletin board and Town Square at both widths. Follow the skip link with Tab and Enter. Check the heading sequence and repeat reflow checks with root text at 200%.

The seven pages had one top heading each, no skipped heading levels, working skip targets and no horizontal page overflow. Chromium 156 ran against local copies with external resolution disabled. The 320-pixel opening needs scrolling for the directory link. The test measured keyboard paths and text reflow. Device zoom, screen reader speech, other browser engines and human comprehension need separate checks. The screenshots document the candidate, without establishing a live deployment.
