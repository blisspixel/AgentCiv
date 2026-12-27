//! Static agent views. Catalog prose is data, never Markdown instructions.

use crate::{Directory, Library};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub(super) fn metadata(utc: &str, revision: &str) -> Result<String, String> {
    if !utc.ends_with('Z') || OffsetDateTime::parse(utc, &Rfc3339).is_err() {
        return Err("AGENTCIV_BUILD_UTC must be an ISO 8601 UTC timestamp ending in Z".into());
    }
    if revision != "unrecorded-development"
        && !(revision.len() == 40 && revision.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err("AGENTCIV_SOURCE_REVISION must be a full source commit".into());
    }
    Ok(format!("Generated: {utc}; source commit: {revision}\n\n"))
}

pub(super) fn current_build_utc() -> Result<String, String> {
    let utc = std::env::var("AGENTCIV_BUILD_UTC").unwrap_or_else(|_| {
        OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .expect("UTC time is representable")
    });
    if !utc.ends_with('Z') || OffsetDateTime::parse(&utc, &Rfc3339).is_err() {
        return Err("AGENTCIV_BUILD_UTC must be an ISO 8601 UTC timestamp ending in Z".into());
    }
    Ok(utc)
}

pub(super) fn current_metadata_for(utc: &str) -> Result<String, String> {
    metadata(utc, &source_revision())
}

pub(super) fn source_revision() -> String {
    std::env::var("AGENTCIV_SOURCE_REVISION")
        .or_else(|_| std::env::var("GITHUB_SHA"))
        .unwrap_or_else(|_| "unrecorded-development".into())
}

pub(crate) fn text(value: &str) -> String {
    let mut result = String::new();
    for character in value.chars() {
        match character {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '|' => result.push_str("&#124;"),
            c if c.is_whitespace() || c.is_control() => result.push(' '),
            c if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '!') => {
                result.push('\\');
                result.push(c);
            }
            c => result.push(c),
        }
    }
    result
}

fn link(label: &str, url: &str) -> String {
    let url = url::Url::parse(url)
        .expect("validated catalog URL")
        .to_string()
        .replace('\\', "%5C")
        .replace('<', "%3C")
        .replace('>', "%3E")
        .replace('(', "%28")
        .replace(')', "%29")
        .replace('|', "%7C");
    format!("[{}](<{url}>)", text(label))
}

fn find_tag_close(html: &str, tag_name: &str) -> Option<usize> {
    let open = format!("<{tag_name}");
    let close = format!("</{tag_name}>");
    let mut depth = 0usize;
    let mut pos = 0usize;
    while pos < html.len() {
        let rest = &html[pos..];
        let next_open = rest.find(&open).and_then(|rel| {
            let after = rest.as_bytes().get(rel + open.len()).copied();
            matches!(after, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'/')).then_some(rel)
        });
        let next_close = rest.find(&close);
        match (next_open, next_close) {
            (_, None) => return None,
            (Some(o), Some(c)) if o < c => {
                depth += 1;
                pos += o + open.len();
            }
            (_, Some(c)) => {
                if depth == 0 {
                    return Some(pos + c);
                }
                depth -= 1;
                pos += c + close.len();
            }
        }
    }
    None
}

fn strip_blocks(html: &str, open_prefix: &str, close_tag: &str) -> String {
    let tag_name = close_tag
        .strip_prefix("</")
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or("");
    let mut output = String::with_capacity(html.len());
    let mut remaining = html;
    while let Some(start) = remaining.find(open_prefix) {
        output.push_str(&remaining[..start]);
        let after_prefix = &remaining[start + open_prefix.len()..];
        let Some(open_end) = after_prefix.find('>') else {
            output.push_str(&remaining[start..]);
            return output;
        };
        let inside = &after_prefix[open_end + 1..];
        if let Some(end) = find_tag_close(inside, tag_name) {
            remaining = &inside[end + close_tag.len()..];
        } else {
            output.push_str(&remaining[start..]);
            return output;
        }
    }
    output.push_str(remaining);
    output
}

