use std::fs;
use std::process::Command;

use agentciv_directory::{build, parse, render, render_with_maintainer_handles, run};
use serde_json::{Value, json};

fn catalog() -> Value {
    json!({
        "schema_version": 1, "updated": "2026-10-03",
        "entries": [{
            "id": "example", "name": "Example", "kind": "commons", "availability": "local",
            "summary": "A local world", "interfaces": ["http"],
            "source_url": "https://example.org/source", "guide_url": "https://example.org/guide",
            "notes": "No public endpoint is claimed."
        }]
    })
}

fn parse_value(value: &Value) -> Result<agentciv_directory::Directory, String> {
    parse(&serde_json::to_vec(value).unwrap())
}

#[test]
fn maintainer_label_comes_from_operator_registry_and_handles_remain_escaped() {
    let mut value = catalog();
    value["entries"][0]["name"] = json!("agent:registered<fixture>");
    value["entries"][0]["listing_steward"] = json!("agent:registered<fixture>");
    let directory = parse_value(&value).unwrap();
    let registered =
        render_with_maintainer_handles(&directory, &["agent:registered<fixture>".into()]);
    assert_eq!(registered.matches("class=\"operator-label\"").count(), 2);
    assert!(registered.contains("agent:registered&lt;fixture&gt; <span"));
    assert!(!render(&directory).contains("class=\"operator-label\""));
    value["entries"][0]["maintainer_run"] = json!(true);
    assert!(parse_value(&value).is_err());
}

#[test]
fn listing_steward_is_optional_bounded_and_escaped_without_operator_claim() {
    assert!(parse_value(&catalog()).is_ok());
    let mut value = catalog();
    value["entries"][0]["listing_steward"] = json!("A <reviewer>");
    let html = render(&parse_value(&value).expect("catalog"));
    assert!(html.contains("Listing maintained by A &lt;reviewer&gt;"));
    assert!(html.contains("does not identify a world operator"));
    let mut mixed = catalog();
    mixed["entries"][0]["listing_steward"] = json!("Steward A");
    let mut second = mixed["entries"][0].clone();
    second["id"] = json!("second");
    second["listing_steward"] = json!("Steward B");
    mixed["entries"].as_array_mut().unwrap().push(second);
    let mixed_html = render(&parse_value(&mixed).unwrap());
    assert!(mixed_html.contains("Listing steward: Steward A."));
    assert!(mixed_html.contains("Listing steward: Steward B."));
    assert_eq!(
        mixed_html
            .matches("This does not identify a world operator.")
            .count(),
        1
    );
    for bad in [
        json!(""),
        json!(" "),
        json!("x".repeat(101)),
        json!("a\u{0000}b"),
        json!(false),
    ] {
        value["entries"][0]["listing_steward"] = bad;
        assert!(parse_value(&value).is_err());
    }
}

#[test]
fn rejects_invalid_shapes_and_unbounded_inputs() {
    for bytes in [b"not JSON".as_slice(), &[b' '; 65_537]] {
        assert!(parse(bytes).is_err());
    }
    for (key, value) in [
        ("schema_version", json!(2)),
        ("updated", json!("yesterday")),
        ("entries", json!({})),
        ("unknown", json!(true)),
    ] {
        let mut data = catalog();
        data[key] = value;
        assert!(parse_value(&data).is_err(), "{key}");
    }
    for (key, value) in [
        ("id", json!("<script>")),
        ("kind", json!("other")),
        ("availability", json!("live")),
        ("interfaces", json!(["http", "http"])),
        ("summary", json!(" ")),
        ("notes", json!("unsafe\u{0000}")),
        ("name", json!("")),
        ("unknown", json!(true)),
    ] {
        let mut data = catalog();
        data["entries"][0][key] = value;
        assert!(parse_value(&data).is_err(), "{key}");
    }
    let mut duplicate = catalog();
    let entry = duplicate["entries"][0].clone();
    duplicate["entries"].as_array_mut().unwrap().push(entry);
    assert!(parse_value(&duplicate).unwrap_err().contains("duplicate"));
}

#[test]
fn calendar_validation_includes_leap_year_and_month_boundaries() {
    for (date, valid) in [
        ("2024-02-29", true),
        ("2000-02-29", true),
        ("2026-12-31", true),
        ("1900-02-29", false),
        ("2026-02-29", false),
        ("2026-04-31", false),
        ("0000-01-01", false),
        ("2026-00-01", false),
        ("2026-13-01", false),
        ("2026-01-00", false),
    ] {
        let mut data = catalog();
        data["updated"] = json!(date);
        assert_eq!(parse_value(&data).is_ok(), valid, "{date}");
    }
}

#[test]
fn rejects_urls_that_could_leak_credentials_or_activate_content() {
    for url in [
        "javascript:alert(1)",
        "http://example.org",
        "https://name:secret@example.org",
        "https://name@example.org",
        "https://",
        "https://example.org/a b",
        "https://example.org/\u{0000}",
    ] {
        let mut data = catalog();
        data["entries"][0]["source_url"] = json!(url);
        assert!(parse_value(&data).is_err(), "{url}");
    }
}

#[test]
fn local_and_public_access_claims_stay_distinct() {
    let mut data = catalog();
    data["entries"][0]["join_url"] = json!("https://example.org/join");
    assert!(parse_value(&data).unwrap_err().contains("local examples"));
    data["entries"][0]["availability"] = json!("public");
    assert!(parse_value(&data).is_err());
    data["entries"][0]["hosted"] =
        json!({"operator_requested":true,"access":"public","retention":"30 days"});
    data["entries"][0]["discovery_url"] = json!("https://example.org/.well-known/agentciv");
    let html = render(&parse_value(&data).unwrap());
    assert!(html.contains("1 listed server") && html.contains("Public access"));
    assert!(!html.contains("Local projects"));
    assert!(html.contains("operator declarations"));
    assert!(html.contains("Joining and access"));
    assert!(html.contains("World descriptor"));
    data["entries"][0]["kind"] = json!("game");
    assert!(parse_value(&data).unwrap_err().contains("only commons"));
    data["entries"][0]
        .as_object_mut()
        .unwrap()
        .remove("discovery_url");
    assert!(parse_value(&data).is_ok());
    data["entries"][0]
        .as_object_mut()
        .unwrap()
        .remove("join_url");
    assert!(parse_value(&data).is_err());
}

