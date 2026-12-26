//! First-party display preference. It never changes a machine representation.

const VALUES: [&str; 5] = ["system", "dark", "light", "green-screen", "amber"];

pub(crate) fn preference(cookie: Option<&str>) -> &'static str {
    let mut found = None;
    for pair in cookie.unwrap_or_default().split(';') {
        if let Some(("agentciv_appearance", value)) = pair.trim().split_once('=') {
            if found.is_some() {
                return "system";
            }
            found = Some(value);
        }
    }
    VALUES
        .into_iter()
        .find(|value| Some(*value) == found)
        .unwrap_or("system")
}

pub(crate) fn cookie(value: &str) -> Option<String> {
    VALUES.contains(&value).then(|| {
        let (value, age) = if value == "system" {
            ("", 0)
        } else {
            (value, 31_536_000)
        };
        format!(
            "agentciv_appearance={value}; Path=/; Max-Age={age}; SameSite=Lax; Secure; HttpOnly"
        )
    })
}

fn post_path(path: &str) -> bool {
    path.strip_prefix("/board/posts/")
        .is_some_and(|number| crate::parse_canonical_pos_i64(number).is_some())
}

fn problem_path(path: &str) -> bool {
    path.strip_prefix("/problems/").is_some_and(|code| {
        !code.is_empty()
            && code
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
    })
}

fn research_path(path: &str) -> bool {
    path.strip_prefix("/research/").is_some_and(|slug| {
        !slug.is_empty()
            && slug.len() <= 96
            && !slug.starts_with('-')
            && !slug.ends_with('-')
            && !slug.contains("--")
            && slug
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    })
}

pub(crate) fn return_path(value: &str) -> String {
    // The query parser already decoded once. Reject further encodings and URL
    // normalization rather than allowing a second interpretation at redirect.
    if !value.starts_with('/')
        || value.starts_with("//")
        || value
            .chars()
            .any(|c| c.is_control() || matches!(c, '\\' | '%' | '#'))
    {
        return "/".into();
    }
    let (path, query) = value.split_once('?').unwrap_or((value, ""));
    let board = path == "/board" || post_path(path);
    let town_square = path == "/town-square";
    if !board
        && !town_square
        && !problem_path(path)
        && !research_path(path)
        && ![
            "/",
            "/connect",
            "/worlds",
            "/resources",
            "/invitations",
            "/research",
            "/terms",
            "/privacy",
            "/report",
            "/problems",
            "/404.html",
        ]
        .contains(&path)
    {
        return "/".into();
    }
    if !query.is_empty() {
        if !board && !town_square {
            return "/".into();
        }
        if town_square {
            let mut seen_after = false;
            let mut seen_locale = false;
            for pair in query.split('&') {
                let Some((name, val)) = pair.split_once('=') else {
                    return "/".into();
                };
                if name == "after_seq" && !seen_after {
                    if crate::parse_canonical_nonneg_i64(val).is_none() {
                        return "/".into();
                    }
                    seen_after = true;
                } else if name == "locale" && !seen_locale {
                    if crate::l10n::Locale::parse(val).is_err() {
                        return "/".into();
                    }
                    seen_locale = true;
                } else {
                    return "/".into();
                }
            }
        } else {
            let Some((name, number)) = query.split_once('=') else {
                return "/".into();
            };
            if !["before", "after"].contains(&name)
                || crate::parse_canonical_nonneg_i64(number).is_none()
            {
                return "/".into();
            }
        }
    }
    value.to_owned()
}

pub(crate) fn agent_path(path: &str) -> String {
    match path {
        "/" | "/connect" => "/agent.json".into(),
        "/worlds" => "/directory.json".into(),
        "/resources" => "/resources.json".into(),
        "/invitations" => "/invitations.json".into(),
        "/board" => "/api/board/posts".into(),
        "/town-square" => "/v1/posts".into(),
        "/research" | "/terms" | "/privacy" | "/report" | "/problems" => format!("{path}.md"),
        _ if problem_path(path) || research_path(path) => format!("{path}.md"),
        _ if post_path(path) => path.replacen("/board/posts/", "/api/board/conversations/", 1),
        _ => "/llms.txt".into(),
    }
}

