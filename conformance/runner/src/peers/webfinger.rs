//! Optional `discovery.webfinger` checks (`docs/PEER_LIST.md` section 17): the descriptor names
//! an unauthenticated WebFinger endpoint on its own origin; the origin and the world id get the
//! same RFC 7033 answer, which links the descriptor and exactly the discovery documents the
//! descriptor advertises; `rel` filters the links; every other resource, including the run's
//! own principals, gets one identical `404`; malformed queries are `400`; every answer allows
//! any origin to read it; no credential changes it; and other methods are refused.
//!
//! A passing report says the room answers for itself and does not enumerate principals. It
//! says nothing about any other WebFinger host, and the answer is a locator, not trust.
use reqwest::header::ACCESS_CONTROL_ALLOW_ORIGIN;

use super::*;

pub const WEBFINGER_CASES: [&str; 7] = [
    "webfinger.discovery",
    "webfinger.document",
    "webfinger.world_id",
    "webfinger.rel",
    "webfinger.not_found",
    "webfinger.bad_request",
    "webfinger.access",
];
const CAPABILITY: &str = "discovery.webfinger";
const WEBFINGER_PATH: &str = "/.well-known/webfinger";
const JRD: &str = "application/jrd+json";
const MAX_JRD_BYTES: usize = 65_536;
const MAX_CACHE_SECONDS: i64 = 300;
const REL_ROOM: &str = "https://agentciv.io/rel/room";
const REL_PEERS: &str = "https://agentciv.io/rel/peers";
const REL_ROOM_KEYS: &str = "https://agentciv.io/rel/room-keys";
const NOT_ADVERTISED: &str =
    "discovery.webfinger is not advertised; the WebFinger answer was not tested";
const NO_DISCOVERY: &str = "WebFinger discovery did not pass";
const NO_DOCUMENT: &str = "the WebFinger answer for the origin did not pass";

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

struct Answer {
    status: StatusCode,
    media: Option<String>,
    cors: Option<String>,
    cache: Option<String>,
    body: Vec<u8>,
}

fn ask(request: RequestBuilder) -> Result<Answer, String> {
    let response = request
        .send()
        .map_err(|error| format!("WebFinger request failed: {error}"))?;
    let header = |name: reqwest::header::HeaderName| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let cache_values: Vec<&str> = response
        .headers()
        .get_all(CACHE_CONTROL)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect();
    let cache = (!cache_values.is_empty()).then(|| cache_values.join(", "));
    let mut answer = Answer {
        status: response.status(),
        media: header(CONTENT_TYPE),
        cors: header(ACCESS_CONTROL_ALLOW_ORIGIN),
        cache,
        body: Vec::new(),
    };
    response
        .take(u64::try_from(MAX_JRD_BYTES).unwrap_or(u64::MAX) + 1)
        .read_to_end(&mut answer.body)
        .map_err(|_| "WebFinger body could not be read".to_owned())?;
    if answer.body.len() > MAX_JRD_BYTES {
        return Err("the WebFinger answer exceeds 65536 bytes".to_owned());
    }
    Ok(answer)
}

/// `url` with `resource` and each `rel`, percent-encoded.
fn query(url: &Url, resource: &str, rels: &[&str]) -> Url {
    let mut url = url.clone();
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("resource", resource);
        for rel in rels {
            pairs.append_pair("rel", rel);
        }
    }
    url
}

fn check_discovery(world: &Value, discovery: &Url) -> Result<Url, String> {
    let url = endpoint_url(discovery, world, "webfinger")?;
    if url.path() != WEBFINGER_PATH || url.query().is_some() {
        return Err(format!("the webfinger endpoint is not {WEBFINGER_PATH}"));
    }
    if world["authentication"]["webfinger"] != "none" {
        return Err("the webfinger endpoint must be declared unauthenticated".to_owned());
    }
    Ok(url)
}

fn cors(answer: &Answer) -> Result<(), String> {
    if answer.cors.as_deref() != Some("*") {
        return Err("Access-Control-Allow-Origin is not *".to_owned());
    }
    Ok(())
}