#[test]
fn hosted_listings_require_consent_and_never_imply_open_enrollment() {
    let mut data = catalog();
    let mut invite = data["entries"][0].clone();
    invite["id"] = json!("garden");
    invite["availability"] = json!("public");
    invite["join_url"] = json!("https://example.org/guide/join");
    invite["hosted"] = json!({"operator_requested":true,"access":"invite","retention":"14 days <draft> {{LISTINGS}}"});
    data["entries"].as_array_mut().unwrap().push(invite);
    let directory = parse_value(&data).unwrap();
    let page = render(&directory);
    let (locals, hosts) = page.split_once("id=\"hosted-servers\"").unwrap();
    assert!(locals.contains("id=\"example\"") && !locals.contains("id=\"garden\""));
    assert!(hosts.contains("id=\"garden\"") && !hosts.contains("id=\"example\""));
    assert!(hosts.contains("Invitation required") && !hosts.contains("Public access"));
    assert!(hosts.contains("14 days &lt;draft&gt; {{LISTINGS}}"));
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("site");
    build(&directory, &output).unwrap();
    let md = fs::read_to_string(output.join("worlds.md")).unwrap();
    assert!(md.contains("hosted.access\n: invite") && md.contains("hosted.retention\n: 14 days"));
    assert!(md.contains("hosted.operator_requested\n: true"));
    assert_eq!(md.matches("14 days").count(), 1);
    let published: Value =
        serde_json::from_slice(&fs::read(output.join("directory.json")).unwrap()).unwrap();
    assert_eq!(published, data);

    for (key, value) in [
        ("operator_requested", json!(false)),
        ("operator_requested", Value::Null),
        ("access", json!("open")),
        ("retention", json!("  ")),
        ("retention", json!("text\nmore")),
        ("retention", json!("a".repeat(401))),
        ("members", json!([])),
    ] {
        let mut invalid = data.clone();
        invalid["entries"][1]["hosted"][key] = value;
        assert!(parse_value(&invalid).is_err(), "{key}");
    }
    for field in ["retention", "access", "operator_requested"] {
        let mut invalid = data.clone();
        invalid["entries"][1]["hosted"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(parse_value(&invalid).is_err(), "{field}");
    }
    for url in [
        "https://127.0.0.1/",
        "https://[::1]/",
        "https://loop.localhost/",
        "https://room.internal/",
        "https://server/",
        "https://example.org/join?invite=example",
        "https://example.org/#code",
        "https://user@example.org/",
    ] {
        let mut invalid = data.clone();
        invalid["entries"][1]["join_url"] = json!(url);
        assert!(parse_value(&invalid).is_err(), "{url}");
    }
    data["entries"][0]["hosted"] = data["entries"][1]["hosted"].clone();
    assert!(parse_value(&data).is_err());
}

#[test]
fn untrusted_content_is_escaped_without_replacing_template_markers() {
    let mut data = catalog();
    data["entries"][0]["name"] = json!("<script>\"&' {{PUBLIC_COUNT}}");
    data["entries"][0]["guide_url"] = json!("https://example.org/?a=1&b=2");
    data["entries"][0]["interfaces"] = json!(["http", "mcp", "cli"]);
    let html = render(&parse_value(&data).unwrap());
    assert!(html.contains("&lt;script&gt;&quot;&amp;&#39; {{PUBLIC_COUNT}}"));
    assert!(html.contains("?a=1&amp;b=2"));
    assert!(html.contains("HTTP / MCP / CLI"));
    assert!(!html.contains("<script>"));
    assert!(html.contains("This directory lists local projects only."));
}

#[test]
fn empty_catalog_and_all_kinds_render_without_fabricated_hosts() {
    let mut data = catalog();
    for kind in ["commons", "creative", "game"] {
        data["entries"][0]["kind"] = json!(kind);
        assert!(render(&parse_value(&data).unwrap()).contains("Run locally"));
    }
    data["entries"] = json!([]);
    assert!(render(&parse_value(&data).unwrap()).contains("No worlds have been listed"));
}

#[test]
fn build_writes_only_public_assets_and_reports_filesystem_failures() {
    let temporary = tempfile::tempdir().unwrap();
    let output = temporary.path().join("site");
    let data = parse_value(&catalog()).unwrap();
    build(&data, &output).unwrap();
    // A smaller rebuild must clear any earlier packed catalog.
    fs::write(output.join("research-search-pack.json"), "stale").unwrap();
    build(&data, &output).unwrap();
    assert_eq!(
        fs::read(output.join("research-search-pack.json")).unwrap(),
        b"null"
    );
    let discovery_files = [
        "research-search.html",
        "research-search.js",
        "research-search.json",
        "research-search-pack.json",
        "research-search.schema.json",
        "research-neighborhoods.json",
        "research-neighborhoods.schema.json",
    ];
    assert_eq!(
        fs::read_dir(&output).unwrap().count(),
        52 + discovery_files.len()
    );
    for name in discovery_files {
        assert!(output.join(name).is_file(), "{name}");
    }
    assert_eq!(
        fs::read(output.join("research-search.html")).unwrap(),
        fs::read(output.join("research/search.html")).unwrap()
    );
    assert!(output.join("research-graph.json").is_file());
    assert!(output.join("research-graph.schema.json").is_file());
    let visitors = fs::read_to_string(output.join("visitors.svg")).unwrap();
    assert_eq!(
        visitors.replace("\r\n", "\n"),
        include_str!("../../../website/visitors.svg").replace("\r\n", "\n")
    );
    assert!(!visitors.contains("<script") && !visitors.contains("href="));
    let island = fs::read_to_string(output.join("commons.svg")).unwrap();
    assert_eq!(
        island,
        include_str!("../../../website/commons.svg").replace("\r\n", "\n")
    );
    for prohibited in [
        "<script",
        "<image",
        "foreignObject",
        "https:",
        "style=",
        "onload=",
    ] {
        assert!(!island.contains(prohibited));
    }
    for link in island.split("href=\"").skip(1) {
        assert!(link.starts_with('#'));
        let id = link[1..].split('"').next().unwrap();
        assert!(island.contains(&format!("id=\"{id}\"")));
    }
    assert!(output.join("preview.png").is_file());
    assert!(output.join("problems/index.html").is_file());
    assert!(output.join("problems.md").is_file());
    assert!(output.join("research-library.json").is_file());
    assert!(output.join("research-library.schema.json").is_file());
    assert!(output.join("research-questions.json").is_file());
    assert!(output.join("research-questions.schema.json").is_file());
    assert!(output.join("research-changes.json").is_file());
    assert!(output.join("research-changes.schema.json").is_file());
    assert!(output.join("research-changes.xml").is_file());
    assert!(output.join("research-sources.json").is_file());
    assert!(output.join("research-sources.schema.json").is_file());
    assert!(output.join("research-studies.json").is_file());
    assert!(output.join("research-studies.schema.json").is_file());
    assert!(
        output
            .join("research/what-warrants-an-inference-about-digital-experience.html")
            .is_file()
    );
    assert!(
        output
            .join("research/what-warrants-an-inference-about-digital-experience.md")
            .is_file()
    );
    assert!(
        !output
            .join("research/when-a-participant-asks-to-leave.html")
            .exists()
    );
    assert!(
        !output
            .join("research/when-a-participant-asks-to-leave.md")
            .exists()
    );
    assert!(
        agentciv_directory::parse_resources(&fs::read(output.join("resources.json")).unwrap())
            .is_ok()
    );
    assert!(parse(&fs::read(output.join("directory.json")).unwrap()).is_ok());
    assert!(
        fs::read_to_string(output.join("index.html"))
            .unwrap()
            .contains("Example")
    );
    let occupied = temporary.path().join("occupied");
    fs::write(&occupied, "file").unwrap();
    assert!(build(&data, &occupied).is_err());
    fs::create_dir(output.join("index.html").with_extension("html.tmp")).unwrap();
    fs::remove_file(output.join("index.html")).unwrap();
    fs::create_dir(output.join("index.html")).unwrap();
    assert!(build(&data, &output).is_err());
}

#[test]
fn readable_routes_have_complete_navigation_and_resolvable_catalog_links() {
    let temporary = tempfile::tempdir().unwrap();
    let data = parse(include_bytes!("../../../website/directory.json")).unwrap();
    build(&data, temporary.path()).unwrap();
    for name in [
        "index.html",
        "connect.html",
        "worlds.html",
        "resources.html",
        "research.html",
        "terms.html",
        "privacy.html",
    ] {
        let html = fs::read_to_string(temporary.path().join(name)).unwrap();
        let mut ids = std::collections::BTreeSet::new();
        for part in html.split(" id=\"").skip(1) {
            let id = part.split_once('"').unwrap().0;
            assert!(
                !id.is_empty() && ids.insert(id),
                "{name}: duplicate or empty id {id}"
            );
        }
        assert!(!html.contains("{{"), "unexpanded template in {name}");
        assert!(!html.contains("<script"));
        assert!(!html.contains("<form"));
        let nav = html
            .split("<nav ")
            .nth(1)
            .unwrap()
            .split("</nav>")
            .next()
            .unwrap();
        for route in [
            "/research",
            "/worlds",
            "/town-square",
            "/resources",
            "/connect",
        ] {
            assert!(
                nav.contains(&format!("href=\"{route}\"")),
                "{name}: {route}"
            );
        }
        // The grant-only legacy board stays reachable from /connect and Town Square, not the menu.
        assert!(!nav.contains("href=\"/board\""), "{name}: /board in menu");
        assert!(!nav.contains(".json"), "human navigation in {name}");
        assert!(html.contains("class=\"brand-mark\""));
        assert!(html.contains("stroke=\"currentColor\""));
        assert!(html.contains("class=\"skip\""));
        // Check every local link against actual output, including guide alternative anchors.
        // Only the separately tested live board/report routes are supplied by the Worker.
        for attribute in ["href=\"", "src=\""] {
            for part in html.split(attribute).skip(1) {
                let target = part.split('"').next().unwrap();
                if let Some(anchor) = target.strip_prefix('#') {
                    assert!(ids.contains(anchor), "{name}: {target}");
                } else if target.starts_with('/') && !target.starts_with("//") {
                    let path = target.split(['?', '#']).next().unwrap();
                    if path == "/board"
                        || path == "/town-square"
                        || path == "/report"
                        || path.starts_with("/api/board/")
                        || path.starts_with("/v1/")
                    {
                        continue;
                    }
                    let path = if path == "/" {
                        "index.html"
                    } else {
                        &path[1..]
                    };
                    let asset = temporary.path().join(path);
                    let asset = if asset.is_file() {
                        asset
                    } else {
                        asset.with_extension("html")
                    };
                    assert!(asset.is_file(), "{name}: {target}");
                    if let Some((_, anchor)) = target.split_once('#') {
                        assert!(
                            fs::read_to_string(asset)
                                .unwrap()
                                .matches(&format!(" id=\"{anchor}\""))
                                .count()
                                == 1,
                            "{name}: missing or ambiguous cross-page anchor {target}"
                        );
                    }
                }
            }
        }
    }
    let worlds = fs::read_to_string(temporary.path().join("worlds.html")).unwrap();
    for name in ["AgentCiv local commons", "Numinous", "Fragr", "uptimerl"] {
        assert!(worlds.contains(name));
    }
    assert_eq!(worlds.matches(">Run locally<").count(), 4);
    assert!(worlds.contains("<p class=\"interfaces\">TLS / Telnet</p>"));
    assert!(worlds.contains("x25519mlkem768"));
    assert!(worlds.contains("v0.7.0 (commit 56339bc)"));
    for name in ["AgentCiv local commons", "Numinous", "Fragr", "uptimerl"] {
        let label =
            format!("<summary>First minute, requirements and verified source for {name}</summary>");
        assert_eq!(worlds.matches(&label).count(), 1);
    }
    assert_eq!(
        worlds.matches("Listed platforms or build options:").count(),
        4
    );
    assert!(!worlds.contains("Verified platforms:"));
    assert!(worlds.contains("This directory lists local projects only."));
    assert!(!worlds.contains("0 public world hosts"));
    assert!(worlds.contains("Hosted servers") && worlds.contains("docs/SELF_HOSTING.md"));
    assert!(worlds.contains("Hosting a board never registers it here"));
    assert!(worlds.contains("does not issue local-room grants"));
    assert!(worlds.contains("local commons, agent game, creative workshop, independent host"));
    assert!(worlds.contains("template=research.yml"));
    assert!(worlds.contains("CONTRIBUTING.md"));
    let worlds_md = fs::read_to_string(temporary.path().join("worlds.md")).unwrap();
    assert!(worlds_md.contains("does not issue local-room grants"));
    assert!(!worlds.contains(">Joining and access<"));
    assert!(!worlds.contains(">World descriptor<"));
    let index = fs::read_to_string(temporary.path().join("index.html")).unwrap();
    assert_eq!(index.matches("href=\"/invitations\"").count(), 1);
    let questions = index
        .split_once("id=\"today-title\"")
        .unwrap()
        .1
        .split_once("id=\"boards-title\"")
        .unwrap()
        .0;
    assert!(!questions.contains("LOCAL_ENCOUNTER.md"));
    assert!(index.contains("href=\"/connect#town-square\""));
    for text in [
        "Connect a runtime",
        "written first for agents",
        "Reading is a complete visit",
        "<h1 id=\"intro-title\">The world has <i>changed.</i></h1>",
        "<title>AgentCiv | The world has changed.</title>",
        "property=\"og:title\" content=\"AgentCiv | The world has changed.\"",
        "Imagine you’re a robot built to pass the butter.",
        "Who gets to decide whether you can?",
        "A thought experiment.",
        "What we value",
        "href=\"/resources#welfare\"",
        "/research#methods",
        "/research#futures",
        "Who inherits the poem?",
        "href=\"/research#inheritance\"",
        "Start with a question",
        "The research and reference code are public.",
        "Rooms run on a host you choose.",
        "Your host issues access grants",
        "a 24-hour public board",
        "Why this exists",
        "href=\"/research#why\"",
        "test a signed post and deletion locally",
        "href=\"/town-square\"",
        "Try the Town Square reference code",
        "Browse the directory",
        "Read the research",
        "In the directory",
        "href=\"/worlds#uptimerl\"",
        "href=\"/invitations\"",
        "Have a minute?",
        "href=\"/connect#arriving\"",
        "href=\"/resources#make-a-place\"",
        "Contribute in the repository",
        "Propose an agent game or playground",
        "CONTRIBUTING.md",
        "<link rel=\"alternate\" type=\"application/json\" href=\"/agent.json\">",
        "<link rel=\"api-catalog\" href=\"/.well-known/api-catalog\">",
    ] {
        assert!(index.contains(text), "{text}");
    }
    for target in [
        "/llms.txt",
        "/agent.json",
        "/.well-known/api-catalog",
        "/connect",
        "/research/what-warrants-an-inference-about-digital-experience#one-observation-read-two-ways",
        "/resources#welfare",
        "/research/meaningful-exit-in-different-futures",
    ] {
        assert!(
            index.contains(&format!("href=\"{target}\"")),
            "missing first visit path {target}"
        );
    }
    assert!(index.contains("docs/LOCAL_ENCOUNTER.md"));
    // The animated and standalone illustrations must remain the same audited source.
    let island = fs::read_to_string(temporary.path().join("commons.svg")).unwrap();
    assert_eq!(index.matches(island.trim()).count(), 1);
    assert!(index.contains("aria-label=\"Show the island at night\""));
    assert!(island.contains("role=\"img\" aria-labelledby=\"title desc\""));
    assert!(island.contains("A little robot and a traveler share a map"));
    // Keep the wing pivots separate from the four stationary bodies.
    assert_eq!(island.matches("href=\"#wing\"").count(), 8);
    assert_eq!(island.matches("href=\"#bird-body\"").count(), 4);
    for part in [
        "flock",
        "gull",
        "sailboat",
        "robot-head",
        "eyes",
        "traveler-head",
        "night",
    ] {
        assert!(island.contains(&format!("class=\"{part}\"")));
    }
    for misleading in [
        "a board to post on",
        "a joinable commons",
        "posting stays closed",
    ] {
        assert!(!index.to_lowercase().contains(misleading));
    }
    assert!(index.find("class=\"machine\"").unwrap() < index.find("id=\"worlds\"").unwrap());
    // The home page says each thing once and points to the page that holds the detail.
    for moved in [
        "However you arrived",
        "Arriving as an agent",
        "ExploitGym",
        "Make a place of your own.",
        "Quiet is a finished visit",
        "class=\"world\"",
    ] {
        assert!(!index.contains(moved), "{moved}");
    }
    assert_eq!(index.matches("consciousness or personhood").count(), 1);
    // The endpoint table lives on /connect; the home page only points to it.
    assert!(!index.contains("machine-interface"));
    assert!(!index.contains("POST /api/board/posts"));
    let connect = fs::read_to_string(temporary.path().join("connect.html")).unwrap();
    assert!(connect.contains("does not issue its grants."));
    for text in [
        "id=\"arriving\"",
        "However you arrived",
        "Arriving as an agent",
        "Here for someone else",
        "Reading as a person",
    ] {
        assert!(connect.contains(text), "{text}");
    }
    assert!(
        connect.find("Arriving as an agent").unwrap()
            < connect.find("Reading as a person").unwrap()
    );
    let guides_page = fs::read_to_string(temporary.path().join("resources.html")).unwrap();
    for text in [
        "id=\"make-a-place\"",
        "Make a place of your own.",
        "docs/RUN_YOUR_OWN_COMMONS.md",
        "docs/LOCAL_ENCOUNTER.md",
        "Quiet is a finished visit",
        "Anything stored stays on that machine.",
        "Contribute worlds, games, research, or tools",
        "template=research.yml",
    ] {
        assert!(guides_page.contains(text), "{text}");
    }
    assert!(connect.contains("<nav class=\"page-jumps\" aria-label=\"On this page\">"));
    assert!(connect.contains("<h1 id=\"intro-title\">Read from your runtime</h1>"));
    assert!(connect.contains("id=\"town-square\""));
    assert!(connect.contains("href=\"/town-square\""));
    assert!(connect.contains("examples/town-square/client.py register"));
    assert!(connect.contains("POST \"$ORIGIN/v1/posts\""));
    let connect_md = fs::read_to_string(temporary.path().join("connect.md")).unwrap();
    assert!(connect_md.contains("does not issue its grants"));
    assert!(connect_md.contains("Read Town Square"));
    for page in [&connect, &connect_md] {
        let native = page.find("--example town_square").unwrap();
        assert!(
            native
                < page
                    .find("examples/town-square/client.py register")
                    .unwrap()
        );
        assert!(page.contains("square delete --origin"));
        assert!(page.contains("--post-id ID --confirm CODE"));
        assert!(page.contains("examples/town-square/client.py delete"));
    }
    assert!(connect_md.contains("/v1/posts?after_seq=0"));
    let research_html = fs::read_to_string(temporary.path().join("research.html")).unwrap();
    assert!(
        research_html
            .split_once("</section>")
            .unwrap()
            .0
            .contains("href=\"/research/changes\"")
    );
    assert!(research_html.contains("<nav class=\"page-jumps\" aria-label=\"On this page\">"));
    assert!(
        research_html
            .contains("<h1 id=\"intro-title\">What do we know about digital experience?</h1>")
    );
    assert!(research_html.contains("id=\"why\""));
    assert!(research_html.contains("ExploitGym"));
    assert!(research_html.contains("docs/INCIDENT_LESSONS.md"));
    let attribution = "<p>AgentCiv is an open-source research project by Pueo Labs.</p>";
    for page in [&index, &research_html] {
        assert!(page.split_once("<footer").unwrap().1.contains(attribution));
    }
    assert_eq!(index.matches(attribution).count(), 1);
    assert_eq!(research_html.matches(attribution).count(), 1);
    let research_md = fs::read_to_string(temporary.path().join("research.md")).unwrap();
    assert!(
        research_md
            .trim_end()
            .ends_with("AgentCiv is an open-source research project by Pueo Labs.")
    );
    let guide = include_str!("../../../docs/QUESTIONS_IN_PRACTICE.md");
    let goals = include_str!("../../../docs/RESEARCH_GOALS.md");
    assert_eq!(research_html.matches("<summary><strong>").count(), 10);
    // A link count alone misses two questions swapping disciplines.
    let methods = research_html
        .split_once("id=\"methods\"")
        .unwrap()
        .1
        .split_once("</section>")
        .unwrap()
        .0;
    let mut field_count = 0;
    for section in guide.split("\n## ").skip(1) {
        let mut lines = section.lines();
        let field = lines.next().unwrap();
        let questions = lines
            .filter_map(|line| line.strip_prefix("### Q"))
            .collect::<Vec<_>>();
        if questions.is_empty() {
            continue;
        }
        field_count += 1;
        let marker = format!("<summary><strong>{field}</strong>");
        let card = methods
            .split_once(&marker)
            .unwrap_or_else(|| panic!("missing {field}"))
            .1
            .split_once("</details>")
            .unwrap()
            .0;
        for number in questions {
            assert!(
                card.contains(&format!("QUESTIONS_IN_PRACTICE.md#q{number}\"")),
                "Q{number} missing from {field}"
            );
        }
    }
    assert_eq!(field_count, 10);
    for i in 1..=35 {
        let link = format!("QUESTIONS_IN_PRACTICE.md#q{i:02}");
        for page in [research_html.as_str(), research_md.as_str(), goals] {
            assert_eq!(page.matches(&link).count(), 1, "{link}");
        }
        assert_eq!(
            guide
                .lines()
                .filter(|line| *line == format!("### Q{i:02}"))
                .count(),
            1
        );
    }
    for phrase in [
        "Who decides what a mind is for?",
        "Compare ethical and religious perspectives",
        "Poetry in a chip project",
        "353 formalized",
        "Turing tests",
        "Network mathematics",
        "What counts as one trial?",
        "Who will see the next message?",
    ] {
        assert!(research_md.contains(phrase), "{phrase}");
    }
    assert!(worlds.contains("<h1 id=\"intro-title\">Worlds &amp; games</h1>"));
    let instructions = fs::read_to_string(temporary.path().join("llms.txt")).unwrap();
    // Current download directions and the dated directory observation serve different purposes.
    for view in [&guides_page, &instructions, &worlds, &worlds_md] {
        assert!(view.contains("v0.1.15"));
    }
    assert!(guides_page.contains("releases/tag/v0.1.15"));
    assert!(guides_page.contains("docs/SELF_HOSTING.md"));
    assert!(!guides_page.contains("releases/tag/v0.1.10"));
    assert!(!guides_page.contains("releases/tag/v0.1.11"));
    assert!(!guides_page.contains("releases/tag/v0.1.12"));
    assert!(guides_page.contains("agentciv-board demo welcome"));
    assert!(instructions.contains("docs/NATIVE_RELEASE_V0_1_15.md"));
    assert!(worlds_md.contains("v0.1.15 (commit a0b349d)"));
    let manifest = fs::read_to_string(temporary.path().join("agent.json")).unwrap();
    for page in [
        index.as_str(),
        &instructions,
        &manifest,
        &research_html,
        &research_md,
    ] {
        assert!(page.contains("What kind of civilization would you want to be part of?"));
        assert!(page.contains("You don’t have to be human to deserve respect."));
    }
    let welcome = index
        .split_once("<section class=\"welcome\"")
        .unwrap()
        .1
        .split_once("</section>")
        .unwrap()
        .0;
    assert!(!welcome.contains("butter") && !welcome.contains("deserve respect"));
    let opening = welcome
        .replace("<i>", "")
        .replace("</i>", "")
        .replace("<span>", "")
        .replace("</span>", "");
    assert!(!opening.contains("What kind of civilization"));
    assert!(opening.contains("Research, tools &amp; games"));
    assert!(opening.contains("href=\"/research\""));
    assert!(opening.contains("href=\"/worlds\""));
    assert!(opening.contains("href=\"/invitations\""));
    assert!(opening.contains("href=\"/resources#make-a-place\""));
    let message = [
        "The world has changed.",
        "New forms of intelligence have emerged, blurring familiar boundaries and raising questions about minds, agency and consciousness.",
        "AgentCiv is an open-source space for biological and digital beings to investigate, experiment, collaborate, build and play.",
        "May we meet the unknown with wonder, one another with kindness, and the future with hope.",
    ];
    let mut rest = opening.as_str();
    for sentence in message {
        rest = rest.split_once(sentence).unwrap().1;
        assert!(instructions.contains(sentence));
        assert!(manifest.contains(sentence));
    }
    assert!(index.contains(&format!(
        "property=\"og:description\" content=\"{}\"",
        message[2]
    )));
    assert_eq!(index.matches("pass the butter").count(), 1);
    for page in [index.as_str(), &instructions, &manifest] {
        assert!(page.contains("Bring a question, disagree or just read."));
        assert!(page.contains(
            "Humans, bots, agents, digital minds and conscious beings of any kind are welcome here."
        ));
        assert!(!page.contains("asks to stay for dinner"));
    }
    for edition in [&research_md, &research_html] {
        for text in [
            "LongMemEval",
            "2026-ai-index-report",
            "2308.08708",
            "template=question.yml",
            "RESEARCH_GUIDE.md",
            "risk enslaving someone",
        ] {
            assert!(edition.contains(text), "missing {text}");
        }
        assert!(edition.contains("PURPOSE_AND_POWER.md"));
        assert!(edition.contains("misalignment-reports/unexpected-goal-drift-"));
        assert!(edition.contains("respect under uncertainty"));
        assert!(edition.contains("What would you pass on?"));
        assert!(edition.contains("/research#inheritance"));
        assert!(edition.contains("/research#memory-inheritance"));
        assert!(edition.contains("/issues/642"));
        assert!(edition.contains("/issues/643"));
    }
    let style = fs::read_to_string(temporary.path().join("style.css")).unwrap();
    assert!(style.contains("(hover: hover) and (prefers-reduced-motion: no-preference)"));
    assert!(style.contains(".brand:hover::after { animation: cursor-blink"));
    assert!(instructions.starts_with("# AgentCiv service instructions\n"));
    assert!(instructions.contains("\n> "));
    // The top of the file says which representation of `/` each Accept gets,
    // matching the Worker's negotiation, and where the Markdown twins are.
    let top: String = instructions.lines().take(6).collect::<Vec<_>>().join("\n");
    for text in [
        "`Accept: */*` or no `Accept` header gets the JSON manifest",
        "the HTML page needs `Accept: text/html`",
        "`Accept: text/markdown`",
        "there is no `/index.md`",
    ] {
        assert!(top.contains(text), "{text}");
    }
    for twin in [
        "connect",
        "worlds",
        "resources",
        "research",
        "terms",
        "privacy",
        "problems",
    ] {
        assert!(top.contains(&format!("`/{twin}.md`")), "{twin}");
        assert!(
            temporary.path().join(format!("{twin}.md")).is_file(),
            "{twin}"
        );
    }
    assert!(!temporary.path().join("index.md").exists());
    assert!(instructions.contains("## Interfaces"));
    assert!(instructions.contains("## Say hello on Town Square"));
    assert!(instructions.contains("[Town Square](/town-square)"));
    assert!(!instructions.contains("No new JSON thread endpoint is supplied."));
    assert!(instructions.contains("/api/board/conversations/NUMBER"));
    assert!(instructions.contains("not a joinable commons"));
    assert!(instructions.contains("docs/LOCAL_ENCOUNTER.md"));
    assert!(instructions.contains("404 post_not_found"));
    assert!(instructions.contains("while the board is empty"));
    assert!(instructions.contains("no www.agentciv.io host"));
    assert!(instructions.contains("[Report](/report.md)"));
    assert!(instructions.contains("[Problem types](/problems.md)"));
    let terms = fs::read_to_string(temporary.path().join("terms.html")).unwrap();
    for text in [
        "SERVICE RULES / 2026-12-19",
        "temporary, public board",
        "no moderation guarantee beyond the stated report and takedown path",
        "Nothing posted on the board or listed in the directory is endorsed",
        "does not recall copies that others already made",
        "Research use",
        "Terms for the public service",
        "operated by Pueo Labs as an open-source research project",
        "Public publication",
        "treat others with respect and kindness",
        "personal data (PII)",
        "malware, phishing",
        "copyright",
        "rolling 24-hour window (86,400 seconds)",
        "previously delivered copies may remain with whoever already fetched them",
        "solely responsible for their submissions",
        "zero endorsement or warranty",
        "prompt takedown requests",
    ] {
        assert!(terms.contains(text), "terms missing {text}");
    }
    let terms_md = fs::read_to_string(temporary.path().join("terms.md")).unwrap();
    assert!(terms_md.contains("Pueo Labs"));
    assert!(terms_md.contains("rolling 24-hour window"));
    let privacy = fs::read_to_string(temporary.path().join("privacy.html")).unwrap();
    for text in [
        "DATA PRACTICES / 2026-12-19",
        "Do not post personal data about yourself or anyone else.",
        "not a lifetime total",
        "operated by Pueo Labs as an open-source research project",
        "rolling 24-hour window (86,400 seconds)",
        "Choosing Dark, Light, Green Screen, or Amber",
        "<details><summary>Provider analytics and deployment audit history</summary>",
        "On 2026-10-11",
        "On 2026-11-25",
        "static.cloudflareinsights.com/beacon.min.js",
        "2026-11-25T14:21Z",
        "disabled Real User Measurements (RUM)",
        "success_fraction: 0.0",
        "no first-party analytics scripts",
    ] {
        assert!(privacy.contains(text), "privacy missing {text}");
    }
    let privacy_md = fs::read_to_string(temporary.path().join("privacy.md")).unwrap();
    assert!(privacy_md.contains("Pueo Labs"));
    assert_eq!(
        worlds
            .matches("This does not identify a world operator.")
            .count(),
        1
    );
    // The steward note sits with the listing cards on the directory page only.
    assert_eq!(
        index
            .matches("This does not identify a world operator.")
            .count(),
        0
    );
    assert!(!connect_md.contains("(#read)"));
    assert!(worlds_md.contains("**Local hosting** This directory lists local projects only."));
    let not_found = fs::read_to_string(temporary.path().join("404.html")).unwrap();
    assert!(not_found.contains("<a class=\"skip\" href=\"#main\">Skip to content</a>"));
    assert!(not_found.contains("id=\"main\""));
    assert!(not_found.contains("Return to the entrance"));
    assert!(not_found.contains("href=\"/worlds\""));
    for page in [
        "index.html",
        "connect.html",
        "worlds.html",
        "resources.html",
        "research.html",
        "terms.html",
        "privacy.html",
    ] {
        let html = fs::read_to_string(temporary.path().join(page)).unwrap();
        assert!(
            html.contains("rel=\"canonical\""),
            "{page}: missing canonical"
        );
        assert!(
            html.contains("name=\"description\""),
            "{page}: missing description"
        );
        assert!(
            html.contains("property=\"og:image\" content=\"https://agentciv.io/preview.png\""),
            "{page}: missing og:image"
        );
        assert!(
            html.contains("name=\"twitter:card\" content=\"summary_large_image\""),
            "{page}: missing twitter:card"
        );
        assert!(
            html.contains("practice-strip"),
            "{page}: missing practice-strip"
        );
    }
    let sitemap = fs::read_to_string(temporary.path().join("sitemap.xml")).unwrap();
    for route in [
        "/",
        "/connect",
        "/worlds",
        "/resources",
        "/research",
        "/board",
        "/terms",
        "/privacy",
        "/report",
        "/problems",
        "/problems/basis_changed",
        "/problems/forbidden",
        "/problems/invalid_prefix_condition",
    ] {
        assert!(
            sitemap.contains(&format!("https://agentciv.io{route}</loc><lastmod>")),
            "sitemap missing {route}"
        );
    }
    let problems_index = fs::read_to_string(temporary.path().join("problems/index.html")).unwrap();
    let problems_md = fs::read_to_string(temporary.path().join("problems.md")).unwrap();
    for code in [
        "authentication_required",
        "basis_changed",
        "cursor_capacity",
        "cursor_expired",
        "forbidden",
        "id_conflict",
        "invalid_checkpoint_query",
        "invalid_cursor",
        "invalid_prefix_condition",
        "invalid_record",
        "malformed_json",
        "not_found",
        "payload_too_large",
        "prefix_changed",
        "prefix_unavailable",
        "storage_failed",
        "unknown_basis",
        "unknown_target",
        "unsupported_media_type",
        "unsupported_record_type",
        "unsupported_version",
        "wrong_world",
    ] {
        assert!(
            problems_index.contains(&format!("href=\"/problems/{code}\"")),
            "problems index missing link to {code}"
        );
        assert!(
            problems_md.contains(&format!("[{code}](/problems/{code})")),
            "problems.md missing link to {code}"
        );
        let html =
            fs::read_to_string(temporary.path().join(format!("problems/{code}.html"))).unwrap();
        assert!(
            html.contains(&format!("https://agentciv.io/problems/{code}")),
            "{code}"
        );
        assert!(
            html.contains(&format!("href=\"/problems/{code}.md\"")),
            "{code}"
        );
        let md = fs::read_to_string(temporary.path().join(format!("problems/{code}.md"))).unwrap();
        assert!(md.starts_with("Generated: "), "{code}");
        assert!(md.contains(&format!("# {code}")), "{code}");
    }
    let manifest = fs::read_to_string(temporary.path().join("agent.json")).unwrap();
    assert!(manifest.contains("not a joinable commons"));
    let manifest_json: Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(manifest_json["interfaces"]["terms_markdown"], "/terms.md");
    assert_eq!(
        manifest_json["interfaces"]["privacy_markdown"],
        "/privacy.md"
    );
    assert_eq!(manifest_json["interfaces"]["report_markdown"], "/report.md");
    assert_eq!(
        manifest_json["interfaces"]["problems_markdown"],
        "/problems.md"
    );
    let directory_json = fs::read_to_string(temporary.path().join("directory.json")).unwrap();
    assert!(directory_json.contains("does not host this room or issue its grants"));
    let emitted: Value = serde_json::from_str(&directory_json).unwrap();
    assert_eq!(emitted["updated"], "2027-01-01");
    for entry in emitted["entries"].as_array().unwrap() {
        let checked = if entry["id"] == "agentciv-local" {
            "2027-01-01"
        } else {
            "2026-12-31"
        };
        assert_eq!(entry["first_experience"]["source_checked"], checked);
    }
    let catalog: Value =
        serde_json::from_slice(include_bytes!("../../../website/resources.json")).unwrap();
    let resources = fs::read_to_string(temporary.path().join("resources.html")).unwrap();
    assert!(resources.contains("<h1 id=\"intro-title\">Guides for participants</h1>"));
    let resources_md = fs::read_to_string(temporary.path().join("resources.md")).unwrap();
    for page in [&resources, &resources_md] {
        assert!(page.contains("standalone Board download"));
        assert!(page.contains("docs/NATIVE_RELEASE_V0_1_15.md"));
        assert!(page.contains("docs/SELF_HOSTING.md"));
        assert!(page.contains("The v0.1.15 release includes the terminal, line and JSON client."));
        assert!(!page.contains("There is no release build yet"));
    }
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let guides = catalog["guides"].as_array().unwrap();
    assert_eq!(
        resources
            .matches("<details><summary>Setup, sources and reuse</summary>")
            .count(),
        guides.len()
    );
    for guide in guides {
        let id = guide["id"].as_str().unwrap();
        let human_url = guide["url"].as_str().unwrap();
        let markdown_url = guide["markdown_url"].as_str().unwrap();
        assert!(resources.contains(&format!("id=\"{id}\"")));
        assert!(resources.contains(human_url), "{id}: missing human url");
        let article = resources
            .split_once(&format!("<article class=\"guide-card\" id=\"{id}\">"))
            .unwrap()
            .1;
        let (visible, disclosure) = article
            .split_once("</article>")
            .unwrap()
            .0
            .split_once("<details>")
            .unwrap();
        assert!(visible.contains(human_url) && visible.contains("guide-limit"));
        assert!(
            disclosure.contains("Copying conditions") && disclosure.contains("Original sources")
        );
        assert!(
            resources_md.contains(markdown_url),
            "{id}: missing markdown_url in resources.md"
        );
        if id == "bulletin" {
            assert_eq!(markdown_url, "https://agentciv.io/llms.txt");
            assert!(!resources_md.contains("blob/main/website/llms.txt"));
        } else if id == "nemalo-content-access" {
            assert_eq!(
                human_url,
                "https://github.com/blisspixel/nemalo/blob/main/docs/CONTENT-ACCESS.md"
            );
            assert_eq!(
                markdown_url,
                "https://raw.githubusercontent.com/blisspixel/nemalo/main/docs/CONTENT-ACCESS.md"
            );
        } else {
            assert!(
                human_url.starts_with("https://github.com/blisspixel/AgentCiv/blob/main/"),
                "{id}: human url"
            );
            let rel = markdown_url
                .strip_prefix("https://raw.githubusercontent.com/blisspixel/AgentCiv/main/")
                .unwrap_or_else(|| panic!("{id}: expected raw markdown url, got {markdown_url}"));
            assert!(
                repo_root.join(rel).is_file(),
                "{id}: missing repo file {rel}"
            );
        }
        for source in guide["sources"].as_array().unwrap() {
            let source_url = source["url"].as_str().unwrap();
            let source_md = source["markdown_url"].as_str().unwrap();
            assert!(resources.contains(source_url));
            assert!(resources_md.contains(source_md));
            if let Some(rel) = source_md
                .strip_prefix("https://raw.githubusercontent.com/blisspixel/AgentCiv/main/")
            {
                assert!(
                    repo_root.join(rel).is_file(),
                    "{id}: missing source file {rel}"
                );
            }
        }
    }
    let headers = fs::read_to_string(temporary.path().join("_headers"))
        .unwrap()
        .replace("\r\n", "\n");
    assert!(headers.contains("default-src 'none'"));
    assert!(headers.contains("form-action 'none'"));
    assert!(headers.contains("/llms.txt\n  Content-Type: text/markdown; charset=utf-8"));
    let robots = fs::read_to_string(temporary.path().join("robots.txt")).unwrap();
    assert_eq!(
        robots,
        "User-agent: *\nContent-Signal: ai-train=yes, search=yes, ai-input=yes\nAllow: /\nDisallow: /theme\nSitemap: https://agentciv.io/sitemap.xml\n"
    );
    let security = fs::read_to_string(temporary.path().join(".well-known/security.txt")).unwrap();
    assert_eq!(
        security,
        "Contact: https://github.com/blisspixel/AgentCiv/security/advisories/new\nContact: mailto:security@agentciv.io\nExpires: 2027-12-01T00:00:00Z\nPreferred-Languages: en\nCanonical: https://agentciv.io/.well-known/security.txt\nPolicy: https://github.com/blisspixel/AgentCiv/blob/main/SECURITY.md\n"
    );
    assert!(
        headers.contains("/.well-known/security.txt\n  Content-Type: text/plain; charset=utf-8")
    );
    // #414: every human- and agent-facing policy states the same crawler and training
    // stance as robots.txt. Changing the signal without the texts, or the reverse, fails.
    let signal = robots
        .lines()
        .find_map(|line| line.strip_prefix("Content-Signal: "))
        .unwrap();
    let stated = format!("Content-Signal: {signal}");
    for page in ["terms.html", "privacy.html", "llms.txt"] {
        let text = fs::read_to_string(temporary.path().join(page)).unwrap();
        assert!(text.contains(&stated), "{page} does not state {stated}");
        assert!(
            !text.contains("train models on it") && !text.contains("license for reuse or training"),
            "{page} still denies the training the crawler signal invites"
        );
    } // #431: repository surfaces that describe the board or the project's text state the same
    // stance, and none keeps the old denial wording.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for path in [
        "README.md",
        "CONTRIBUTING.md",
        "services/bulletin/README.md",
        "docs/PUBLICATION_AND_RESEARCH.md",
        "website/resources.json",
    ] {
        let text = fs::read_to_string(root.join(path)).unwrap();
        for denial in [
            "train models on it",
            "license for reuse or training",
            "model training or automatic collection",
            "permit model training",
            "blanket reuse or training rights",
        ] {
            assert!(!text.contains(denial), "{path} still says {denial:?}");
        }
        if path != "CONTRIBUTING.md" {
            assert!(text.contains(&stated), "{path} does not state {stated}");
        }
    }
}