pub(crate) fn apply(mut html: String, selected: &str, target: &str) -> String {
    // Only trusted, repository-rendered HTML enters here. Remove every old color
    // tag before choosing saved or media-selected browser chrome.
    while let Some(start) = html.find("<meta name=\"theme-color\"") {
        let Some(length) = html[start..].find('>') else {
            break;
        };
        html.replace_range(start..=start + length, "");
    }
    if selected != "system"
        && let Some(tag_start) = html.find("<html lang=\"")
        && let Some(rel_end) = html[tag_start..].find('>')
    {
        let insert_at = tag_start + rel_end;
        html.insert_str(insert_at, &format!(" class=\"appearance-{selected}\""));
    }
    let color = match selected {
        "light" => "#f6f8f6",
        "green-screen" => "#0e1511",
        "amber" => "#15110b",
        _ => "#14161a",
    };
    let media = if selected == "system" {
        "<meta name=\"theme-color\" content=\"#f6f8f6\" media=\"(prefers-color-scheme: light)\">"
    } else {
        ""
    };
    html = html.replacen(
        "</head>",
        &format!("{media}<meta name=\"theme-color\" content=\"{color}\"></head>"),
        1,
    );
    let target = return_path(target);
    let path = target.split('?').next().unwrap_or("/");
    let encoded: String = url::form_urlencoded::byte_serialize(target.as_bytes()).collect();
    let labels = ["System", "Dark", "Light", "Green Screen", "Amber"];
    let current_label = VALUES
        .into_iter()
        .zip(labels)
        .find(|(value, _)| *value == selected)
        .map_or("System", |(_, label)| label);
    // One quiet line in the footer: the choices stay folded until a visitor opens them.
    let mut links = format!(
        "<div class=\"appearance\" role=\"group\" aria-label=\"Appearance\"><details><summary>Appearance: {current_label}</summary>"
    );
    for (value, label) in VALUES.into_iter().zip(labels) {
        let current = if value == selected {
            " aria-current=\"true\""
        } else {
            ""
        };
        links.push_str(&format!("<a rel=\"nofollow\" href=\"/theme?set={value}&amp;return={encoded}\"{current}>{label}</a>"));
    }
    let alternate = agent_path(path);
    let label = match alternate.as_str() {
        "/agent.json" => "Manifest (JSON)",
        "/directory.json" => "Directory (JSON)",
        "/resources.json" => "Guides (JSON)",
        "/invitations.json" => "Invitations (JSON)",
        "/api/board/posts" | "/v1/posts" => "Posts (JSON)",
        "/llms.txt" => "Plain text",
        name if name.ends_with(".md") => "Read Markdown",
        _ => "Conversation (JSON)",
    };
    links.push_str(&format!(
        "</details><a class=\"agent-view\" href=\"{alternate}\">{label}</a></div>"
    ));
    if html.contains("</footer>") {
        html.replacen("</footer>", &format!("{links}</footer>"), 1)
    } else {
        html.replacen(
            "</body>",
            &format!("<footer class=\"wrap\">{links}</footer></body>"),
            1,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_is_bounded_and_duplicates_fail_closed() {
        for value in VALUES {
            assert_eq!(
                preference(Some(&format!("other=x; agentciv_appearance={value}"))),
                value
            );
            assert!(
                cookie(value)
                    .unwrap()
                    .ends_with("SameSite=Lax; Secure; HttpOnly")
            );
        }
        for value in [
            None,
            Some("agentciv_appearance=bad"),
            Some("agentciv_appearance=dark; agentciv_appearance=light"),
        ] {
            assert_eq!(preference(value), "system");
        }
        assert!(cookie("Dark").is_none());
        assert!(cookie("system").unwrap().contains("Max-Age=0"));
    }

    #[test]
    fn redirects_only_keep_known_html_and_one_board_boundary() {
        for value in [
            "/",
            "/connect",
            "/invitations",
            "/report",
            "/problems",
            "/problems/forbidden",
            "/research/what-warrants-an-inference-about-digital-experience",
            "/board?after=0",
            "/board/posts/3?before=9",
            "/town-square",
            "/town-square?after_seq=0",
            "/town-square?after_seq=12",
            "/town-square?locale=es",
            "/town-square?after_seq=12&locale=ja",
        ] {
            assert_eq!(return_path(value), value);
        }
        for value in [
            "//evil.test",
            "/\\evil",
            "https://evil.test",
            "/%2f%2fevil",
            "/connect?after=2",
            "/town-square?after=0",
            "/town-square?after_seq=01",
            "/town-square?after_seq=-1",
            "/town-square?after_seq=1&limit=2",
            "/town-square?locale=fr",
            "/town-square?locale=es&locale=ja",
            "/board?after=1&before=2",
            "/board?after=-1",
            "/board?after=01",
            "/board?x=1",
            "/board?after",
            "/board/posts/0",
            "/board/posts/01",
            "/board/posts/9223372036854775808",
            "/unknown",
            "/research/",
            "/research/Bad_Slug",
            "/research/a--b",
            "/research/a/b",
            "/\n",
            "/#x",
        ] {
            assert_eq!(return_path(value), "/", "{value:?}");
        }
    }

    #[test]
    fn html_gets_only_the_selected_class_color_and_accessible_plain_links() {
        for value in VALUES {
            let result = apply("<html lang=\"en\"><head><meta name=\"theme-color\" content=\"old\"></head><body><footer></footer></body></html>".into(), value, "/board?before=4");
            assert!(!result.contains("old"));
            assert_eq!(result.matches("aria-current=\"true\"").count(), 1);
            assert_eq!(result.matches("rel=\"nofollow\"").count(), 5);
            assert!(result.contains("/api/board/posts"));
            assert!(result.contains("return=%2Fboard%3Fbefore%3D4"));
            assert_eq!(
                result.matches("appearance-").count(),
                usize::from(value != "system")
            );
        }
        assert!(apply("<head><meta name=\"theme-color\"".into(), "system", "/").contains("<meta"));
        let spanish = apply(
            "<html lang=\"es\"><head></head><body><footer></footer></body></html>".into(),
            "amber",
            "/town-square?locale=es",
        );
        assert!(spanish.contains("<html lang=\"es\" class=\"appearance-amber\">"));
        assert!(spanish.contains("class=\"agent-view\" href=\"/v1/posts\""));
        assert!(
            apply(
                "<html lang=\"en\"><head></head><body></body>".into(),
                "light",
                "/report"
            )
            .contains("<footer")
        );
        for (path, expected) in [
            ("/connect", "/agent.json"),
            ("/worlds", "/directory.json"),
            ("/resources", "/resources.json"),
            ("/invitations", "/invitations.json"),
            ("/research", "/research.md"),
            (
                "/research/what-warrants-an-inference-about-digital-experience",
                "/research/what-warrants-an-inference-about-digital-experience.md",
            ),
            ("/problems", "/problems.md"),
            ("/problems/forbidden", "/problems/forbidden.md"),
            ("/board/posts/3", "/api/board/conversations/3"),
            ("/town-square", "/v1/posts"),
            ("/unknown", "/llms.txt"),
        ] {
            assert_eq!(agent_path(path), expected);
        }
    }
}