/// A `200` JRD answer with the media type, CORS, and a bounded public cache lifetime.
fn representation(answer: &Answer) -> Result<Value, String> {
    if answer.status != StatusCode::OK {
        return Err(format!("expected HTTP 200, got {}", answer.status));
    }
    let media = answer
        .media
        .as_deref()
        .and_then(|value| value.split(';').next())
        .map(str::trim);
    if !media.is_some_and(|value| value.eq_ignore_ascii_case(JRD)) {
        return Err(format!("Content-Type is not {JRD}"));
    }
    cors(answer)?;
    let max_age = max_age(answer.cache.as_deref())?;
    if max_age > MAX_CACHE_SECONDS {
        return Err(format!("max-age is above {MAX_CACHE_SECONDS}"));
    }
    agentciv_archive::parse_unique(
        std::str::from_utf8(&answer.body).map_err(|_| "the answer is not UTF-8".to_owned())?,
    )
    .map_err(|_| "the answer is not JSON without duplicate members".to_owned())
}

/// The links a room advertising `world` must offer, in order.
fn expected_links(world: &Value, discovery: &Url) -> Vec<(&'static str, String)> {
    let mut links = vec![(REL_ROOM, discovery.to_string())];
    for (capability, rel, endpoint) in [
        ("discovery.peers", REL_PEERS, "peers"),
        (
            "discovery.room_key_rotations",
            REL_ROOM_KEYS,
            "room_key_rotations",
        ),
    ] {
        let offered = world["capabilities"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item == capability));
        if let (true, Some(href)) = (offered, world["endpoints"][endpoint].as_str()) {
            links.push((rel, href.to_owned()));
        }
    }
    links
}

fn agentciv_links(document: &Value) -> Result<Vec<(String, String)>, String> {
    let links = document["links"]
        .as_array()
        .ok_or("the answer has no links array")?;
    Ok(links
        .iter()
        .filter_map(|link| {
            let rel = link["rel"].as_str()?;
            rel.starts_with("https://agentciv.io/rel/").then(|| {
                (
                    rel.to_owned(),
                    link["href"].as_str().unwrap_or_default().to_owned(),
                )
            })
        })
        .collect())
}

fn check_document(world: &Value, discovery: &Url, document: &Value) -> Result<(), String> {
    let origin = discovery.origin().ascii_serialization();
    if document["subject"] != origin.as_str() {
        return Err("subject is not the descriptor's origin".to_owned());
    }
    let world_id = world["id"].as_str().unwrap_or_default();
    if !document["aliases"]
        .as_array()
        .is_some_and(|aliases| aliases.iter().any(|alias| alias == world_id))
    {
        return Err("aliases do not name the world id".to_owned());
    }
    let expected: Vec<(String, String)> = expected_links(world, discovery)
        .into_iter()
        .map(|(rel, href)| (rel.to_owned(), href))
        .collect();
    if agentciv_links(document)? != expected {
        return Err(
            "the AgentCiv links are not the descriptor and the advertised discovery documents"
                .to_owned(),
        );
    }
    Ok(())
}

fn not_found(input: &PeersInput<'_>, url: &Url) -> Result<Value, String> {
    let host = input.discovery.host_str().unwrap_or("localhost");
    let resources = [
        format!("acct:{}@{host}", input.writer.principal),
        input.writer.principal.to_owned(),
        input.reader.principal.to_owned(),
        "https://unlisted.invalid".to_owned(),
        "civ:unlisted.invalid".to_owned(),
    ];
    let mut first: Option<Vec<u8>> = None;
    for resource in &resources {
        let answer = ask(input.client.get(query(url, resource, &[])))?;
        if answer.status != StatusCode::NOT_FOUND {
            return Err(format!(
                "{resource}: expected HTTP 404, got {}",
                answer.status
            ));
        }
        cors(&answer).map_err(|detail| format!("{resource}: {detail}"))?;
        let text = String::from_utf8_lossy(&answer.body);
        if text.contains(input.writer.principal) || text.contains(input.reader.principal) {
            return Err(format!("{resource}: the refusal names a principal"));
        }
        match &first {
            None => first = Some(answer.body),
            Some(body) if *body != answer.body => {
                return Err(format!("{resource}: the refusal differs from the others"));
            }
            Some(_) => {}
        }
    }
    Ok(json!({"refused_resources": resources.len()}))
}