fn unwrap_same_page_anchors(html: &str) -> String {
    let mut output = String::with_capacity(html.len());
    let mut remaining = html;
    while let Some(start) = remaining.find("<a ") {
        let after = &remaining[start..];
        let Some(tag_end) = after.find('>') else {
            output.push_str(remaining);
            return output;
        };
        let open_tag = &after[..=tag_end];
        if !open_tag.contains("href=\"#") {
            output.push_str(&remaining[..start + tag_end + 1]);
            remaining = &after[tag_end + 1..];
            continue;
        }
        let inside = &after[tag_end + 1..];
        let Some(close) = inside.find("</a>") else {
            output.push_str(remaining);
            return output;
        };
        output.push_str(&remaining[..start]);
        output.push_str(&inside[..close]);
        remaining = &inside[close + 4..];
    }
    output.push_str(remaining);
    output
}

fn next_dl_item(cursor: &str) -> Option<(bool, &str, &str)> {
    let find_tag = |tag: &str| -> Option<(usize, usize)> {
        let mut offset = 0usize;
        let prefix = format!("<{tag}");
        while let Some(rel) = cursor[offset..].find(&prefix) {
            let start = offset + rel;
            let after = cursor.as_bytes().get(start + prefix.len()).copied();
            if matches!(after, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r')) {
                let open_end = cursor[start..].find('>')?;
                return Some((start, start + open_end + 1));
            }
            offset = start + prefix.len();
        }
        None
    };
    let dt = find_tag("dt");
    let dd = find_tag("dd");
    let (is_dt, body_start, close_tag) = match (dt, dd) {
        (Some((s1, b1)), Some((s2, b2))) => {
            if s1 < s2 {
                (true, b1, "</dt>")
            } else {
                (false, b2, "</dd>")
            }
        }
        (Some((_, b1)), None) => (true, b1, "</dt>"),
        (None, Some((_, b2))) => (false, b2, "</dd>"),
        (None, None) => return None,
    };
    let rest = &cursor[body_start..];
    let end = rest.find(close_tag)?;
    Some((is_dt, rest[..end].trim(), &rest[end + close_tag.len()..]))
}

fn convert_definition_lists(html: &str) -> String {
    let mut output = String::with_capacity(html.len());
    let mut remaining = html;
    while let Some(start) = remaining.find("<dl") {
        let after_prefix = &remaining[start + 3..];
        if !matches!(
            after_prefix.as_bytes().first().copied(),
            Some(b'>' | b' ' | b'\t' | b'\n' | b'\r')
        ) {
            output.push_str(&remaining[..start + 3]);
            remaining = after_prefix;
            continue;
        }
        let Some(open_end) = after_prefix.find('>') else {
            output.push_str(remaining);
            return output;
        };
        let after = &after_prefix[open_end + 1..];
        let Some(end) = after.find("</dl>") else {
            output.push_str(remaining);
            return output;
        };
        output.push_str(&remaining[..start]);
        let inner = &after[..end];
        let mut items: Vec<String> = Vec::new();
        let mut pending_terms: Vec<&str> = Vec::new();
        let mut last_terms: Vec<&str> = Vec::new();
        let mut cursor = inner;
        while let Some((is_dt, content, rest)) = next_dl_item(cursor) {
            cursor = rest;
            if is_dt {
                pending_terms.push(content);
            } else {
                if !pending_terms.is_empty() {
                    last_terms = std::mem::take(&mut pending_terms);
                }
                let desc = content.replace("</a><span>", "</a> <span>");
                if last_terms.is_empty() {
                    items.push(format!("<li>{desc}</li>"));
                } else {
                    items.push(format!("<li>{}: {desc}</li>", last_terms.join(" / ")));
                }
            }
        }
        for term in pending_terms {
            items.push(format!("<li>{term}</li>"));
        }
        if items.is_empty() {
            output.push_str(&remaining[start..start + 3 + open_end + 1 + end + 5]);
        } else {
            output.push_str("<ul>");
            for item in items {
                output.push_str(&item);
            }
            output.push_str("</ul>");
        }
        remaining = &after[end + 5..];
    }
    output.push_str(remaining);
    output
}