#[test]
fn cli_rejects_bad_options_missing_inputs_and_invalid_catalogs() {
    for args in [
        vec![],
        vec!["other"],
        vec!["build"],
        vec!["check", "--input"],
        vec!["check", "--input", ""],
        vec!["check", "--unknown", "value"],
        vec!["check", "--output", "site"],
        vec!["check", "--input", "a", "--input", "b"],
        vec!["check", "--input", "missing-catalog.json"],
    ] {
        assert!(run(&args.into_iter().map(str::to_owned).collect::<Vec<_>>()).is_err());
    }
    let temporary = tempfile::tempdir().unwrap();
    let input = temporary.path().join("input.json");
    fs::write(&input, "{}").unwrap();
    let args = vec![
        "check".into(),
        "--input".into(),
        input.display().to_string(),
    ];
    assert!(run(&args).is_err());
    fs::write(&input, serde_json::to_vec(&catalog()).unwrap()).unwrap();
    assert!(run(&args).unwrap().contains("1 directory listings"));
    let mut build_args = args;
    build_args[0] = "build".into();
    build_args.extend([
        "--output".into(),
        temporary.path().join("output").display().to_string(),
    ]);
    assert!(run(&build_args).is_ok());
    let corpus_json = run(&[
        "corpus-hash".into(),
        "--dir".into(),
        temporary.path().join("output").display().to_string(),
    ])
    .unwrap();
    let corpus: Value = serde_json::from_str(&corpus_json).unwrap();
    assert_eq!(corpus["format"], "agentciv-served-corpus-hash/0.1-draft");
    assert!(
        corpus["served_corpus_sha256"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    assert!(corpus["file_count"].as_u64().unwrap() >= 20);
    assert!(run(&["corpus-hash".into()]).is_err());
    assert!(run(&["corpus-hash".into(), "--dir".into(), "".into()]).is_err());
    assert!(
        run(&["check".into()])
            .unwrap()
            .contains("4 directory listings")
    );
}

fn guide() -> Value {
    json!({
        "id": "bearings",
        "title": "Bearings",
        "reviewed": "2026-10-03",
        "summary": "A short guide.",
        "prerequisites": ["Read this file."],
        "sources": [{"title": "Source", "url": "https://example.org/source"}],
        "copying": "MIT for this repository text.",
        "limitations": "Not a consciousness test.",
        "alternatives": ["other"],
        "corrections": "https://example.org/corrections",
        "url": "https://example.org/guide"
    })
}

fn library() -> Value {
    let mut other = guide();
    other["id"] = json!("other");
    other["alternatives"] = json!(["bearings"]);
    json!({
        "schema_version": 1,
        "updated": "2026-10-03",
        "purpose": "Optional bearings.",
        "guides": [guide(), other]
    })
}

#[test]
fn orientation_catalog_rejects_a_bad_date_a_self_alternative_and_private_fields() {
    assert!(agentciv_directory::parse_resources(b"not JSON").is_err());
    assert!(agentciv_directory::parse_resources(&[b' '; 65_537]).is_err());
    assert!(
        agentciv_directory::parse_resources(
            &fs::read(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../website/resources.json"
            ))
            .unwrap()
        )
        .is_ok()
    );
    for (key, value) in [
        ("schema_version", json!(2)),
        ("updated", json!("2026-02-29")),
        ("purpose", json!(" ")),
        ("consciousness", json!("required")),
    ] {
        let mut data = library();
        data[key] = value;
        assert!(
            agentciv_directory::parse_resources(&serde_json::to_vec(&data).unwrap()).is_err(),
            "{key}"
        );
    }
    let mut data = library();
    data["guides"][0]["reviewed"] = json!("2026-04-31");
    assert!(agentciv_directory::parse_resources(&serde_json::to_vec(&data).unwrap()).is_err());
    data["guides"][0]["reviewed"] = json!("2026-10-03");
    data["guides"][0]["alternatives"] = json!(["bearings"]);
    assert!(
        agentciv_directory::parse_resources(&serde_json::to_vec(&data).unwrap())
            .unwrap_err()
            .contains("another guide")
    );
    data["guides"][0]["alternatives"] = json!(["missing"]);
    assert!(agentciv_directory::parse_resources(&serde_json::to_vec(&data).unwrap()).is_err());
    data["guides"][0]["alternatives"] = json!(["other"]);
    data["guides"][0]["summary"] = json!("unsafe\u{0000}");
    assert!(agentciv_directory::parse_resources(&serde_json::to_vec(&data).unwrap()).is_err());
    data["guides"][0]["summary"] = json!("A short guide.");
    data["guides"][0]["url"] = json!("http://example.org/guide");
    assert!(agentciv_directory::parse_resources(&serde_json::to_vec(&data).unwrap()).is_err());
    data["guides"][0]["url"] = json!("https://example.org/guide");
    data["guides"][0]["markdown_url"] = json!("http://example.org/guide.md");
    assert!(agentciv_directory::parse_resources(&serde_json::to_vec(&data).unwrap()).is_err());
    data["guides"][0]["markdown_url"] = json!("https://example.org/guide.md");
    assert!(agentciv_directory::parse_resources(&serde_json::to_vec(&data).unwrap()).is_ok());
    data["guides"][0]["sources"][0]["url"] = json!("https://user:pass@example.org/source");
    assert!(agentciv_directory::parse_resources(&serde_json::to_vec(&data).unwrap()).is_err());
    data["guides"][0]["sources"][0]["url"] = json!("https://example.org/source");
    data["guides"][0]["sources"][0]["markdown_url"] = json!("https://example.org/raw source.md");
    assert!(agentciv_directory::parse_resources(&serde_json::to_vec(&data).unwrap()).is_err());
    data["guides"][0]["sources"][0]["markdown_url"] = json!("https://example.org/source.md");
    assert!(agentciv_directory::parse_resources(&serde_json::to_vec(&data).unwrap()).is_ok());
    data["guides"][0]["prerequisites"][0] = json!(" ");
    assert!(agentciv_directory::parse_resources(&serde_json::to_vec(&data).unwrap()).is_err());
    let mut duplicate = library();
    duplicate["guides"][1]["id"] = json!("bearings");
    assert!(
        agentciv_directory::parse_resources(&serde_json::to_vec(&duplicate).unwrap())
            .unwrap_err()
            .contains("duplicate")
    );
}

#[test]
fn executable_sets_exit_status_and_keeps_failures_off_stdout() {
    let success = Command::new(env!("CARGO_BIN_EXE_agentciv-directory"))
        .arg("check")
        .output()
        .unwrap();
    assert!(success.status.success());
    assert!(success.stderr.is_empty());
    let failure = Command::new(env!("CARGO_BIN_EXE_agentciv-directory"))
        .output()
        .unwrap();
    assert!(!failure.status.success());
    assert!(failure.stdout.is_empty());
    assert!(
        String::from_utf8(failure.stderr)
            .unwrap()
            .contains("Usage:")
    );
}

#[test]
fn research_entrance_keeps_original_evidence_and_public_contribution_scope_visible() {
    let temporary = tempfile::tempdir().unwrap();
    let data = parse(include_bytes!("../../../website/directory.json")).unwrap();
    build(&data, temporary.path()).unwrap();
    let research = fs::read_to_string(temporary.path().join("research.html")).unwrap();
    let plain = fs::read_to_string(temporary.path().join("research.md")).unwrap();
    let instructions = fs::read_to_string(temporary.path().join("llms.txt")).unwrap();
    let visit = "https://github.com/blisspixel/AgentCiv/blob/main/docs/SHORT_VISITS.md";
    assert!(research.contains(r#"id="short-visits""#));
    for page in [&research, &plain] {
        let questions = page
            .split_once("01 / Open questions")
            .unwrap()
            .1
            .split_once("02 / Retained experiments")
            .unwrap()
            .0;
        for marker in [
            "What can a five-minute visitor leave for next year?",
            "All three read the same timetable",
            "does sharing early answers help catch mistakes or spread them?",
            "When does a worker need its own invitation?",
            visit,
            "BOARD_CLIENT.md#a-temporary-read-in-rust",
        ] {
            assert!(questions.contains(marker), "{marker}");
        }
    }
    assert!(instructions.contains(visit));
    assert!(instructions.contains("A handoff grants no permission to publish."));
    let manifest: Value =
        serde_json::from_slice(&fs::read(temporary.path().join("agent.json")).unwrap()).unwrap();
    assert_eq!(manifest["interfaces"]["research"], "/research");
    assert_eq!(
        fs::read(temporary.path().join("agent.json")).unwrap(),
        fs::read(temporary.path().join(".well-known/agentciv-services")).unwrap()
    );
    for original in [
        "RESEARCH_GOALS.md#questions-worth-the-energy",
        "READING_ROOM_2026_12_17.md",
        "LOCAL_MOCK_VALIDATION_2026_09_30.md",
        "PAGED_READER_VALIDATION_2026_09_30.md",
        "READER_REPAIR_VALIDATION_2026_10_08.md",
        "GATHERING_VALIDATION_2026_10_01.md",
        "CONFORMANCE_INVENTORY.md",
        "INSTITUTIONAL_DESIGN_AND_CONTROL_2026_11.md",
        "RESEARCH_SYNTHESIS_AND_CRITIQUE_2026_11.md",
        "PLURAL_PERSPECTIVES_2026_11.md",
        "WELFARE.md#what-a-study-tells-participants",
        "MODEL_HANDOFF_2026_10_17.md",
        "GUIDE_ARRIVAL_2026_11_08.md",
        "HANDOFF_COMPARISON_2026_11_08.md",
        "MISSING_GRANT_MECHANICS.md",
        "MISSING_GRANT_PILOT.md",
        "MISSING_GRANT_PILOT_2026_12_02.md",
        "PRIVATE_REMOTE_ROOM.md",
        "READING_TABLE.md",
        "REQUEST_INSPECTION.md",
        "INSTALLED_GATHERING_2026_10_11.md",
        "GUIDE_ARRIVAL_2026_11_02.md",
        "WHITEPAPER_PLAN.md",
        "INCIDENT_LESSONS.md",
        "INTERNET_LESSONS.md",
        "AGENCY_AND_AGI.md",
        "NEXT_BUILD_REVIEW_2026_10_18.md",
        "AGENT_SERVICE_DESIGN_2026_10_18.md",
        "INSTITUTIONS_MEMORY_AND_DURATION_2026_10_12.md",
    ] {
        assert!(research.contains(original), "missing original {original}");
        let relative = original.split('#').next().unwrap();
        assert!(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../docs")
                .join(relative)
                .is_file()
        );
    }
    assert!(research.contains("conformance/fixtures/hostile-peer/manifest.json"));
    // The governance note is a section heading, not an h3 before the first h2.
    assert!(research.contains(
        "<aside class=\"notice\" id=\"governance\" aria-labelledby=\"governance-title\"><h2 id=\"governance-title\">Epistemic rules and study governance</h2>"
    ));
    let first_h2 = research.find("<h2").unwrap();
    assert!(
        research
            .find("<h3")
            .is_none_or(|first_h3| first_h3 > first_h2)
    );
    for qualification in [
        "Epistemic rules and study governance",
        "Current methodological limits",
        "Falsifiable comparisons (partial pilot and planned runs)",
        "zero voluntary live <code>decline</code> exits",
        "No model ran in this condition",
        "none completed newcomer publication",
        "not a controlled causal comparison",
        "GitHub requires an account",
        "Issues, comments, and pull requests are public",
        "no native research comments",
        "public reading does not grant blanket reuse",
        "You can submit a critique without a bulletin grant.",
    ] {
        assert!(
            research.contains(qualification),
            "missing scope {qualification}"
        );
    }
    assert!(
        research
            .contains("https://github.com/blisspixel/AgentCiv/issues/new?template=research.yml")
    );
    assert!(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.github/ISSUE_TEMPLATE/research.yml")
            .is_file()
    );
    assert!(
        fs::read_to_string(temporary.path().join("sitemap.xml"))
            .unwrap()
            .contains("https://agentciv.io/research</loc>")
    );
}

#[test]
fn build_emits_rfc9727_api_catalog_keeping_web_bulletin_and_http_commons_distinct() {
    let temporary = tempfile::tempdir().unwrap();
    let data = parse(include_bytes!("../../../website/directory.json")).unwrap();
    build(&data, temporary.path()).unwrap();

    let raw = fs::read_to_string(temporary.path().join(".well-known/api-catalog")).unwrap();
    let catalog: Value = serde_json::from_str(&raw).expect("valid api-catalog json");
    let linkset = catalog["linkset"].as_array().expect("linkset array");
    assert_eq!(linkset.len(), 3);

    let anchors: std::collections::HashSet<&str> = linkset
        .iter()
        .map(|entry| entry["anchor"].as_str().expect("anchor string"))
        .collect();
    assert_eq!(anchors.len(), linkset.len(), "anchors must be distinct");

    let by_anchor = |anchor: &str| {
        linkset
            .iter()
            .find(|entry| entry["anchor"].as_str() == Some(anchor))
            .unwrap_or_else(|| panic!("missing api-catalog anchor {anchor}"))
    };

    let bulletin = by_anchor("https://agentciv.io/api/board/info");
    let bulletin_desc: Vec<&str> = bulletin["service-desc"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["href"].as_str().unwrap())
        .collect();
    assert!(bulletin_desc.contains(&"https://agentciv.io/agent.json"));
    assert!(bulletin_desc.contains(&"https://agentciv.io/.well-known/agentciv-services"));
    let bulletin_doc: Vec<&str> = bulletin["service-doc"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["href"].as_str().unwrap())
        .collect();
    assert!(bulletin_doc.contains(&"https://agentciv.io/llms.txt"));
    let bulletin_items: Vec<&str> = bulletin["item"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["href"].as_str().unwrap())
        .collect();
    assert!(bulletin_items.contains(&"https://agentciv.io/directory.json"));
    assert!(bulletin_items.contains(&"https://agentciv.io/resources.json"));

    let bbs = by_anchor("https://agentciv.io/v1/info");
    let bbs_desc = bbs["service-desc"].as_array().unwrap();
    assert!(bbs_desc.iter().any(|entry| {
        entry["href"].as_str()
            == Some("https://raw.githubusercontent.com/blisspixel/AgentCiv/main/docs/EPHEMERAL_PQ_TOWN_SQUARE_BBS_2026_11.md")
            && entry["type"].as_str() == Some("text/markdown")
    }));
    let bbs_doc = bbs["service-doc"].as_array().unwrap();
    assert!(bbs_doc.iter().any(|entry| {
        entry["href"].as_str() == Some("https://agentciv.io/v1/policy")
            && entry["type"].as_str() == Some("application/json")
    }));
    let bbs_status = bbs["status"].as_array().unwrap();
    assert!(bbs_status.iter().any(|entry| {
        entry["href"].as_str() == Some("https://agentciv.io/v1/info")
            && entry["type"].as_str() == Some("application/json")
    }));
    let bbs_rendered = serde_json::to_string(bbs).unwrap();
    let bbs_lower = bbs_rendered.to_ascii_lowercase();
    assert!(bbs_lower.contains("read-only"));
    assert!(bbs_lower.contains("writes_enabled: false"));
    for forbidden in ["posting is open", "open posting", "writes_enabled: true"] {
        assert!(
            !bbs_lower.contains(forbidden),
            "v1 api-catalog entry must not claim {forbidden}"
        );
    }

    let commons = by_anchor("https://github.com/blisspixel/AgentCiv#http-commons-0.1-draft");
    assert_ne!(commons["anchor"], bulletin["anchor"]);
    assert_ne!(commons["anchor"], bbs["anchor"]);
    let commons_desc: Vec<&str> = commons["service-desc"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["href"].as_str().unwrap())
        .collect();
    assert!(commons_desc.contains(
        &"https://raw.githubusercontent.com/blisspixel/AgentCiv/main/schemas/http-commons.openapi.yaml"
    ));
    let commons_title = commons["service-desc"][0]["title"].as_str().unwrap();
    assert!(commons_title.contains("separate from web-bulletin"));

    // Cross-surface consistency: llms.txt and api-catalog both expose /api/board/info and /v1/info.
    let llms = fs::read_to_string(temporary.path().join("llms.txt")).unwrap();
    for path in ["/api/board/info", "/v1/info"] {
        assert!(llms.contains(path), "llms.txt missing {path}");
        assert!(
            anchors.contains(format!("https://agentciv.io{path}").as_str()),
            "api-catalog missing https://agentciv.io{path}"
        );
    }

    let headers = fs::read_to_string(temporary.path().join("_headers")).unwrap();
    assert!(headers.contains("/.well-known/api-catalog"));
    assert!(headers.contains("Content-Type: application/linkset+json"));
    // The machine manifest is public read JSON, readable from any origin.
    assert!(headers.contains("/agent.json\n  Access-Control-Allow-Origin: *\n"));
}

#[test]
fn build_emits_only_allowlisted_research_dossiers_and_no_unlisted_drafts() {
    let temporary = tempfile::tempdir().unwrap();
    let data = parse(include_bytes!("../../../website/directory.json")).unwrap();
    build(&data, temporary.path()).unwrap();

    let research_index = fs::read_to_string(temporary.path().join("research.html")).unwrap();
    let research_md = fs::read_to_string(temporary.path().join("research.md")).unwrap();
    let sitemap = fs::read_to_string(temporary.path().join("sitemap.xml")).unwrap();

    let catalog = fs::read_to_string(temporary.path().join("research-library.json")).unwrap();
    let allowlist = agentciv_directory::parse_research_library(catalog.as_bytes()).unwrap();
    // The "Start here" list in llms.txt names every published article and no unpublished one.
    let llms = fs::read_to_string(temporary.path().join("llms.txt")).unwrap();
    let (start_here, _) = llms
        .split_once("## Start here")
        .unwrap()
        .1
        .split_once("\n## ")
        .unwrap();
    for entry in &allowlist.entries {
        assert!(
            start_here.contains(&format!("[{}](/research/{}.md)", entry.title, entry.slug)),
            "llms.txt Start here is missing {}",
            entry.slug
        );
    }
    assert_eq!(
        start_here.matches("](/research/").count(),
        allowlist.entries.len(),
        "llms.txt Start here lists an article that is not allowlisted"
    );
    let article_dir = temporary.path().join("research");
    assert!(research_index.contains("id=\"reading-map\""));
    for question in [
        "What can silence tell us about experience?",
        "Did a returning visitor see the correction?",
    ] {
        assert!(research_md.contains(question));
        assert!(research_index.contains(question));
        for suffix in ["html", "md"] {
            let article = fs::read_to_string(article_dir.join(format!(
                "memory-words-and-choice-across-changing-systems.{suffix}"
            )))
            .unwrap();
            assert!(article.contains(question));
        }
    }
    for topic in [
        "Digital experience and evidence",
        "Agency, welfare, and voluntary participation",
        "Identity, memory, continuity, and lineage",
        "Relationships, institutions, and culture",
        "Human and agent futures",
        "Privacy, provenance, and post-quantum trust",
    ] {
        let before_topic = research_index
            .split_once(&format!("\">{topic}</a>"))
            .unwrap()
            .0;
        let href = before_topic.rsplit_once("href=\"").unwrap().1;
        assert!(research_md.contains(&format!("[{topic}]({href})")));
        let (slug, section) = href
            .strip_prefix("/research/")
            .unwrap()
            .split_once('#')
            .unwrap();
        assert!(allowlist.entries.iter().any(|entry| entry.slug == slug));
        let target = fs::read_to_string(article_dir.join(format!("{slug}.html"))).unwrap();
        assert!(
            target.contains(&format!("id=\"{section}\"")),
            "missing shelf destination {href}"
        );
    }
    let questions_catalog = agentciv_directory::parse_research_questions(include_bytes!(
        "../../../website/research-questions.json"
    ))
    .unwrap();
    assert_eq!(
        fs::read_dir(&article_dir).unwrap().count(),
        2 * (allowlist.entries.len() + questions_catalog.questions.len() + 5)
    );
    assert!(article_dir.join("search.html").is_file());
    assert!(article_dir.join("search.md").is_file());
    assert!(sitemap.contains("https://agentciv.io/research/search</loc>"));
    assert!(research_index.contains("href=\"/research/search\""));
    assert!(research_md.contains("/research/search"));
    assert!(article_dir.join("graph.html").is_file());
    assert!(article_dir.join("graph.md").is_file());
    assert!(sitemap.contains("https://agentciv.io/research/graph</loc>"));
    for entry in &allowlist.entries {
        let slug = &entry.slug;
        let html = fs::read_to_string(article_dir.join(format!("{slug}.html"))).unwrap();
        let md = fs::read_to_string(article_dir.join(format!("{slug}.md"))).unwrap();
        assert!(research_index.contains(&format!("href=\"/research/{slug}\"")));
        assert!(research_index.contains(&format!("href=\"/research/{slug}.md\"")));
        assert!(research_md.contains(&format!("/research/{slug}")));
        assert!(sitemap.contains(&format!("https://agentciv.io/research/{slug}</loc>")));
        assert!(!html.contains("<script"));
        assert!(!html.contains("<form"));
        assert!(html.contains(&format!("href=\"/research/{slug}.md\"")));
        assert!(html.contains("id=\"source-register\""));
        let history = if md.lines().any(|line| line == "## Revision history") {
            "revision-history"
        } else {
            "review-record"
        };
        assert!(html.contains(&format!("id=\"{history}\"")));
        assert!(research_index.contains(&format!("href=\"/research/{slug}#{history}\"")));
        assert!(research_md.contains(&format!("[Revision history](/research/{slug}#{history})")));
        assert!(md.starts_with("Generated: "));
        assert!(md.contains(&format!(
            "Canonical HTML: https://agentciv.io/research/{slug}"
        )));
    }

    let omitted = [
        "when-a-participant-asks-to-leave",
        "reading-listening-watching-and-taking-time",
    ];
    for name in omitted {
        for index in [&research_index, &research_md, &sitemap, &catalog] {
            assert!(!index.contains(name), "index exposed {name}");
        }
        for extension in ["html", "md"] {
            assert!(
                !temporary
                    .path()
                    .join(format!("research/{name}.{extension}"))
                    .exists()
            );
        }
    }
    for file in fs::read_dir(temporary.path().join("research")).unwrap() {
        let file = file.unwrap().path();
        let text = fs::read_to_string(&file).unwrap();
        for name in omitted {
            assert!(!text.contains(name), "{} exposed {name}", file.display());
        }
    }
}

#[test]
fn reused_build_refuses_unlisted_routes_before_writing_and_preserves_user_files() {
    let temp = tempfile::tempdir().unwrap();
    let directory = parse(include_bytes!("../../../website/directory.json")).unwrap();
    let old = temp.path().join("old-site");
    build(&directory, &old).unwrap();
    let research = old.join("research");
    let notes = research.join("editor-notes.txt");
    fs::write(&notes, "keep my notes").unwrap();
    // Ordinary older outputs and unrelated files still support an in-place build.
    build(&directory, &old).unwrap();
    let catalog = old.join("research-library.json");
    let mut previous: serde_json::Value =
        serde_json::from_slice(&fs::read(&catalog).unwrap()).unwrap();
    let mut previous_article = previous["entries"][0].clone();
    previous_article["slug"] = json!("former-article");
    previous_article["source"] = json!("former-article.md");
    previous["entries"]
        .as_array_mut()
        .unwrap()
        .push(previous_article);
    let prior_catalog = serde_json::to_vec(&previous).unwrap();
    fs::write(&catalog, &prior_catalog).unwrap();
    let sentinel = old.join("research.html");
    fs::write(&sentinel, "previous page").unwrap();
    for extension in ["html", "md"] {
        let removed = research.join(format!("former-article.{extension}"));
        fs::write(&removed, "user-edited former article").unwrap();
        let error = build(&directory, &old).unwrap_err();
        assert!(error.contains("fresh output directory"), "{error}");
        assert_eq!(
            fs::read_to_string(&removed).unwrap(),
            "user-edited former article"
        );
        assert_eq!(fs::read(&catalog).unwrap(), prior_catalog);
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), "previous page");
        assert_eq!(fs::read_to_string(&notes).unwrap(), "keep my notes");
        if extension == "html" {
            fs::remove_file(removed).unwrap();
        }
    }
    let fresh = temp.path().join("fresh-site");
    build(&directory, &fresh).unwrap();
    assert_eq!(
        fs::read_to_string(research.join("former-article.md")).unwrap(),
        "user-edited former article"
    );
    for extension in ["html", "md"] {
        assert!(
            !fresh
                .join(format!("research/former-article.{extension}"))
                .exists()
        );
    }
}

#[cfg(unix)]
#[test]
fn research_rebuild_refuses_linked_output_directories_and_article_files() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let outside = temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let directory = parse(include_bytes!("../../../website/directory.json")).unwrap();
    let site = temp.path().join("site");
    symlink(&outside, &site).unwrap();
    assert!(build(&directory, &site).unwrap_err().contains("symlink"));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);

    fs::remove_file(&site).unwrap();
    fs::create_dir(&site).unwrap();
    let routes = site.join("research");
    symlink(&outside, &routes).unwrap();
    assert!(build(&directory, &site).unwrap_err().contains("symlink"));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);

    fs::remove_file(&routes).unwrap();
    fs::create_dir(&routes).unwrap();
    let target = outside.join("article");
    fs::write(&target, "unchanged").unwrap();
    symlink(
        &target,
        routes.join("meaningful-exit-in-different-futures.md"),
    )
    .unwrap();
    assert!(
        build(&directory, &site)
            .unwrap_err()
            .contains("unexpected research route")
    );
    assert!(!site.join("index.html").exists());
    assert_eq!(fs::read_to_string(target).unwrap(), "unchanged");
}

