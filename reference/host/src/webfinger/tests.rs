use super::*;

#[test]
fn percent_decoding_is_strict() {
    assert_eq!(
        percent_decode("https%3A%2F%2Fa.example").as_deref(),
        Some("https://a.example")
    );
    assert_eq!(percent_decode("a+b").as_deref(), Some("a+b"));
    assert_eq!(percent_decode("%7e%7E").as_deref(), Some("~~"));
    for malformed in ["%", "%4", "%zz", "%4g", "%ff"] {
        assert_eq!(percent_decode(malformed), None, "{malformed}");
    }
}

#[test]
fn a_query_needs_exactly_one_bounded_resource() {
    let parsed = parse_query(Some("resource=civ%3Alocal&rel=x&rel=y&other=1&&")).unwrap();
    assert_eq!(
        parsed,
        Query {
            resource: "civ:local".to_owned(),
            rels: vec!["x".to_owned(), "y".to_owned()],
        }
    );
    let long_resource = format!("resource={}", "a".repeat(MAX_RESOURCE_BYTES + 1));
    let long_query = format!("resource=a&x={}", "b".repeat(MAX_QUERY_BYTES));
    let many_rels = format!("resource=a{}", "&rel=x".repeat(MAX_RELS + 1));
    let long_rel = format!("resource=a&rel={}", "x".repeat(257));
    for refused in [
        None,
        Some(""),
        Some("rel=x"),
        Some("resource="),
        Some("resource"),
        Some("resource=a&resource=a"),
        Some("resource=%zz"),
        Some("re%zzsource=a"),
        Some("resource=a&rel="),
        Some(long_resource.as_str()),
        Some(long_query.as_str()),
        Some(many_rels.as_str()),
        Some(long_rel.as_str()),
    ] {
        assert_eq!(parse_query(refused), None, "{refused:?}");
    }
    assert!(parse_query(Some(&format!("resource=a{}", "&rel=x".repeat(MAX_RELS)))).is_some());
}

#[test]
fn only_the_origin_and_the_world_id_are_answered() {
    let origin = "https://commons.example.org";
    for named in [origin, "https://commons.example.org/", "civ:commons"] {
        assert!(names_world(named, origin, "civ:commons"), "{named}");
    }
    for other in [
        "https://commons.example.org//",
        "HTTPS://commons.example.org",
        "https://commons.example.org/events",
        "acct:agent@commons.example.org",
        "agent:writer",
        "civ:other",
        "http://commons.example.org",
    ] {
        assert!(!names_world(other, origin, "civ:commons"), "{other}");
    }
}

#[test]
fn the_document_lists_offered_links_and_filters_by_rel() {
    let origin = "http://127.0.0.1:9";
    let all = Offered {
        peers: true,
        room_keys: true,
    };
    let full = document(origin, "civ:a", &all, &[]);
    assert_eq!(full["subject"], origin);
    assert_eq!(full["aliases"], json!(["civ:a"]));
    let rels: Vec<&str> = full["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|link| link["rel"].as_str().unwrap())
        .collect();
    assert_eq!(rels, [REL_ROOM, REL_PEERS, REL_ROOM_KEYS]);
    assert_eq!(
        full["links"][0]["href"],
        "http://127.0.0.1:9/.well-known/agentciv"
    );
    let none = Offered {
        peers: false,
        room_keys: false,
    };
    assert_eq!(
        document(origin, "civ:a", &none, &[])["links"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let filtered = document(origin, "civ:a", &all, &[REL_PEERS.to_owned()]);
    assert_eq!(filtered["links"].as_array().unwrap().len(), 1);
    assert_eq!(filtered["links"][0]["rel"], REL_PEERS);
    let empty = document(origin, "civ:a", &none, &["urn:other".to_owned()]);
    assert_eq!(empty["links"], json!([]));
}