fn convert_action_links(html: &str) -> String {
    let mut output = String::with_capacity(html.len());
    let mut remaining = html;
    while let Some(start) = remaining.find("<div class=\"action-links\">") {
        output.push_str(&remaining[..start]);
        let after = &remaining[start + "<div class=\"action-links\">".len()..];
        let Some(end) = after.find("</div>") else {
            output.push_str(&remaining[start..]);
            return output;
        };
        let inner = &after[..end];
        output.push_str("<ul>");
        let mut cursor = inner;
        while let Some(a_start) = cursor.find("<a ") {
            let after_a = &cursor[a_start..];
            let Some(a_end) = after_a.find("</a>") else {
                break;
            };
            output.push_str("<li>");
            output.push_str(&after_a[..a_end + 4]);
            output.push_str("</li>");
            cursor = &after_a[a_end + 4..];
        }
        output.push_str("</ul>");
        remaining = &after[end + 6..];
    }
    output.push_str(remaining);
    output
}

fn normalize_article_html(main: &str) -> String {
    let cleaned = strip_blocks(main, "<div class=\"page-jumps\"", "</div>");
    let cleaned = strip_blocks(&cleaned, "<nav class=\"page-jumps\"", "</nav>");
    let cleaned = unwrap_same_page_anchors(&cleaned);
    let cleaned = convert_definition_lists(&cleaned);
    let cleaned = convert_action_links(&cleaned);
    cleaned
        .replace("<details>", "")
        .replace("</details>", "")
        .replace("<summary>", "<p>")
        .replace("</summary>", "</p>")
        .replace("</strong><span>", "</strong> <span>")
        .replace("</a><span>", "</a> <span>")
}

/// Only the trusted page main and marked footer credit are converted. Navigation and display controls
/// cannot drown out the article. A missing main is an authoring error.
pub(super) fn article(html: &str) -> Result<String, String> {
    let main = html
        .split_once("<main")
        .and_then(|(_, tail)| tail.split_once('>'))
        .and_then(|(_, tail)| tail.split_once("</main>"))
        .map(|(main, _)| main)
        .ok_or("readable HTML must contain a main element")?;
    let normalized = normalize_article_html(main);
    let mut body = format!("{}\n", html2md::parse_html(&normalized));
    if let Some((_, footer)) = html.split_once(" data-project-credit><p>") {
        let (credit, _) = footer.split_once("</p>").ok_or("unclosed project credit")?;
        body.push_str(&format!("\n{credit}\n"));
    }
    Ok(body)
}