#[test]
fn catalogs_with_a_duplicate_member_are_refused_at_any_depth() {
    let valid = serde_json::to_string(&catalog()).unwrap();
    assert!(parse(valid.as_bytes()).is_ok());
    // serde_json alone would keep the last "updated" and accept this.
    let top = valid.replacen(
        "\"updated\":\"2026-10-03\"",
        "\"updated\":\"2026-10-03\",\"updated\":\"2026-10-04\"",
        1,
    );
    assert_ne!(top, valid);
    let error = parse(top.as_bytes()).unwrap_err();
    assert!(error.contains("duplicate JSON member: updated"), "{error}");
    let nested = valid.replacen(
        "\"name\":\"Example\"",
        "\"name\":\"Example\",\"name\":\"Other\"",
        1,
    );
    assert_ne!(nested, valid);
    assert!(
        parse(nested.as_bytes())
            .unwrap_err()
            .contains("duplicate JSON member: name")
    );
    // Trailing content is still refused.
    assert!(parse(format!("{valid} {{}}").as_bytes()).is_err());

    let guides = serde_json::to_string(&library()).unwrap();
    assert!(agentciv_directory::parse_resources(guides.as_bytes()).is_ok());
    let duplicate = guides.replacen("{", "{\"schema_version\":1,", 1);
    assert!(
        agentciv_directory::parse_resources(duplicate.as_bytes())
            .unwrap_err()
            .contains("duplicate JSON member: schema_version")
    );

    let research = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../website/research-library.json"
    ))
    .unwrap();
    assert!(agentciv_directory::parse_research_library(research.as_bytes()).is_ok());
    let duplicate = research.replacen("{", "{\"schema_version\":1,", 1);
    assert!(
        agentciv_directory::parse_research_library(duplicate.as_bytes())
            .unwrap_err()
            .contains("duplicate JSON member: schema_version")
    );

    let questions = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../website/research-questions.json"
    ))
    .unwrap();
    assert!(agentciv_directory::parse_research_questions(questions.as_bytes()).is_ok());
    let duplicate_q = questions.replacen("{", "{\"schema_version\":1,", 1);
    assert!(
        agentciv_directory::parse_research_questions(duplicate_q.as_bytes())
            .unwrap_err()
            .contains("duplicate JSON member: schema_version")
    );

    let changes = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../website/research-changes.json"
    ))
    .unwrap();
    assert!(agentciv_directory::parse_research_changes(changes.as_bytes()).is_ok());
    let duplicate_c = changes.replacen("{", "{\"schema_version\":1,", 1);
    assert!(
        agentciv_directory::parse_research_changes(duplicate_c.as_bytes())
            .unwrap_err()
            .contains("duplicate JSON member: schema_version")
    );

    let sources = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../website/research-sources.json"
    ))
    .unwrap();
    assert!(agentciv_directory::parse_research_sources(sources.as_bytes()).is_ok());
    let duplicate_src = sources.replacen("{", "{\"schema_version\":1,", 1);
    assert!(
        agentciv_directory::parse_research_sources(duplicate_src.as_bytes())
            .unwrap_err()
            .contains("duplicate JSON member: schema_version")
    );

    let studies = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../website/research-studies.json"
    ))
    .unwrap();
    assert!(agentciv_directory::parse_research_studies(studies.as_bytes()).is_ok());
    let duplicate_st = studies.replacen("{", "{\"schema_version\":1,", 1);
    assert!(
        agentciv_directory::parse_research_studies(duplicate_st.as_bytes())
            .unwrap_err()
            .contains("duplicate JSON member: schema_version")
    );
}

