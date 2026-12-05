use super::*;

/// Answers from a script and records every query, so a test can show what was asked.
struct Scripted {
    answer: std::result::Result<Vec<u8>, FetchError>,
    asked: Vec<(String, String)>,
}

impl Scripted {
    fn answering(document: &Value) -> Self {
        Self {
            answer: Ok(document.to_string().into_bytes()),
            asked: Vec::new(),
        }
    }
}

impl WebFingerFetcher for Scripted {
    fn webfinger(
        &mut self,
        origin: &str,
        resource: &str,
        allowance: usize,
    ) -> std::result::Result<Vec<u8>, FetchError> {
        assert_eq!(allowance, MAX_WEBFINGER_BYTES);
        self.asked.push((origin.to_owned(), resource.to_owned()));
        self.answer.clone()
    }
}

const LOCAL: &str = "http://127.0.0.1:8788";
const PUBLIC: &str = "https://example.org";

fn config(value: &Value) -> Result<LocateConfig> {
    LocateConfig::parse(&value.to_string())
}

fn jrd(subject: &str, aliases: &[&str], rooms: &[&str]) -> Value {
    let links: Vec<Value> = rooms
        .iter()
        .map(|href| json!({"rel": "https://agentciv.io/rel/room", "href": href}))
        .collect();
    json!({"subject": subject, "aliases": aliases, "links": links})
}

#[test]
fn a_room_is_located_by_its_origin_and_nothing_else_is_contacted() {
    let config = config(&json!({"resource": LOCAL})).unwrap();
    let mut fetcher = Scripted::answering(&jrd(
        LOCAL,
        &["civ:local"],
        &[&format!("{LOCAL}/.well-known/agentciv")],
    ));
    let found = locate_with(&config, &mut fetcher).unwrap();
    assert_eq!(fetcher.asked, [(LOCAL.to_owned(), LOCAL.to_owned())]);
    assert_eq!(found["outcome"], "located");
    assert_eq!(found["room_origin"], LOCAL);
    assert_eq!(found["same_origin"], true);
    assert_eq!(found["resource_named"], true);
    assert_eq!(found["room_contacted"], false);
    assert_eq!(found["trust_changed"], false);
    assert_eq!(found["jrd_sha256"].as_str().unwrap().len(), 64);
}

#[test]
fn a_world_id_is_asked_only_where_the_operator_points() {
    let config = config(
        &json!({"resource": "civ:garden", "webfinger_origin": PUBLIC,
        "public_https": {"origins": [PUBLIC]}}),
    )
    .unwrap();
    let mut fetcher = Scripted::answering(&jrd(
        PUBLIC,
        &["civ:garden"],
        &["https://garden.example.org/.well-known/agentciv"],
    ));
    let found = locate_with(&config, &mut fetcher).unwrap();
    assert_eq!(
        fetcher.asked,
        [(PUBLIC.to_owned(), "civ:garden".to_owned())]
    );
    assert_eq!(found["room_origin"], "https://garden.example.org");
    assert_eq!(found["same_origin"], false);
    assert_eq!(found["resource_named"], true);
    // A delegated room is reported, not added to any policy: it is still not contacted.
    assert!(!config.public_https.permits("https://garden.example.org"));

    let mut unnamed = Scripted::answering(&jrd(
        PUBLIC,
        &[],
        &["https://garden.example.org/.well-known/agentciv"],
    ));
    let found = locate_with(&config, &mut unnamed).unwrap();
    assert_eq!(found["resource_named"], false);
}