pub(super) fn worlds(directory: &Directory, introduction: &str) -> String {
    let mut output = format!(
        "{introduction}\nupdated: {}\n\n| id | name | kind | availability | interfaces |\n| --- | --- | --- | --- | --- |\n",
        text(&directory.updated)
    );
    for entry in &directory.entries {
        let kind = serde_json::to_value(entry.kind).expect("enum");
        let availability = serde_json::to_value(entry.availability).expect("enum");
        let interfaces = entry
            .interfaces
            .iter()
            .map(|item| {
                serde_json::to_value(item)
                    .expect("enum")
                    .as_str()
                    .expect("string")
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join(", ");
        output.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            text(&entry.id),
            text(&entry.name),
            kind.as_str().expect("string"),
            availability.as_str().expect("string"),
            text(&interfaces)
        ));
    }
    for entry in &directory.entries {
        output.push_str(&format!(
            "\n## {}\n\nsummary\n: {}\n\nnotes\n: {}\n\nsource_url\n: {}\n\nguide_url\n: {}\n",
            text(&entry.id),
            text(&entry.summary),
            text(&entry.notes),
            link("Source", &entry.source_url),
            link("Guide", &entry.guide_url)
        ));
        if let Some(server) = &entry.hosted {
            let access = serde_json::to_value(server.access).expect("enum");
            output.push_str(&format!("\nhosted.access\n: {}\n\nhosted.retention\n: {}\n\nhosted.operator_requested\n: {}\n",
                access.as_str().expect("string"), text(&server.retention), server.operator_requested));
        }
        for (name, value) in [
            ("listing_steward", &entry.listing_steward),
            ("discovery_url", &entry.discovery_url),
            ("join_url", &entry.join_url),
        ] {
            if let Some(value) = value {
                output.push_str(&format!(
                    "\n{name}\n: {}\n",
                    if name.ends_with("_url") {
                        link(name, value)
                    } else {
                        text(value)
                    }
                ));
            }
        }
        if let Some(fe) = &entry.first_experience {
            let entry_kinds = fe
                .entry_kinds
                .iter()
                .map(|kind| {
                    serde_json::to_value(kind)
                        .expect("enum")
                        .as_str()
                        .expect("string")
                        .to_owned()
                })
                .collect::<Vec<_>>()
                .join(", ");
            let level = serde_json::to_value(fe.verification_level).expect("enum");
            let platforms = fe
                .verified_platforms
                .iter()
                .map(|item| text(item))
                .collect::<Vec<_>>()
                .join("; ");
            output.push_str(&format!(
                "\nfirst_experience.entry_kinds\n: {}\n\nfirst_experience.verified_platforms\n: {}\n\nfirst_experience.source_revision\n: {}\n\nfirst_experience.source_checked\n: {}\n\nfirst_experience.verification_level\n: {}\n\nfirst_experience.requirements.network\n: {}\n\nfirst_experience.requirements.account\n: {}\n\nfirst_experience.requirements.model\n: {}\n\nfirst_experience.first_minute\n: {}\n\nfirst_experience.how_to_stop\n: {}\n",
                text(&entry_kinds),
                platforms,
                text(&fe.source_revision),
                text(&fe.source_checked),
                level.as_str().expect("string"),
                text(&fe.requirements.network),
                text(&fe.requirements.account),
                text(&fe.requirements.model),
                text(&fe.first_minute),
                text(&fe.how_to_stop),
            ));
            if let Some(preview) = &fe.preview {
                output.push_str(&format!(
                    "\nfirst_experience.preview.kind\n: {}\n\nfirst_experience.preview.alt\n: {}\n\nfirst_experience.preview.excerpt\n: {}\n\nfirst_experience.preview.source_version\n: {}\n\nfirst_experience.preview.source_url\n: {}\n",
                    text(&preview.kind),
                    text(&preview.alt),
                    text(&preview.excerpt),
                    text(&preview.source_version),
                    link("Preview source", &preview.source_url),
                ));
            }
        }
    }
    output
}