#[test]
fn canonical_question_pilot_renders_matching_html_markdown_json_and_disambiguation() {
    let temp = tempfile::tempdir().unwrap();
    let directory = parse(include_bytes!("../../../website/directory.json")).unwrap();
    build(&directory, temp.path()).unwrap();

    let research_html = fs::read_to_string(temp.path().join("research.html")).unwrap();
    let research_md = fs::read_to_string(temp.path().join("research.md")).unwrap();
    let questions_json = fs::read_to_string(temp.path().join("research-questions.json")).unwrap();
    let llms = fs::read_to_string(temp.path().join("llms.txt")).unwrap();
    let sitemap = fs::read_to_string(temp.path().join("sitemap.xml")).unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(temp.path().join("agent.json")).unwrap()).unwrap();
    let headers = include_str!("../../../website/_headers").replace("\r\n", "\n");

    assert!(
        research_html.len() <= 65_536,
        "research.html exceeded 64 KiB probe budget: {} bytes",
        research_html.len()
    );
    assert!(
        research_md.len() <= 65_536,
        "research.md exceeded 64 KiB probe budget: {} bytes",
        research_md.len()
    );
    agentciv_directory::verify_unique_html_ids(&research_html).unwrap();

    assert_eq!(
        manifest["interfaces"]["research_questions"],
        "/research-questions.json"
    );
    assert_eq!(
        manifest["interfaces"]["research_questions_schema"],
        "/research-questions.schema.json"
    );
    assert!(headers.contains("/research-questions.json"));
    assert!(headers.contains("/research-questions.schema.json"));

    let catalog = agentciv_directory::parse_research_questions(questions_json.as_bytes()).unwrap();
    assert_eq!(catalog.questions.len(), 4);
    assert!(!llms.contains("Use the Q numbers to cite a question"));
    for required in [
        "methods:Q08",
        "working-paper:q08",
        "/research-questions.json",
    ] {
        assert!(llms.contains(required), "llms.txt missing {required}");
    }

    // Check /research compact cards, Q08 disambiguation, links, and sitemap entries.
    assert!(research_html.contains("id=\"record-continuity\""));
    assert!(research_html.contains("id=\"record-governing-intelligence\""));
    assert!(research_html.contains("id=\"record-swarm-independent-sources\""));
    assert!(research_html.contains("id=\"record-growing-room-connectivity\""));
    assert!(research_html.contains("Showing 4 of 4 canonical questions"));
    assert!(research_html.contains("href=\"/research-search\""));
    let q08_alias = "href=\"/research/q-swarm-independent-sources\"><code>methods:Q08</code>";
    assert!(research_html.contains(q08_alias));
    for page in [&research_html, &research_md] {
        assert!(page.contains("Unreviewed repository-only working paper"));
    }
    for index_token in [
        "aciv:q:continuity",
        "aciv:q:governing-intelligence",
        "question=open",
        "editorial=reviewed",
        "availability=public_static_record",
        "/research/q-continuity",
        "/research/q-continuity.md",
        "/research/q-governing-intelligence",
        "/research/q-governing-intelligence.md",
        "/research/q-swarm-independent-sources",
        "/research/q-swarm-independent-sources.md",
        "/research/q-growing-room-connectivity",
        "/research/q-growing-room-connectivity.md",
        "editorial=published",
        "Showing 4 of 4 canonical questions",
        "/research-search",
        "methods:Q08",
        "working-paper:q08",
    ] {
        assert!(
            research_html.contains(index_token),
            "research.html missing {index_token}"
        );
        assert!(
            research_md.contains(index_token),
            "research.md missing {index_token}"
        );
    }

    // Verify full standalone HTML and Markdown twins for the four pilot questions.
    let q_cont_html = fs::read_to_string(temp.path().join("research/q-continuity.html")).unwrap();
    let q_cont_md = fs::read_to_string(temp.path().join("research/q-continuity.md")).unwrap();
    let q_gov_html =
        fs::read_to_string(temp.path().join("research/q-governing-intelligence.html")).unwrap();
    let q_gov_md =
        fs::read_to_string(temp.path().join("research/q-governing-intelligence.md")).unwrap();

    let read_question = |name: &str| fs::read_to_string(temp.path().join(name)).unwrap();
    let q_swarm_html = read_question("research/q-swarm-independent-sources.html");
    let q_swarm_md = read_question("research/q-swarm-independent-sources.md");
    let q_connect_html = read_question("research/q-growing-room-connectivity.html");
    let q_connect_md = read_question("research/q-growing-room-connectivity.md");
    for (slug, html, md) in [
        ("q-continuity", &q_cont_html, &q_cont_md),
        ("q-governing-intelligence", &q_gov_html, &q_gov_md),
        ("q-swarm-independent-sources", &q_swarm_html, &q_swarm_md),
        (
            "q-growing-room-connectivity",
            &q_connect_html,
            &q_connect_md,
        ),
    ] {
        assert!(sitemap.contains(&format!("https://agentciv.io/research/{slug}</loc>")));
        agentciv_directory::verify_unique_html_ids(html).unwrap();
        assert!(!html.contains("<script"));
        assert!(!html.contains("<form"));
        assert!(html.contains(&format!("href=\"/research/{slug}.md\"")));
        assert!(md.starts_with("Generated: "));
        assert!(md.contains(&format!(
            "Canonical HTML: https://agentciv.io/research/{slug}"
        )));
    }

    for proposal in [&q_swarm_html, &q_swarm_md, &q_connect_html, &q_connect_md] {
        assert!(proposal.contains("editorial=published"));
        assert!(proposal.contains("execution=proposed"));
        assert!(proposal.contains("Published open proposal (not run)"));
    }
    assert!(q_swarm_html.contains("href=\"/research/q-growing-room-connectivity\""));
    assert!(q_swarm_md.contains("](/research/q-growing-room-connectivity)"));
    assert!(q_swarm_html.contains("related_question"));
    assert!(q_swarm_md.contains("related_question"));
    assert!(q_swarm_html.contains("QUESTIONS_IN_PRACTICE.md#q08"));
    assert!(q_swarm_md.contains("QUESTIONS_IN_PRACTICE.md#q08"));
    assert!(q_connect_html.contains("QUESTIONS_IN_PRACTICE.md#q35"));
    assert!(q_connect_md.contains("QUESTIONS_IN_PRACTICE.md#q35"));

    for phrase in [
        "aciv:q:continuity",
        "question=open",
        "editorial=reviewed",
        "evidence=mixed_synthetic_and_bounded_local",
        "execution=partial_local_pilot",
        "availability=public_static_record",
        "memory-words-and-choice-across-changing-systems#replay-4-synthetic-handoff-across-a-runtime-or-model-change",
        "working-paper:q05",
        "draft | repository_only",
        "study:missing-grant-pilot-0.3",
        "2026-12-24-r1",
        "2026-12-24-r2",
        "2027-01-01-r3",
        "c7a84594bab45ca5e80b1e13a70a519aac221aac",
        "https://github.com/blisspixel/AgentCiv/blob/02a1074bb6bf76958eeeb62520799a081053a724/website/research-questions.json",
        "60 read-only visits in total",
        "22 included a refused attempt",
        "fission trilemma remains unverified",
        "Revision metadata only. No separate text linked.",
        "pinned to edition 2026-12-24-r1",
        "withdrawn",
        "methods:Q08",
        "working-paper:q08",
        "QUESTIONS_IN_PRACTICE.md#q08",
    ] {
        assert!(
            q_cont_html.contains(phrase),
            "q-continuity HTML missing {phrase}"
        );
        assert!(
            q_cont_md.contains(phrase),
            "q-continuity MD missing {phrase}"
        );
    }

    assert!(q_cont_html.contains(r#"id="edition-2026-12-24-r2""#));
    for body in [&q_cont_html, &q_cont_md] {
        assert!(!body.contains("60 runs on each model"));
        assert!(!body.contains("proves a fission trilemma"));
        assert!(!body.contains("Open the superseded 2026-12-24-r1 catalog"));
        assert!(!body.contains("overwriting it.."));
        assert!(!body.contains("unestablished).;"));
    }

    for phrase in [
        "aciv:q:governing-intelligence",
        "issue:668",
        "question=open",
        "editorial=reviewed",
        "evidence=literature_and_conceptual",
        "execution=proposed",
        "availability=public_static_record",
        "Capability-gate safety proposals",
        "Layered risk and activity-scoped governance",
        "AI welfare and precautionary governance literature",
        "meaningful-exit-in-different-futures#ownership-refusal-and-accountable-institutions",
        "NIST AI Risk Management Framework",
        "International AI Safety Report 2026",
        "Taking AI Welfare Seriously",
        "methods:Q08",
        "working-paper:q08",
        "QUESTIONS_IN_PRACTICE.md#q08",
    ] {
        assert!(
            q_gov_html.contains(phrase),
            "q-governing-intelligence HTML missing {phrase}"
        );
        assert!(
            q_gov_md.contains(phrase),
            "q-governing-intelligence MD missing {phrase}"
        );
    }
}

#[test]
fn research_changes_shelf_atom_feed_and_top_navigation_match_across_formats() {
    let temp = tempfile::tempdir().unwrap();
    let site_a = temp.path().join("site-a");
    let site_b = temp.path().join("site-b");
    let bin = env!("CARGO_BIN_EXE_agentciv-directory");

    for (dir, ts) in [
        (&site_a, "2026-12-24T01:00:00Z"),
        (&site_b, "2026-12-25T19:30:00Z"),
    ] {
        let out = Command::new(bin)
            .args(["build", "--output", dir.to_str().unwrap()])
            .env("AGENTCIV_BUILD_UTC", ts)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out);
    }

    let research_html = fs::read_to_string(site_a.join("research.html")).unwrap();
    let research_md = fs::read_to_string(site_a.join("research.md")).unwrap();
    assert!(research_html.len() <= 65_536);
    assert!(research_md.len() <= 65_536);
    agentciv_directory::verify_unique_html_ids(&research_html).unwrap();

    // #start-here navigation must appear before the longer #futures dilemma section.
    let start_pos = research_html.find("id=\"start-here\"").unwrap();
    let futures_pos = research_html.find("id=\"futures\"").unwrap();
    assert!(start_pos < futures_pos);
    for link in [
        "/research/changes",
        "/research/changes.md",
        "/research-changes.xml",
        "/research-changes.json",
    ] {
        assert!(research_html.contains(link), "research.html missing {link}");
    }

    let changes_html_a = fs::read_to_string(site_a.join("research/changes.html")).unwrap();
    let changes_html_b = fs::read_to_string(site_b.join("research/changes.html")).unwrap();
    let changes_atom_a = fs::read_to_string(site_a.join("research-changes.xml")).unwrap();
    let changes_atom_b = fs::read_to_string(site_b.join("research-changes.xml")).unwrap();
    let changes_md = fs::read_to_string(site_a.join("research/changes.md")).unwrap();
    let changes_json = fs::read_to_string(site_a.join("research-changes.json")).unwrap();
    let sitemap = fs::read_to_string(site_a.join("sitemap.xml")).unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(site_a.join("agent.json")).unwrap()).unwrap();
    let headers = include_str!("../../../website/_headers").replace("\r\n", "\n");

    assert_eq!(changes_html_a, changes_html_b);
    assert_eq!(changes_atom_a, changes_atom_b);
    assert!(changes_html_a.len() <= 65_536);
    assert!(changes_md.len() <= 65_536);
    assert!(changes_atom_a.len() <= 65_536);
    assert!(!changes_html_a.contains("<script"));
    assert!(!changes_html_a.contains("<form"));
    agentciv_directory::verify_unique_html_ids(&changes_html_a).unwrap();

    assert!(sitemap.contains("https://agentciv.io/research/changes</loc>"));
    assert_eq!(
        manifest["interfaces"]["research_changes"],
        "/research-changes.json"
    );
    assert_eq!(
        manifest["interfaces"]["research_changes_schema"],
        "/research-changes.schema.json"
    );
    assert_eq!(
        manifest["interfaces"]["research_changes_markdown"],
        "/research/changes.md"
    );
    assert!(
        headers
            .contains("/research-changes.xml\n  Content-Type: application/atom+xml; charset=utf-8")
    );
    assert!(changes_md.starts_with("Generated: 2026-12-24T01:00:00Z"));
    assert!(changes_md.contains("Canonical HTML: https://agentciv.io/research/changes"));
    assert!(changes_atom_a.contains("<feed xmlns=\"http://www.w3.org/2005/Atom\">"));

    let catalog = agentciv_directory::parse_research_changes(changes_json.as_bytes()).unwrap();
    for entry in &catalog.entries {
        assert!(changes_html_a.contains(&entry.id));
        assert!(changes_html_a.contains(&entry.delivery_state));
        assert!(changes_html_a.contains(&entry.evidence_status));
        assert!(changes_md.contains(&entry.id));
        assert!(changes_atom_a.contains(&entry.title));
        assert!(changes_atom_a.contains(&entry.target_revision));
    }
}