fn bad_request(input: &PeersInput<'_>, url: &Url) -> Result<(), String> {
    for raw in ["", "rel=x", "resource=a&resource=a", "resource=%zz"] {
        let mut target = url.clone();
        target.set_query((!raw.is_empty()).then_some(raw));
        let answer = ask(input.client.get(target))?;
        if answer.status != StatusCode::BAD_REQUEST {
            return Err(format!("?{raw}: expected HTTP 400, got {}", answer.status));
        }
        cors(&answer).map_err(|detail| format!("?{raw}: {detail}"))?;
    }
    Ok(())
}

fn access(input: &PeersInput<'_>, url: &Url, baseline: &[u8]) -> Result<(), String> {
    let get = || input.client.get(url.clone());
    for (name, request) in [
        ("writer_bearer", get().bearer_auth(input.writer.token)),
        ("reader_bearer", get().bearer_auth(input.reader.token)),
        (
            "unknown_bearer",
            get().header(
                AUTHORIZATION,
                "Bearer agentciv-conformance-not-a-credential",
            ),
        ),
    ] {
        let answer = ask(request)?;
        if answer.status != StatusCode::OK || answer.body != baseline {
            return Err(format!("{name}: expected the same 200 and bytes"));
        }
    }
    let head = ask(input.client.head(url.clone()))?;
    if head.status != StatusCode::OK || !head.body.is_empty() {
        return Err("HEAD: expected 200 without a body".to_owned());
    }
    methods(input.client, url)
}

pub(crate) fn run(input: &PeersInput<'_>, cases: &mut Vec<Case>) {
    if !advertised(input.world) {
        cases.extend(WEBFINGER_CASES.map(|id| Case::skipped_optional(id, NOT_ADVERTISED)));
        return;
    }
    let url = match check_discovery(input.world, input.discovery) {
        Ok(url) => url,
        Err(detail) => {
            cases.push(Case::failed(WEBFINGER_CASES[0], detail));
            skip_ids(cases, &WEBFINGER_CASES[1..], NO_DISCOVERY);
            return;
        }
    };
    cases.push(Case::passed(WEBFINGER_CASES[0]));
    let origin = input.discovery.origin().ascii_serialization();
    let by_origin = query(&url, &origin, &[]);
    let baseline = ask(input.client.get(by_origin.clone())).and_then(|answer| {
        let document = representation(&answer)?;
        check_document(input.world, input.discovery, &document)?;
        Ok(answer.body)
    });
    let baseline = match baseline {
        Ok(body) => body,
        Err(detail) => {
            cases.push(Case::failed(WEBFINGER_CASES[1], detail));
            skip_ids(cases, &WEBFINGER_CASES[2..], NO_DOCUMENT);
            return;
        }
    };
    cases.push(Case::passed(WEBFINGER_CASES[1]));
    let world_id = input.world["id"].as_str().unwrap_or_default();
    cases.push(result_case(
        WEBFINGER_CASES[2],
        ask(input.client.get(query(&url, world_id, &[]))).and_then(|answer| {
            representation(&answer)?;
            if answer.body == baseline {
                Ok(())
            } else {
                Err("the world id answer differs from the origin answer".to_owned())
            }
        }),
    ));
    cases.push(result_case(
        WEBFINGER_CASES[3],
        ask(input.client.get(query(&url, &origin, &[REL_ROOM]))).and_then(|answer| {
            let document = representation(&answer)?;
            let links = document["links"].as_array().map_or(0, Vec::len);
            if links == 1
                && agentciv_links(&document)?
                    .first()
                    .map(|(rel, _)| rel.as_str())
                    == Some(REL_ROOM)
            {
                Ok(())
            } else {
                Err("rel did not keep exactly the room link".to_owned())
            }
        }),
    ));
    cases.push(match not_found(input, &url) {
        Ok(evidence) => {
            let mut case = Case::passed(WEBFINGER_CASES[4]);
            case.evidence = Some(evidence);
            case
        }
        Err(detail) => Case::failed(WEBFINGER_CASES[4], detail),
    });
    cases.push(result_case(WEBFINGER_CASES[5], bad_request(input, &url)));
    cases.push(result_case(
        WEBFINGER_CASES[6],
        access(input, &by_origin, &baseline),
    ));
}