#[test]
fn operator_input_that_would_widen_contact_is_refused_before_any_query() {
    for refused in [
        json!({"resource": "civ:garden"}),
        json!({"resource": "acct:someone@example.org"}),
        json!({"resource": "agent:writer", "webfinger_origin": LOCAL}),
        json!({"resource": "http://localhost:8788"}),
        json!({"resource": "http://127.0.0.1:8788/"}),
        json!({"resource": PUBLIC}),
        json!({"resource": PUBLIC, "public_https": {"origins": ["https://other.example.org"]}}),
        json!({"resource": "civ:garden", "webfinger_origin": "https://10.0.0.1"}),
        json!({"resource": LOCAL, "webfinger_origin": "http://127.0.0.1:9"}),
        json!({"resource": LOCAL, "budgets": {"seconds": 0}}),
        json!({"resource": LOCAL, "unknown": true}),
    ] {
        assert!(
            matches!(config(&refused), Err(Error::Configuration)),
            "{refused}"
        );
    }
    assert!(matches!(
        LocateConfig::parse("{\"resource\":\"a\",\"resource\":\"b\"}"),
        Err(Error::InvalidJson)
    ));
    assert!(matches!(
        LocateConfig::parse(&" ".repeat(MAX_LOCATE_CONFIG_BYTES + 1)),
        Err(Error::InputLimit)
    ));
    // The same resource under any public origin when the operator allows any.
    let any = config(&json!({"resource": PUBLIC, "public_https": {"any_public_origin": true}}));
    assert!(any.is_ok());
    let same = config(&json!({"resource": LOCAL, "webfinger_origin": LOCAL}));
    assert!(same.is_ok());
}

#[test]
fn every_unusable_answer_is_reported_with_its_own_code() {
    let local = config(&json!({"resource": LOCAL})).unwrap();
    let room = format!("{LOCAL}/.well-known/agentciv");
    let cases: Vec<(std::result::Result<Vec<u8>, FetchError>, &str)> = vec![
        (Err(FetchError::Redirect), "redirect_refused"),
        (Err(FetchError::ContentType), "invalid_content_type"),
        (Ok(vec![0xff]), "invalid_utf8"),
        (Ok(b"{".to_vec()), "invalid_jrd"),
        (
            Ok(
                json!({"subject": LOCAL, "links": [{"rel": "https://agentciv.io/rel/room",
                "href": "javascript:alert(1)"}]})
                .to_string()
                .into_bytes(),
            ),
            "invalid_jrd",
        ),
        (
            Ok(jrd(LOCAL, &[], &[]).to_string().into_bytes()),
            "no_room_link",
        ),
        (
            Ok(jrd(LOCAL, &[], &[&room, &room]).to_string().into_bytes()),
            "ambiguous_room_link",
        ),
        (
            Ok(jrd(LOCAL, &[], &[&format!("{LOCAL}/rooms/a")])
                .to_string()
                .into_bytes()),
            "nonstandard_room_link",
        ),
        (
            Ok(jrd(LOCAL, &[], &["https://8.8.8.8/.well-known/agentciv"])
                .to_string()
                .into_bytes()),
            "nonstandard_room_link",
        ),
    ];
    for (answer, code) in cases {
        let mut fetcher = Scripted {
            answer,
            asked: Vec::new(),
        };
        let found = locate_with(&local, &mut fetcher).unwrap();
        assert_eq!(found["outcome"], "not_located");
        assert_eq!(found["code"], code);
        assert_eq!(found["room_contacted"], false);
        assert_eq!(fetcher.asked.len(), 1);
    }

    let public =
        config(&json!({"resource": PUBLIC, "public_https": {"origins": [PUBLIC]}})).unwrap();
    let mut pointing_home = Scripted::answering(&jrd(PUBLIC, &[], &[&room]));
    let found = locate_with(&public, &mut pointing_home).unwrap();
    assert_eq!(found["code"], "loopback_from_public");
}

#[test]
fn the_network_entry_point_refuses_bad_input_and_reports_an_unreachable_room() {
    let local = config(&json!({"resource": "http://127.0.0.1:9",
        "budgets": {"seconds": 2, "request_seconds": 1}}))
    .unwrap();
    // Port 9 (discard) has no listener here, so the query fails as transport.
    let found = locate(&local).unwrap();
    assert_eq!(found["outcome"], "not_located");
    assert!(
        ["transport_failed", "request_timeout", "deadline_exceeded"]
            .contains(&found["code"].as_str().unwrap())
    );
}