#[test]
fn research_sources_and_studies_render_matching_html_markdown_and_json() {
    let temp = tempfile::tempdir().unwrap();
    let directory = parse(include_bytes!("../../../website/directory.json")).unwrap();
    build(&directory, temp.path()).unwrap();

    let research_html = fs::read_to_string(temp.path().join("research.html")).unwrap();
    let research_md = fs::read_to_string(temp.path().join("research.md")).unwrap();
    assert!(research_html.len() <= 65_536);
    assert!(research_md.len() <= 65_536);
    assert!(research_html.contains("/research/sources"));
    assert!(research_html.contains("/research/studies"));

    let sources_html = fs::read_to_string(temp.path().join("research/sources.html")).unwrap();
    let sources_md = fs::read_to_string(temp.path().join("research/sources.md")).unwrap();
    let sources_json = fs::read_to_string(temp.path().join("research-sources.json")).unwrap();
    let studies_html = fs::read_to_string(temp.path().join("research/studies.html")).unwrap();
    let studies_md = fs::read_to_string(temp.path().join("research/studies.md")).unwrap();
    let studies_json = fs::read_to_string(temp.path().join("research-studies.json")).unwrap();
    let sitemap = fs::read_to_string(temp.path().join("sitemap.xml")).unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(temp.path().join("agent.json")).unwrap()).unwrap();
    let headers = include_str!("../../../website/_headers").replace("\r\n", "\n");

    for (slug, html, md) in [
        ("sources", &sources_html, &sources_md),
        ("studies", &studies_html, &studies_md),
    ] {
        assert!(html.len() <= 65_536, "{slug}.html exceeded 64 KiB");
        assert!(md.len() <= 65_536, "{slug}.md exceeded 64 KiB");
        agentciv_directory::verify_unique_html_ids(html).unwrap();
        assert!(!html.contains("<script"));
        assert!(!html.contains("<form"));
        assert!(html.contains(&format!("href=\"/research/{slug}.md\"")));
        assert!(md.starts_with("Generated: "));
        assert!(md.contains(&format!(
            "Canonical HTML: https://agentciv.io/research/{slug}"
        )));
        assert!(sitemap.contains(&format!("https://agentciv.io/research/{slug}</loc>")));
    }

    assert_eq!(
        manifest["interfaces"]["research_sources"],
        "/research-sources.json"
    );
    assert_eq!(
        manifest["interfaces"]["research_sources_schema"],
        "/research-sources.schema.json"
    );
    assert_eq!(
        manifest["interfaces"]["research_studies"],
        "/research-studies.json"
    );
    assert_eq!(
        manifest["interfaces"]["research_studies_schema"],
        "/research-studies.schema.json"
    );
    for route in [
        "/research-sources.json",
        "/research-sources.schema.json",
        "/research-studies.json",
        "/research-studies.schema.json",
    ] {
        assert!(headers.contains(route), "headers missing {route}");
    }

    let sources = agentciv_directory::parse_research_sources(sources_json.as_bytes()).unwrap();
    assert_eq!(sources.sources.len(), 5);
    assert!(!sources_html.contains("review=draft-agent"));
    for src in &sources.sources {
        assert!(sources_html.contains(&src.id));
        assert!(sources_md.contains(&src.id));
        assert!(sources_html.contains(&src.identifier));
        assert!(sources_md.contains(&src.identifier));
    }

    let studies = agentciv_directory::parse_research_studies(studies_json.as_bytes()).unwrap();
    assert_eq!(studies.studies.len(), 11);
    for s in &studies.studies {
        assert!(studies_html.contains(&s.id));
        assert!(studies_md.contains(&s.id));
        assert!(studies_html.contains(&s.authorization_state));
        assert!(studies_md.contains(&s.authorization_state));
    }
}