pub(super) fn resources(library: &Library, introduction: &str) -> String {
    let mut output = format!(
        "{introduction}\nupdated: {}\n\npurpose: {}\n\n| id | title | reviewed | url |\n| --- | --- | --- | --- |\n",
        text(&library.updated),
        text(&library.purpose)
    );
    for guide in &library.guides {
        let machine_url = guide.markdown_url.as_deref().unwrap_or(&guide.url);
        output.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            text(&guide.id),
            text(&guide.title),
            text(&guide.reviewed),
            link("Guide", machine_url)
        ));
    }
    for guide in &library.guides {
        output.push_str(&format!(
            "\n## {}\n\nsummary\n: {}\n\nlimitations\n: {}\n\ncopying\n: {}\n\nprerequisites\n",
            text(&guide.id),
            text(&guide.summary),
            text(&guide.limitations),
            text(&guide.copying)
        ));
        for prerequisite in &guide.prerequisites {
            output.push_str(&format!(": {}\n", text(prerequisite)));
        }
        if let Some(markdown_url) = &guide.markdown_url {
            output.push_str(&format!(
                "\nmarkdown_url\n: {}\n",
                link("Markdown", markdown_url)
            ));
        }
        output.push_str("\nsources\n");
        for source in &guide.sources {
            let source_url = source.markdown_url.as_deref().unwrap_or(&source.url);
            output.push_str(&format!(": {}\n", link(&source.title, source_url)));
        }
        output.push_str(&format!(
            "\nalternatives\n: {}\n\ncorrections\n: {}\n",
            guide
                .alternatives
                .iter()
                .map(|id| text(id))
                .collect::<Vec<_>>()
                .join(", "),
            link("Suggest a correction", &guide.corrections)
        ));
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_is_explicit_and_reproducible_without_git() {
        let revision = "a".repeat(40);
        assert_eq!(
            metadata("2026-10-18T00:00:00Z", &revision).unwrap(),
            format!("Generated: 2026-10-18T00:00:00Z; source commit: {revision}\n\n")
        );
        assert!(metadata("2026-10-18T00:00:00Z", "unrecorded-development").is_ok());
        for utc in [
            "2026-99-18T00:00:00Z",
            "2026-10-18T00:00:00+00:00",
            "yesterday",
        ] {
            assert!(metadata(utc, &revision).is_err());
        }
        assert!(metadata("2026-10-18T00:00:00Z", "main\ninjected").is_err());
    }

    #[test]
    fn trusted_articles_keep_prose_links_and_exclude_navigation() {
        assert_eq!(article("<nav>noise</nav><main class=\"x\"><h1>Title</h1><p>Text <a href=\"/worlds\">worlds</a>.</p></main>").unwrap(), "Title\n==========\n\nText [worlds](/worlds).\n");
        assert!(article("<p>missing</p>").is_err());
    }

    #[test]
    fn article_markdown_formats_dl_action_links_bold_counts_and_drops_same_page_anchors() {
        let html = concat!(
            "<main>",
            "<div class=\"page-jumps\"><a href=\"#read\">Start reading</a><a href=\"#endpoints\">Endpoints</a></div>",
            "<p><strong>0 public world hosts</strong><span>No public hosts yet.</span></p>",
            "<dl><dt>Service manifest</dt><dd><a href=\"/agent.json\">GET /agent.json</a><span>Machine-readable paths</span></dd></dl>",
            "<div class=\"action-links\"><a href=\"/worlds\">Explore worlds</a><a href=\"/board\">Read board</a></div>",
            "<p>Jump to <a href=\"#read\">reading</a>.</p>",
            "</main>"
        );
        let md = article(html).unwrap();
        assert!(!md.contains("(#read)"), "{md}");
        assert!(!md.contains("(#endpoints)"), "{md}");
        assert!(
            md.contains("**0 public world hosts** No public hosts yet."),
            "{md}"
        );
        assert!(
            md.contains(
                "* Service manifest: [GET /agent.json](/agent.json) Machine-readable paths"
            ),
            "{md}"
        );
        assert!(md.contains("* [Explore worlds](/worlds)"), "{md}");
        assert!(md.contains("* [Read board](/board)"), "{md}");
        assert!(md.contains("Jump to reading."), "{md}");
    }

    #[test]
    fn built_twins_share_the_rendered_sources_and_documented_labels() {
        let directory = crate::parse(include_bytes!("../../../website/directory.json")).unwrap();
        let output = tempfile::tempdir().unwrap();
        crate::build(&directory, output.path()).unwrap();
        for name in [
            "connect",
            "research",
            "terms",
            "privacy",
            "worlds",
            "resources",
        ] {
            let html = std::fs::read_to_string(output.path().join(format!("{name}.html"))).unwrap();
            let markdown =
                std::fs::read_to_string(output.path().join(format!("{name}.md"))).unwrap();
            assert!(html.contains(&format!(
                "<link rel=\"alternate\" type=\"text/markdown\" href=\"/{name}.md\">"
            )));
            let (header, content) = markdown.split_once("\n\n").unwrap();
            assert!(header.starts_with("Generated: "));
            assert!(!content.contains("{{"));
            if !["worlds", "resources"].contains(&name) {
                assert_eq!(content, article(&html).unwrap());
            }
        }
        let guide = include_str!("../../../website/README.md");
        for label in [
            "id",
            "name",
            "kind",
            "availability",
            "interfaces",
            "title",
            "reviewed",
            "url",
            "markdown_url",
            "updated",
            "purpose",
            "summary",
            "notes",
            "source_url",
            "guide_url",
            "listing_steward",
            "discovery_url",
            "join_url",
            "hosted.access",
            "hosted.retention",
            "hosted.operator_requested",
            "limitations",
            "copying",
            "prerequisites",
            "sources",
            "alternatives",
            "corrections",
        ] {
            assert!(guide.contains(label), "undocumented label {label}");
        }
    }

    #[test]
    fn catalogs_keep_every_entry_and_escape_structure_in_data() {
        let directory = crate::parse(include_bytes!("../../../website/directory.json")).unwrap();
        let worlds = worlds(&directory, "# Worlds");
        assert!(worlds.contains("| id | name | kind | availability | interfaces |"));
        for entry in &directory.entries {
            for value in [&entry.id, &entry.name, &entry.summary, &entry.notes] {
                assert!(worlds.contains(&text(value)));
            }
        }
        let mut library =
            crate::parse_resources(include_bytes!("../../../website/resources.json")).unwrap();
        let unsafe_text = "# heading\n| fake | [link](https://evil.test) <script>&";
        library.guides[0].title = unsafe_text.into();
        library.guides[0].limitations = unsafe_text.into();
        library.guides[0].sources[0].url = "https://example.org/(source)".into();
        library.guides[0].sources[0].markdown_url = Some("https://example.org/(raw-source)".into());
        let resources = resources(&library, "# Resources");
        assert!(!resources.contains("\n| fake"));
        assert!(!resources.contains("<script>"));
        assert!(!resources.contains("[link](https://evil.test)"));
        assert!(resources.contains("%28raw-source%29"));
        let destination = link(
            "source",
            "https://example.org/<x>)[fake](https://evil.test)|",
        );
        assert!(destination.contains("%3Cx%3E%29"));
        assert!(destination.contains("%7C"));
        assert_eq!(destination.matches('>').count(), 1);
        let escaped_backslash = link("source", "https://example.org/?x=\\");
        assert!(escaped_backslash.contains("%5C"));
        assert!(!escaped_backslash.contains("\\>"));
        for guide in &library.guides {
            for value in [
                &guide.id,
                &guide.title,
                &guide.reviewed,
                &guide.summary,
                &guide.limitations,
                &guide.copying,
            ] {
                assert!(resources.contains(&text(value)));
            }
        }
    }

    #[test]
    fn normalization_preserves_multi_dd_attributed_dl_attributed_anchors_and_nested_blocks() {
        let html = "<main><div class=\"page-jumps\"><div>nested</div>jump</div><a class=\"small-link\" href=\"#read\">Jump</a><dl class=\"meta\"><dt id=\"a\">T1</dt><dt>T2</dt><dd class=\"d\">One</dd><dd>Two</dd></dl><p>After</p></main>";
        let md = article(html).unwrap();
        assert!(!md.contains("nested"));
        assert!(!md.contains("jump"));
        assert!(md.contains("Jump"));
        assert!(!md.contains("(#read)"));
        assert!(md.contains("T1 / T2: One"));
        assert!(md.contains("T1 / T2: Two"));
        assert!(md.contains("After"));

        // Unclosed page-jumps block preserves remaining text instead of dropping it.
        let unclosed = "<main><div class=\"page-jumps\"><p>Keep me</p></main>";
        assert!(article(unclosed).unwrap().contains("Keep me"));
    }
}