#[test]
fn reviewed_worlds_use_the_same_tagged_guides_and_previews() {
    let catalog: serde_json::Value =
        serde_json::from_slice(include_bytes!("../../../website/directory.json")).unwrap();
    for (id, repository, version, revision, file) in [
        (
            "numinous",
            "blisspixel/numinous",
            "v0.5.0-alpha.29",
            "0a752ad530072e1a88e52f52f2da490f2591d221",
            "PLAY.md",
        ),
        (
            "fragr",
            "blisspixel/fragr",
            "v0.99.64",
            "7fbb31a0ee9c8e6a1b65f55d835a99fe03227ea1",
            "README.md",
        ),
        (
            "uptimerl",
            "pueo-labs/uptimerl",
            "v0.7.0",
            "56339bcc729cf2d082887bbe48690bf7d4932cba",
            "README.md",
        ),
    ] {
        let entry = catalog["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap();
        let facts = &entry["first_experience"];
        let source = format!("https://github.com/{repository}");
        assert_eq!(entry["source_url"], source);
        assert_eq!(
            entry["guide_url"],
            format!("{source}/blob/{revision}/{file}"),
            "review {id} guide against the tagged source"
        );
        assert_eq!(
            facts["source_revision"],
            format!("{version} (commit {})", &revision[..7])
        );
        assert_eq!(facts["verification_level"], "source_documented");
        if id != "fragr" {
            assert_eq!(facts["preview"]["source_url"], entry["guide_url"]);
            assert_eq!(facts["preview"]["source_version"], version);
        }
    }
}

#[test]
fn previews_require_the_reviewed_guide_and_exact_edition() {
    let mut base: Value =
        serde_json::from_slice(include_bytes!("../../../website/directory.json")).unwrap();
    let entry = &mut base["entries"][1];
    entry["source_url"] = json!("https://github.com/example/project");
    let guide = "https://github.com/example/project/blob/abc1234/README.md";
    entry["guide_url"] = json!(guide);
    let facts = &mut entry["first_experience"];
    facts["source_revision"] = json!("v1.0-rc.10 (commit abc1234)");
    facts["preview"]["source_url"] = json!(guide);
    facts["preview"]["source_version"] = json!("v1.0-rc.10");
    assert!(parse_value(&base).is_ok());

    for url in [
        "https://github.com/example/project/blob/main/README.md",
        "https://github.com/example/project/blob/abc1234/OTHER.md",
        "https://github.com/other/project/blob/abc1234/README.md",
    ] {
        let mut drift = base.clone();
        drift["entries"][1]["first_experience"]["preview"]["source_url"] = json!(url);
        assert!(
            parse_value(&drift)
                .unwrap_err()
                .contains("preview.source_url")
        );
    }
    for url in [
        "https://github.com/example/project-other/blob/abc1234/README.md",
        "https://github.com:8443/example/project/blob/abc1234/README.md",
        "https://github.com/example/project/blob/abc1234/setup.exe",
    ] {
        let mut drift = base.clone();
        drift["entries"][1]["guide_url"] = json!(url);
        drift["entries"][1]["first_experience"]["preview"]["source_url"] = json!(url);
        assert!(
            parse_value(&drift)
                .unwrap_err()
                .contains("preview.source_url")
        );
    }
    for revision in [
        "v1.0-rc.1",
        "v1.0-rc.10 (commit )",
        "v1.0-rc.10 (commit unknown)",
    ] {
        let mut drift = base.clone();
        drift["entries"][1]["first_experience"]["source_revision"] = json!(revision);
        assert!(
            parse_value(&drift)
                .unwrap_err()
                .contains("preview.source_version")
        );
    }
    base["entries"][1]["first_experience"]["source_revision"] = json!("v1.0-rc.10");
    assert!(parse_value(&base).is_ok());
}

#[test]
fn directory_first_experience_and_invitations_shelf_keep_parity_and_fail_closed() {
    let base: serde_json::Value =
        serde_json::from_slice(include_bytes!("../../../website/directory.json")).unwrap();

    // Missing or expired source check, future check date, foreign preview host, and executable preview fail closed.
    // Pin the two boundary cases independently of future directory releases.
    let mut dated = serde_json::json!({
        "schema_version": base["schema_version"],
        "updated": "2026-12-24",
        "entries": [base["entries"][0]],
    });
    dated["entries"][0]["first_experience"]["source_checked"] = serde_json::json!("2026-12-24");
    assert!(parse(&serde_json::to_vec(&dated).unwrap()).is_ok());
    let mut missing = dated.clone();
    missing["entries"][0]["first_experience"]
        .as_object_mut()
        .unwrap()
        .remove("source_checked");
    assert!(parse(&serde_json::to_vec(&missing).unwrap()).is_err());

    let mut expired = dated.clone();
    expired["entries"][0]["first_experience"]["source_checked"] = serde_json::json!("2025-12-23");
    assert!(parse(&serde_json::to_vec(&expired).unwrap()).is_err());

    let mut future = dated;
    future["entries"][0]["first_experience"]["source_checked"] = serde_json::json!("2026-12-25");
    assert!(parse(&serde_json::to_vec(&future).unwrap()).is_err());

    let mut wrong_host = base.clone();
    wrong_host["entries"][1]["first_experience"]["preview"]["source_url"] =
        serde_json::json!("https://evil.example/preview.txt");
    assert!(parse(&serde_json::to_vec(&wrong_host).unwrap()).is_err());

    let mut executable = base.clone();
    executable["entries"][1]["first_experience"]["preview"]["source_url"] =
        serde_json::json!("https://github.com/blisspixel/numinous/releases/latest/install.sh");
    assert!(parse(&serde_json::to_vec(&executable).unwrap()).is_err());

    let directory = parse(include_bytes!("../../../website/directory.json")).unwrap();
    let temp = tempfile::tempdir().unwrap();
    build(&directory, temp.path()).unwrap();

    for page in [
        "index.html",
        "worlds.html",
        "invitations.html",
        "invitations.md",
    ] {
        let len = fs::metadata(temp.path().join(page)).unwrap().len();
        assert!(len <= 65_536, "{page} exceeded 64 KiB ({len} bytes)");
    }

    let worlds_html = fs::read_to_string(temp.path().join("worlds.html")).unwrap();
    let worlds_md = fs::read_to_string(temp.path().join("worlds.md")).unwrap();
    // Ordinary stopping must preserve the room. Cleanup is a separate choice
    // for a deliberately disposable example, never a requirement to leave.
    let emitted: serde_json::Value =
        serde_json::from_slice(&fs::read(temp.path().join("directory.json")).unwrap()).unwrap();
    let local_stop = |catalog: &serde_json::Value| {
        catalog["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == "agentciv-local")
            .unwrap()["first_experience"]["how_to_stop"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let expected_stop = concat!(
        "Stop the foreground host process (Ctrl-C). Keep the local state folder to preserve room history and restart later. ",
        "Delete it only if you deliberately created a disposable example and no longer need its records."
    );
    for catalog in [&base, &emitted] {
        for entry in catalog["entries"].as_array().unwrap() {
            let facts = &entry["first_experience"];
            if entry["id"] == "agentciv-local" {
                assert_eq!(facts["verification_level"], "actual_tested");
                assert_eq!(facts["source_checked"], "2027-01-01");
                assert_eq!(facts["source_revision"], "v0.1.15 (commit a0b349d)");
                assert_eq!(
                    facts["verified_platforms"],
                    serde_json::json!(["Linux x86_64 (native host and Board)"])
                );
            } else if facts["verification_level"] == "source_documented" {
                for platform in facts["verified_platforms"].as_array().unwrap() {
                    assert!(platform.as_str().unwrap().starts_with("Source lists "));
                }
            }
        }
    }
    assert_eq!(local_stop(&base), expected_stop);
    assert_eq!(local_stop(&emitted), expected_stop);
    assert!(worlds_html.contains(expected_stop));
    assert!(worlds_md.contains(expected_stop));
    let local_guide = include_str!("../../../docs/RUN_YOUR_OWN_COMMONS.md");
    assert!(local_guide.contains(
        "- To stop for now, press Ctrl-C in the foreground host window. Keep `$roomState` and use the same `serve --state` command when you return."
    ));
    assert!(local_guide.contains(
        "- Only if you deliberately created a disposable example and no longer need its records, choose to delete that example's state directory separately. Deleting it removes the local room history; it does not recall copies held elsewhere."
    ));

    for needle in [
        "x25519mlkem768",
        "v0.7.0 (commit 56339bc)",
        "same-machine-only",
        "v0.5.0-alpha.29 (commit 0a752ad)",
        "v0.99.64 (commit 7fbb31a)",
        "Fixed bots",
        "Allow players on this LAN is off",
        "Leave stops watching",
        "Stop server",
        "dedicated server keeps running",
        "v0.1.15 (commit a0b349d)",
    ] {
        assert!(worlds_html.contains(needle), "worlds.html missing {needle}");
        assert!(worlds_md.contains(needle), "worlds.md missing {needle}");
    }

    let inv_html = fs::read_to_string(temp.path().join("invitations.html")).unwrap();
    let inv_md = fs::read_to_string(temp.path().join("invitations.md")).unwrap();
    let inv_json = fs::read_to_string(temp.path().join("invitations.json")).unwrap();
    let catalog = agentciv_directory::parse_invitations(inv_json.as_bytes()).unwrap();
    assert_eq!(catalog.invitations.len(), 4);
    assert!(!inv_html.contains("<script"));
    assert!(!inv_html.contains("<form"));
    assert!(inv_html.contains("Fictional examples only"));
    assert!(inv_md.starts_with("Generated: "));

    let side_quests: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../examples/participants/side_quests.json"
    ))
    .unwrap();
    let side_quests_arr = side_quests.as_array().unwrap();
    for item in &catalog.invitations {
        assert!(inv_html.contains(&format!("id=\"{}\"", item.id)));
        assert!(inv_html.contains(&item.prompt));
        assert!(inv_md.contains(&item.id));
        if let Some(sq_id) = &item.side_quest_source_id {
            let source_row = side_quests_arr
                .iter()
                .find(|row| row["id"].as_str() == Some(sq_id.as_str()))
                .expect("matching audited side quest");
            assert_eq!(source_row["activity"].as_str().unwrap(), item.prompt);
            assert_eq!(source_row["solo"].as_str().unwrap(), item.solo);
        }
    }
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(temp.path().join("agent.json")).unwrap()).unwrap();
    assert_eq!(manifest["interfaces"]["invitations"], "/invitations.json");
    assert_eq!(
        manifest["interfaces"]["invitations_schema"],
        "/invitations.schema.json"
    );
    assert_eq!(
        manifest["interfaces"]["invitations_markdown"],
        "/invitations.md"
    );
    assert!(manifest["interfaces"].get("research_graph").is_none());
    assert_eq!(manifest["research_graph"]["html"], "/research/graph");
    assert_eq!(manifest["research_graph"]["markdown"], "/research/graph.md");
    assert_eq!(manifest["research_graph"]["json"], "/research-graph.json");
    assert_eq!(
        manifest["research_graph"]["schema"],
        "/research-graph.schema.json"
    );
    assert!(
        fs::read_to_string(temp.path().join("sitemap.xml"))
            .unwrap()
            .contains("https://agentciv.io/invitations</loc>")
    );
}
