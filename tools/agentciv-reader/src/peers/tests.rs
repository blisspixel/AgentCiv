//! Graph tests for the peer list client. Every room is a synthetic loopback origin served from
//! memory, and every list is signed by `sign_peer_list` with a test key derived from a fixed
//! label, so these tests need no network and no post-quantum feature.

use super::*;
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::peer_list_issue::{SignPeerListOptions, sign_peer_list};
use agentciv_archive::seal::encode_base64;
use serde_json::json;
use std::collections::{HashMap, VecDeque};

const NOW: &str = "2026-12-02T00:00:00Z";
const DAY: i64 = 86_400;

fn now() -> i64 {
    parse_utc_seconds(NOW).unwrap()
}

fn origin(n: u32) -> String {
    format!("http://127.0.0.1:{}", 20_000 + n)
}

fn discovery(n: u32) -> String {
    format!("{}/.well-known/agentciv", origin(n))
}

fn list_url(n: u32) -> String {
    format!("{}/.well-known/agentciv-peers.json", origin(n))
}

fn world(n: u32) -> String {
    format!("civ:room-{n}")
}

pub(super) fn key(label: &str) -> SealKey {
    let secret = Sha256::digest(format!("agentciv-reader peer test key {label}").as_bytes());
    SealKey::from_private_key(
        SealAlgorithm::Ed25519,
        secret.as_slice(),
        "2026-12-01T00:00:00Z",
    )
    .unwrap()
}

fn room_key(n: u32) -> SealKey {
    key(&n.to_string())
}

pub(super) fn key_entry(key: &SealKey) -> Value {
    json!({"alg": "ed25519", "key_id": key.key_id(), "public_key_b64": encode_base64(key.pubkey())})
}

fn descriptor_value(n: u32, peers: bool, keys: &[&SealKey], preference: Option<&str>) -> Value {
    let o = origin(n);
    let mut capabilities = vec!["events.read", "messages.submit"];
    let mut endpoints = json!({"events": format!("{o}/events"), "submit": format!("{o}/submit")});
    let mut authentication = json!({"events": "bearer", "submit": "bearer"});
    if peers {
        capabilities.push("discovery.peers");
        endpoints["peers"] = json!(list_url(n));
        authentication["peers"] = json!("none");
    }
    let mut value = json!({
        "protocol_version": "0.1-draft", "type": "world", "profile": "http-commons/0.1-draft",
        "id": world(n), "capabilities": capabilities, "endpoints": endpoints,
        "history": {"visibility": "members", "retention_seconds": 86400},
        "authentication": authentication, "limits": {"max_payload_bytes": 16384},
    });
    if !keys.is_empty() {
        value["room_keys"] = keys.iter().map(|key| key_entry(key)).collect();
    }
    if let Some(preference) = preference {
        value["referral_preference"] = json!(preference);
    }
    value
}

fn draft(n: u32, names: &[String], sequence: u64, issued_at: i64, not_after: i64) -> String {
    let issued = utc(issued_at);
    let entries: Vec<Value> = names
        .iter()
        .map(|peer| {
            json!({
                "peer_origin": peer,
                "discovery_url": format!("{peer}/.well-known/agentciv"),
                "consent": {"method": "peer_operator_agreed", "obtained_at": issued,
                            "statement": "Synthetic test entry."},
            })
        })
        .collect();
    json!({
        "list_version": "agentciv-peer-list/0.1-draft", "content_trust": "untrusted_peer_list",
        "outside_systems": "not_granted", "publisher_world_id": world(n),
        "publisher_origin": origin(n), "sequence": sequence, "issued_at": issued,
        "not_after": utc(not_after), "entries": entries,
    })
    .to_string()
}

pub(super) fn sign(draft: &str, key: &SealKey, at: i64) -> String {
    sign_peer_list(
        draft,
        key,
        &SignPeerListOptions {
            now: at,
            previous: None,
            randomness: MlDsaRandomness::Hedged,
        },
    )
    .unwrap()
    .file
}

/// A list by room `n`'s own key naming `names`, current at [`NOW`].
fn current_list(n: u32, names: &[String], sequence: u64) -> String {
    sign(
        &draft(n, names, sequence, now() - DAY, now() + 6 * DAY),
        &room_key(n),
        now(),
    )
}

/// Rooms served from memory. A URL with no response fails as an HTTP error would.
#[derive(Default)]
struct Graph {
    responses: HashMap<String, std::result::Result<Vec<u8>, FetchError>>,
    requested: Vec<String>,
}

impl Fetcher for Graph {
    fn fetch(&mut self, url: &str, allowance: usize) -> std::result::Result<Vec<u8>, FetchError> {
        self.requested.push(url.to_owned());
        match self.responses.get(url) {
            Some(Ok(bytes)) if bytes.len() > allowance => Err(FetchError::ResponseLimit),
            Some(Ok(bytes)) => Ok(bytes.clone()),
            Some(Err(error)) => Err(*error),
            None => Err(FetchError::Http),
        }
    }
}

impl Graph {
    fn set(&mut self, url: String, body: impl Into<Vec<u8>>) {
        self.responses.insert(url, Ok(body.into()));
    }

    fn descriptor(&mut self, n: u32, peers: bool, preference: Option<&str>) {
        let value = descriptor_value(n, peers, &[&room_key(n)], preference);
        self.set(discovery(n), value.to_string());
    }

    /// Room `n` with its own key, naming `names` in a current list.
    fn room(&mut self, n: u32, names: &[u32]) {
        self.descriptor(n, true, Some("listing_welcome"));
        let names: Vec<String> = names.iter().map(|name| origin(*name)).collect();
        self.set(list_url(n), current_list(n, &names, 1));
    }

    /// Room `n` with no list.
    fn leaf(&mut self, n: u32) {
        self.descriptor(n, false, None);
    }

    fn contacted(&self, n: u32) -> bool {
        self.requested.iter().any(|url| url.starts_with(&origin(n)))
    }
}

fn seed(n: u32) -> Seed {
    Seed {
        origin: origin(n),
        world: None,
        key_ids: None,
    }
}

fn config(seeds: &[u32]) -> PeerConfig {
    PeerConfig {
        seeds: seeds.iter().map(|n| seed(*n)).collect(),
        public_https: PublicHttps::default(),
        allow: Filter::default(),
        block: Filter::default(),
        budgets: PeerBudgets::default(),
        evaluate_at: Some(NOW.to_owned()),
    }
}

fn run_with(config: &PeerConfig, cache: &PeerCache, graph: &mut Graph) -> Outcome {
    let outcome = crawl(
        config,
        cache,
        &Run {
            now: now(),
            source: "network",
            observed_at: NOW,
            cache_supplied: !cache.publishers.is_empty(),
        },
        graph,
    )
    .unwrap();
    // Every view a test looks at also passes the published output schema.
    view_json(&outcome.view).unwrap();
    outcome
}

fn run(config: &PeerConfig, graph: &mut Graph) -> Outcome {
    run_with(config, &PeerCache::default(), graph)
}

fn find(view: &PeerView, n: u32) -> Option<&Room> {
    view.rooms.iter().find(|room| room.origin == origin(n))
}

fn room(view: &PeerView, n: u32) -> &Room {
    find(view, n).unwrap_or_else(|| panic!("room {n} is in the view"))
}

fn paths(view: &PeerView, n: u32) -> Vec<Vec<String>> {
    room(view, n).paths.clone()
}

fn path(rooms: &[u32]) -> Vec<String> {
    rooms.iter().map(|n| origin(*n)).collect()
}

fn omitted(view: &PeerView, n: u32) -> Option<&'static str> {
    view.omitted
        .iter()
        .find(|item| item.origin == origin(n))
        .map(|item| item.reason)
}

#[test]
fn a_chain_is_followed_with_provenance_and_stops_at_the_depth_limit() {
    let mut graph = Graph::default();
    graph.room(0, &[1]);
    graph.room(1, &[2]);
    graph.room(2, &[3]);
    graph.room(3, &[4]);
    let view = run(&config(&[0]), &mut graph).view;
    assert_eq!(room(&view, 0).peer_list.outcome, "verified");
    assert_eq!(
        room(&view, 0).peer_list.pin_source,
        Some("descriptor_first_use")
    );
    assert_eq!(paths(&view, 0), vec![path(&[0])]);
    assert_eq!(paths(&view, 1), vec![path(&[0, 1])]);
    assert_eq!(paths(&view, 2), vec![path(&[0, 1, 2])]);
    assert_eq!(room(&view, 2).depth, 2);
    assert_eq!(room(&view, 2).peer_list.outcome, "verified");
    // Depth 3 is named by a verified list but never contacted.
    let named = room(&view, 3);
    assert_eq!(named.depth, 3);
    assert_eq!(named.descriptor.code, Some("depth_limit"));
    assert_eq!(named.paths, vec![path(&[0, 1, 2, 3])]);
    assert!(!graph.contacted(3));
    assert!(find(&view, 4).is_none());
    let listing = &named.listed_by[0];
    assert_eq!(listing.via_origin, origin(2));
    assert_eq!(
        listing.signer_key_ids,
        vec![room_key(2).key_id().to_owned()]
    );
    assert!(!listing.consent.statement.is_empty());
    assert_eq!(view.report.origins_contacted, 3);
    assert_eq!(view.report.requests, 6);
    assert!(!view.report.listing_is_endorsement);
    // Ordering is by distance and then origin, never by anything about the room.
    let order: Vec<&str> = view.rooms.iter().map(|room| room.origin.as_str()).collect();
    assert_eq!(order, [origin(0), origin(1), origin(2), origin(3)]);

    let mut shallow = config(&[0]);
    shallow.budgets.max_depth = 0;
    let mut graph = Graph::default();
    graph.room(0, &[1]);
    graph.room(1, &[2]);
    let view = run(&shallow, &mut graph).view;
    assert_eq!(room(&view, 1).descriptor.code, Some("depth_limit"));
    assert!(!graph.contacted(1));
}

#[test]
fn the_origin_limit_names_rooms_without_contacting_them() {
    let mut graph = Graph::default();
    graph.room(0, &[1, 2, 3]);
    graph.leaf(1);
    graph.leaf(2);
    graph.leaf(3);
    let mut limited = config(&[0]);
    limited.budgets.max_origins = 2;
    let view = run(&limited, &mut graph).view;
    assert_eq!(view.report.origins_contacted, 2);
    assert_eq!(room(&view, 1).descriptor.outcome, "fetched");
    assert_eq!(room(&view, 1).peer_list.outcome, "not_advertised");
    for n in [2, 3] {
        assert_eq!(room(&view, n).descriptor.code, Some("origin_limit"));
        assert!(!graph.contacted(n));
    }
}

#[test]
fn a_cycle_fetches_each_room_once_and_keeps_only_simple_paths() {
    let mut graph = Graph::default();
    graph.room(0, &[1]);
    graph.room(1, &[2]);
    graph.room(2, &[0, 1]);
    let view = run(&config(&[0]), &mut graph).view;
    assert_eq!(view.report.requests, 6);
    assert_eq!(view.report.origins_contacted, 3);
    assert_eq!(paths(&view, 0), vec![path(&[0])]);
    assert_eq!(paths(&view, 1), vec![path(&[0, 1])]);
    assert_eq!(paths(&view, 2), vec![path(&[0, 1, 2])]);
    // The seed is named by room 2; that is recorded as a statement, not as a new path.
    assert_eq!(room(&view, 0).listed_by[0].via_origin, origin(2));
    assert_eq!(room(&view, 1).listed_by.len(), 2);

    // Two seeds that name each other: each keeps its own path and the path through the other.
    let mut graph = Graph::default();
    graph.room(0, &[1]);
    graph.room(1, &[0]);
    let view = run(&config(&[0, 1]), &mut graph).view;
    assert_eq!(paths(&view, 0), vec![path(&[0]), path(&[1, 0])]);
    assert_eq!(paths(&view, 1), vec![path(&[1]), path(&[0, 1])]);
}

#[test]
fn every_path_to_a_room_is_kept_shortest_first() {
    let mut graph = Graph::default();
    graph.room(0, &[1, 2, 3]);
    graph.room(1, &[3]);
    graph.room(2, &[1]);
    graph.leaf(3);
    let view = run(&config(&[0]), &mut graph).view;
    assert_eq!(
        paths(&view, 3),
        vec![path(&[0, 3]), path(&[0, 1, 3]), path(&[0, 2, 1, 3])]
    );
    assert!(!room(&view, 3).paths_truncated);
    assert_eq!(room(&view, 3).depth, 1);
}

#[test]
fn the_rollback_cache_refuses_an_older_or_reused_sequence_and_keeps_pins() {
    let names = [origin(1)];
    let older = current_list(0, &names, 1);
    let newer = current_list(0, &names, 2);
    let mut graph = Graph::default();
    graph.room(0, &[]);
    graph.leaf(1);
    graph.set(list_url(0), newer.clone());
    let first = run(&config(&[0]), &mut graph);
    assert_eq!(first.view.report.rollback_cache, "not_supplied");
    let cached = first.cache.get(&origin(0)).unwrap();
    assert_eq!(cached.list_utf8, newer);
    assert_eq!(cached.pinned_key_ids, vec![room_key(0).key_id().to_owned()]);

    // A replay of sequence 1 is refused, nothing it names is followed, and the cache stays.
    graph.set(list_url(0), older);
    graph.requested.clear();
    let second = run_with(&config(&[0]), &first.cache, &mut graph);
    let status = &room(&second.view, 0).peer_list;
    assert_eq!(status.code, Some("sequence_rollback"));
    assert!(find(&second.view, 1).is_none());
    assert!(!graph.contacted(1));
    assert_eq!(second.cache, first.cache);

    // The same sequence with other content is equivocation.
    graph.set(list_url(0), current_list(0, &[origin(2)], 2));
    let third = run_with(&config(&[0]), &first.cache, &mut graph);
    assert_eq!(room(&third.view, 0).peer_list.code, Some("sequence_reused"));

    // The next sequence is accepted and checked against the cache.
    graph.set(list_url(0), current_list(0, &names, 3));
    let fourth = run_with(&config(&[0]), &first.cache, &mut graph);
    let status = &room(&fourth.view, 0).peer_list;
    assert_eq!(status.outcome, "verified");
    assert_eq!(status.pin_source, Some("rollback_cache"));
    assert_eq!(status.rollback_checked, Some(true));
    assert_eq!(status.sequence, Some(3));
}

#[test]
fn a_pinned_key_moves_only_through_a_cross_signed_list() {
    let old = room_key(0);
    let new = key("0-next");
    let names = [origin(1)];
    let mut graph = Graph::default();
    graph.room(0, &[1]);
    graph.leaf(1);
    let first = run(&config(&[0]), &mut graph);

    // The descriptor now names only a new key and the list is signed by it alone.
    graph.set(
        discovery(0),
        descriptor_value(0, true, &[&new], None).to_string(),
    );
    let new_only = sign(&draft(0, &names, 2, now() - DAY, now() + DAY), &new, now());
    graph.set(list_url(0), new_only);
    let refused = run_with(&config(&[0]), &first.cache, &mut graph);
    assert_eq!(
        room(&refused.view, 0).peer_list.code,
        Some("untrusted_signer")
    );
    assert_eq!(refused.cache, first.cache);

    // Cross-signed by the old and the new key while the descriptor names both.
    graph.set(
        discovery(0),
        descriptor_value(0, true, &[&old, &new], None).to_string(),
    );
    let both = sign(
        &sign(&draft(0, &names, 2, now() - DAY, now() + DAY), &old, now()),
        &new,
        now(),
    );
    graph.set(list_url(0), both);
    let rotated = run_with(&config(&[0]), &first.cache, &mut graph);
    let mut pins = vec![old.key_id().to_owned(), new.key_id().to_owned()];
    pins.sort();
    assert_eq!(rotated.cache.get(&origin(0)).unwrap().pinned_key_ids, pins);

    // After the rotation, a list by the new key alone is accepted.
    graph.set(
        discovery(0),
        descriptor_value(0, true, &[&new], None).to_string(),
    );
    graph.set(
        list_url(0),
        sign(&draft(0, &names, 3, now() - DAY, now() + DAY), &new, now()),
    );
    let after = run_with(&config(&[0]), &rotated.cache, &mut graph);
    assert_eq!(room(&after.view, 0).peer_list.outcome, "verified");
}

#[test]
fn an_expired_list_is_dropped_and_what_it_names_is_not_followed() {
    let mut graph = Graph::default();
    graph.room(0, &[1, 2]);
    graph.descriptor(1, true, None);
    let expired = sign(
        &draft(1, &[origin(3)], 1, now() - 10 * DAY, now() - 3 * DAY),
        &room_key(1),
        now() - 10 * DAY,
    );
    graph.set(list_url(1), expired);
    graph.room(2, &[4]);
    graph.leaf(3);
    graph.leaf(4);
    let outcome = run(&config(&[0]), &mut graph);
    let view = outcome.view;
    assert_eq!(room(&view, 1).peer_list.outcome, "refused");
    assert_eq!(room(&view, 1).peer_list.code, Some("expired"));
    assert!(find(&view, 3).is_none());
    assert!(!graph.contacted(3));
    assert_eq!(paths(&view, 4), vec![path(&[0, 2, 4])]);
    // A refused list is not cached; a verified sibling is.
    assert!(outcome.cache.get(&origin(1)).is_none());
    assert!(outcome.cache.get(&origin(2)).is_some());
}

#[test]
fn a_bad_signature_at_depth_two_does_not_affect_verified_siblings() {
    let mut graph = Graph::default();
    graph.room(0, &[1]);
    graph.room(1, &[2, 3]);
    graph.descriptor(2, true, None);
    let tampered =
        current_list(2, &[origin(4)], 1).replace("Synthetic test entry.", "Altered entry.");
    graph.set(list_url(2), tampered);
    graph.room(3, &[5]);
    graph.leaf(4);
    graph.leaf(5);
    let mut deep = config(&[0]);
    deep.budgets.max_depth = 3;
    let view = run(&deep, &mut graph).view;
    let bad = room(&view, 2);
    assert_eq!(bad.depth, 2);
    assert_eq!(
        bad.peer_list.code,
        Some("cryptographic_verification_failed")
    );
    assert_eq!(bad.paths, vec![path(&[0, 1, 2])]);
    assert!(find(&view, 4).is_none());
    assert!(!graph.contacted(4));
    assert_eq!(room(&view, 3).peer_list.outcome, "verified");
    assert_eq!(paths(&view, 5), vec![path(&[0, 1, 3, 5])]);
    assert_eq!(room(&view, 5).descriptor.outcome, "fetched");
}

#[test]
fn a_sybil_fan_out_stays_inside_every_budget() {
    // One seed lists 32 fresh keys, and each of those lists 32 more.
    let mut graph = Graph::default();
    let first: Vec<u32> = (1..=32).collect();
    graph.room(0, &first);
    for n in &first {
        let children: Vec<u32> = (0..32).map(|index| 100 + (n - 1) * 32 + index).collect();
        graph.room(*n, &children);
        for child in children {
            graph.leaf(child);
        }
    }
    let budgets = PeerBudgets::default();
    let view = run(&config(&[0]), &mut graph).view;
    assert_eq!(view.report.origins_contacted, budgets.max_origins);
    assert!(view.report.requests <= 2 * budgets.max_origins);
    assert_eq!(view.report.requests, graph.requested.len());
    assert!(view.report.response_bytes <= budgets.max_total_bytes);
    assert_eq!(view.rooms.len(), budgets.max_rooms);
    assert!(view.report.room_limit_reached);
    let distinct: std::collections::BTreeSet<&str> = graph
        .requested
        .iter()
        .map(|url| &url[..url.find("/.well").unwrap()])
        .collect();
    assert_eq!(distinct.len(), budgets.max_origins);
    // Breadth is not rewarded: every room keeps exactly the one path it was named by.
    assert!(view.rooms.iter().all(|room| room.paths.len() == 1));

    // A tighter run stays inside its own budgets too.
    let mut tight = config(&[0]);
    tight.budgets.max_origins = 8;
    tight.budgets.max_rooms = 40;
    tight.budgets.max_total_bytes = 60_000;
    graph.requested.clear();
    let view = run(&tight, &mut graph).view;
    assert!(view.report.origins_contacted <= 8);
    assert!(view.rooms.len() <= 40);
    assert!(view.report.response_bytes <= 60_000);
}

#[test]
fn a_blocked_key_prunes_its_room_and_only_the_paths_through_it() {
    let mut graph = Graph::default();
    graph.room(0, &[1, 2]);
    graph.room(1, &[3, 4]);
    graph.room(2, &[3]);
    graph.leaf(3);
    graph.leaf(4);
    let mut blocking = config(&[0]);
    blocking.block.key_ids = vec![room_key(1).key_id().to_owned()];
    let view = run(&blocking, &mut graph).view;
    assert!(find(&view, 1).is_none());
    assert_eq!(omitted(&view, 1), Some("blocked_key"));
    // Room 3 is still reached through room 2, and only that path is shown.
    assert_eq!(paths(&view, 3), vec![path(&[0, 2, 3])]);
    assert_eq!(room(&view, 3).listed_by.len(), 1);
    // Room 4 was reachable only through the blocked room.
    assert!(find(&view, 4).is_none());
    assert!(!graph.contacted(4));
    // The blocked room's list was never fetched.
    assert!(!graph.requested.contains(&list_url(1)));

    // A key that signs a list is blocked too, even when the descriptor does not name it.
    let mut graph = Graph::default();
    graph.room(0, &[1]);
    graph.descriptor(1, true, None);
    let other = key("1-other");
    graph.set(
        discovery(1),
        descriptor_value(1, true, &[&room_key(1), &other], None).to_string(),
    );
    let signed = sign(&current_list(1, &[origin(2)], 1), &other, now());
    graph.set(list_url(1), signed);
    graph.leaf(2);
    let mut blocking = config(&[0]);
    blocking.block.key_ids = vec![other.key_id().to_owned()];
    let view = run(&blocking, &mut graph).view;
    assert_eq!(omitted(&view, 1), Some("blocked_key"));
    assert!(find(&view, 2).is_none());
}

#[test]
fn blocked_origins_and_allow_lists_are_local_choices() {
    let mut graph = Graph::default();
    graph.room(0, &[1, 2]);
    graph.room(1, &[3]);
    graph.leaf(2);
    graph.leaf(3);
    let mut blocking = config(&[0]);
    blocking.block.origins = vec![origin(1)];
    let view = run(&blocking, &mut graph).view;
    assert_eq!(omitted(&view, 1), Some("blocked_origin"));
    assert!(!graph.contacted(1));
    assert!(find(&view, 3).is_none());
    assert!(find(&view, 2).is_some());

    // A blocked seed is not contacted at all.
    let mut graph = Graph::default();
    graph.room(0, &[]);
    let mut blocking = config(&[0]);
    blocking.block.origins = vec![origin(0)];
    let view = run(&blocking, &mut graph).view;
    assert!(view.rooms.is_empty());
    assert!(graph.requested.is_empty());
    assert_eq!(omitted(&view, 0), Some("blocked_origin"));

    // An allow list of origins alone is applied before contact.
    let mut graph = Graph::default();
    graph.room(0, &[1, 2]);
    graph.leaf(1);
    graph.leaf(2);
    let mut allowing = config(&[0]);
    allowing.allow.origins = vec![origin(2)];
    let view = run(&allowing, &mut graph).view;
    assert_eq!(omitted(&view, 1), Some("not_allowed"));
    assert!(!graph.contacted(1));
    assert_eq!(room(&view, 2).descriptor.outcome, "fetched");

    // An allow list of keys needs the room's descriptor to decide.
    let mut graph = Graph::default();
    graph.room(0, &[1, 2, 3]);
    graph.leaf(1);
    graph.leaf(2);
    graph
        .responses
        .insert(discovery(3), Err(FetchError::Transport));
    let mut allowing = config(&[0]);
    allowing.allow.key_ids = vec![room_key(2).key_id().to_owned()];
    let view = run(&allowing, &mut graph).view;
    assert_eq!(omitted(&view, 1), Some("not_allowed"));
    assert_eq!(omitted(&view, 3), Some("not_allowed"));
    assert!(find(&view, 2).is_some());
    assert!(find(&view, 0).is_some());
}

#[test]
fn a_room_that_asks_not_to_be_listed_is_dropped_and_said_so() {
    let mut graph = Graph::default();
    graph.room(0, &[1, 2]);
    graph.descriptor(1, true, Some("not_wanted"));
    graph.set(list_url(1), current_list(1, &[origin(3)], 1));
    graph.leaf(2);
    graph.leaf(3);
    let view = run(&config(&[0]), &mut graph).view;
    assert!(find(&view, 1).is_none());
    assert_eq!(omitted(&view, 1), Some("referral_not_wanted"));
    assert!(!graph.requested.contains(&list_url(1)));
    assert!(find(&view, 3).is_none());
    assert_eq!(
        room(&view, 2).descriptor.referral_preference,
        Some("not_stated")
    );

    // A seed is the operator's own choice, so a seed that says not_wanted stays, and its
    // list is still read; what other lists said about it is dropped.
    let mut graph = Graph::default();
    graph.descriptor(0, true, Some("not_wanted"));
    graph.set(list_url(0), current_list(0, &[origin(1)], 1));
    graph.room(1, &[0]);
    let view = run(&config(&[0]), &mut graph).view;
    let seed = room(&view, 0);
    assert_eq!(seed.descriptor.referral_preference, Some("not_wanted"));
    assert!(seed.listed_by.is_empty());
    assert_eq!(seed.paths, vec![path(&[0])]);
    assert!(find(&view, 1).is_some());
}

#[test]
fn rooms_off_loopback_are_named_but_never_contacted() {
    let mut graph = Graph::default();
    graph.room(0, &[]);
    let names = ["https://garden.example.net".to_owned(), origin(1)];
    graph.set(list_url(0), current_list(0, &names, 1));
    graph.leaf(1);
    let view = run(&config(&[0]), &mut graph).view;
    let remote = view
        .rooms
        .iter()
        .find(|room| room.origin == "https://garden.example.net")
        .unwrap();
    assert_eq!(remote.descriptor.code, Some("non_loopback_not_enabled"));
    assert_eq!(remote.paths, vec![vec![origin(0), remote.origin.clone()]]);
    assert!(
        graph
            .requested
            .iter()
            .all(|url| url.starts_with("http://127.0.0.1:"))
    );
    assert_eq!(view.report.non_loopback_fetching, "off");
}

// ---------------------------------------------------------------------------
// Opt-in public HTTPS rooms. The graph serves them from memory; the HTTPS adapter itself is
// tested against a local TLS server in fetch/tls_tests.rs.
// ---------------------------------------------------------------------------

const ALPHA: &str = "https://alpha.example";
const BETA: &str = "https://beta.example:8443";
const GAMMA: &str = "https://gamma.example";

/// A public room's descriptor with its own peer list endpoint and key, optionally declaring
/// a request-signing origin.
fn public_descriptor(origin: &str, key: &SealKey, declared: Option<&str>) -> String {
    let mut authentication = json!({"events": "bearer", "submit": "bearer", "peers": "none"});
    if let Some(declared) = declared {
        authentication["signature"] = json!({
            "preimage": "agentciv-commons-req-v1", "algorithms": ["ed25519"],
            "canonical_origin": declared, "clock_skew_seconds": 60, "nonce_ttl_seconds": 600,
        });
    }
    json!({
        "protocol_version": "0.1-draft", "type": "world", "profile": "http-commons/0.1-draft",
        "id": public_world(origin),
        "capabilities": ["events.read", "messages.submit", "discovery.peers"],
        "endpoints": {"events": format!("{origin}/events"), "submit": format!("{origin}/submit"),
                      "peers": format!("{origin}/.well-known/agentciv-peers.json")},
        "history": {"visibility": "members", "retention_seconds": 86400},
        "authentication": authentication, "limits": {"max_payload_bytes": 16384},
        "room_keys": [key_entry(key)],
    })
    .to_string()
}

fn public_world(origin: &str) -> String {
    let host = origin.trim_start_matches("https://").replace(':', "-");
    format!("civ:{host}")
}

/// A current list published by `publisher` naming `names`, signed by `key`.
fn public_list(publisher: &str, names: &[String], key: &SealKey) -> String {
    let issued = utc(now() - DAY);
    let entries: Vec<Value> = names
        .iter()
        .map(|peer| {
            json!({
                "peer_origin": peer, "discovery_url": format!("{peer}/.well-known/agentciv"),
                "consent": {"method": "peer_operator_agreed", "obtained_at": issued,
                            "statement": "Synthetic test entry."},
            })
        })
        .collect();
    let draft = json!({
        "list_version": "agentciv-peer-list/0.1-draft", "content_trust": "untrusted_peer_list",
        "outside_systems": "not_granted", "publisher_world_id": public_world(publisher),
        "publisher_origin": publisher, "sequence": 1, "issued_at": issued,
        "not_after": utc(now() + 6 * DAY), "entries": entries,
    });
    sign(&draft.to_string(), key, now())
}

impl Graph {
    /// Public room `origin` with its own key, naming `names`.
    fn public_room(&mut self, origin: &str, names: &[String]) {
        let key = key(origin);
        self.set(
            format!("{origin}/.well-known/agentciv"),
            public_descriptor(origin, &key, None),
        );
        self.set(
            format!("{origin}/.well-known/agentciv-peers.json"),
            public_list(origin, names, &key),
        );
    }

    fn requested_from(&self, origin: &str) -> bool {
        self.requested
            .iter()
            .any(|url| url.starts_with(&format!("{origin}/")))
    }
}

fn public_config(seeds: &[u32], origins: &[&str], any: bool) -> PeerConfig {
    let mut config = config(seeds);
    config.public_https = PublicHttps {
        origins: origins.iter().map(|origin| (*origin).to_owned()).collect(),
        any_public_origin: any,
    };
    config
}

fn named<'a>(view: &'a PeerView, origin: &str) -> &'a Room {
    view.rooms
        .iter()
        .find(|room| room.origin == origin)
        .unwrap_or_else(|| panic!("{origin} is in the view"))
}

#[test]
fn public_https_is_off_by_default_and_reads_only_listed_origins_when_listed() {
    let mut graph = Graph::default();
    graph.room(0, &[]);
    let names = [ALPHA.to_owned(), BETA.to_owned()];
    graph.set(list_url(0), current_list(0, &names, 1));
    graph.public_room(ALPHA, &[GAMMA.to_owned()]);
    graph.public_room(BETA, &[]);
    graph.public_room(GAMMA, &[]);

    // Off: the configuration parsed from a file with no `public_https` is the same.
    let parsed = PeerConfig::parse(&json!({"seeds": [{"origin": origin(0)}]}).to_string()).unwrap();
    assert!(!parsed.public_https.enabled());
    let view = run(&config(&[0]), &mut graph).view;
    assert_eq!(
        named(&view, ALPHA).descriptor.code,
        Some("non_loopback_not_enabled")
    );
    assert!(!graph.requested_from(ALPHA) && !graph.requested_from(BETA));

    // Listed: only alpha is read; what alpha names is named and, off the list, not read.
    graph.requested.clear();
    let view = run(&public_config(&[0], &[ALPHA], false), &mut graph).view;
    assert_eq!(view.report.non_loopback_fetching, "https_listed_origins");
    let alpha = named(&view, ALPHA);
    assert_eq!(alpha.descriptor.outcome, "fetched");
    assert_eq!(alpha.peer_list.outcome, "verified");
    assert_eq!(
        named(&view, BETA).descriptor.code,
        Some("public_origin_not_listed")
    );
    assert_eq!(
        named(&view, GAMMA).descriptor.code,
        Some("public_origin_not_listed")
    );
    assert_eq!(
        named(&view, GAMMA).paths,
        vec![vec![origin(0), ALPHA.to_owned(), GAMMA.to_owned()]]
    );
    assert!(graph.requested_from(ALPHA));
    assert!(!graph.requested_from(BETA) && !graph.requested_from(GAMMA));

    // Any public origin: every public room is read, inside the same budgets.
    graph.requested.clear();
    let view = run(&public_config(&[0], &[], true), &mut graph).view;
    assert_eq!(view.report.non_loopback_fetching, "https_any_public_origin");
    for origin in [ALPHA, BETA, GAMMA] {
        assert_eq!(
            named(&view, origin).peer_list.outcome,
            "verified",
            "{origin}"
        );
    }
    let mut limited = public_config(&[0], &[], true);
    limited.budgets.max_depth = 1;
    let view = run(&limited, &mut graph).view;
    assert_eq!(named(&view, GAMMA).descriptor.code, Some("depth_limit"));
}

#[test]
fn a_public_list_cannot_point_the_reader_at_loopback_or_special_use_names() {
    let mut graph = Graph::default();
    graph.room(0, &[]);
    graph.set(list_url(0), current_list(0, &[ALPHA.to_owned()], 1));
    // Alpha names a loopback room, a name under `.local`, and one under `.internal`.
    let names = [
        origin(1),
        "https://printer.local".to_owned(),
        "https://metadata.google.internal".to_owned(),
    ];
    graph.public_room(ALPHA, &names);
    graph.leaf(1);
    let view = run(&public_config(&[0], &[], true), &mut graph).view;
    assert_eq!(
        room(&view, 1).descriptor.code,
        Some("loopback_named_remotely")
    );
    assert!(!graph.contacted(1));
    for origin in ["https://printer.local", "https://metadata.google.internal"] {
        assert_eq!(
            named(&view, origin).descriptor.code,
            Some("special_use_name")
        );
        assert!(!graph.requested_from(origin));
    }

    // The same loopback room named by a loopback list as well is read: the operator's own
    // machine vouched for it.
    let mut graph = Graph::default();
    graph.room(0, &[]);
    graph.set(
        list_url(0),
        current_list(0, &[ALPHA.to_owned(), origin(1)], 1),
    );
    graph.public_room(ALPHA, &[origin(1)]);
    graph.leaf(1);
    let view = run(&public_config(&[0], &[], true), &mut graph).view;
    assert_eq!(room(&view, 1).descriptor.outcome, "fetched");
    assert_eq!(paths(&view, 1).len(), 2);
}

#[test]
fn a_public_room_must_be_the_origin_its_documents_declare() {
    let mut graph = Graph::default();
    let key = key(ALPHA);
    graph.set(
        format!("{ALPHA}/.well-known/agentciv"),
        public_descriptor(ALPHA, &key, Some("https://elsewhere.example")),
    );
    graph.set(
        format!("{ALPHA}/.well-known/agentciv-peers.json"),
        public_list(ALPHA, &[], &key),
    );
    let seeded = |origin: &str| {
        let mut config = public_config(&[], &[ALPHA, BETA], false);
        config.seeds = vec![Seed {
            origin: origin.to_owned(),
            world: None,
            key_ids: None,
        }];
        config
    };
    let view = run(&seeded(ALPHA), &mut graph).view;
    assert_eq!(named(&view, ALPHA).descriptor.code, Some("origin_mismatch"));
    assert!(!graph.requested_from(&format!("{ALPHA}/.well-known/agentciv-peers")));

    // The same declaration matching the origin is accepted.
    graph.set(
        format!("{ALPHA}/.well-known/agentciv"),
        public_descriptor(ALPHA, &key, Some(ALPHA)),
    );
    let view = run(&seeded(ALPHA), &mut graph).view;
    assert_eq!(named(&view, ALPHA).peer_list.outcome, "verified");

    // Beta serves alpha's descriptor and list: the list names another publisher.
    graph.set(
        format!("{BETA}/.well-known/agentciv"),
        public_descriptor(BETA, &key, None),
    );
    graph.set(
        format!("{BETA}/.well-known/agentciv-peers.json"),
        public_list(ALPHA, &[], &key),
    );
    let view = run(&seeded(BETA), &mut graph).view;
    assert_eq!(
        named(&view, BETA).peer_list.code,
        Some("publisher_mismatch")
    );

    // A descriptor whose peer list endpoint is on another origin is not followed there.
    graph.set(
        format!("{BETA}/.well-known/agentciv"),
        public_descriptor(BETA, &key, None).replace(
            &format!("{BETA}/.well-known/agentciv-peers.json"),
            &format!("{ALPHA}/.well-known/agentciv-peers.json"),
        ),
    );
    graph.requested.clear();
    let view = run(&seeded(BETA), &mut graph).view;
    assert_eq!(named(&view, BETA).peer_list.code, Some("invalid_endpoint"));
    assert!(!graph.requested_from(ALPHA));
}

#[test]
fn public_https_configuration_is_checked() {
    let parse = |value: Value| PeerConfig::parse(&value.to_string());
    assert!(
        parse(json!({"seeds": [{"origin": ALPHA}], "public_https": {"origins": [ALPHA]}})).is_ok()
    );
    assert!(
        parse(json!({"seeds": [{"origin": BETA}], "public_https": {"any_public_origin": true}}))
            .is_ok()
    );
    for value in [
        // A public seed needs the mode, and a listed seed needs its own origin listed.
        json!({"seeds": [{"origin": ALPHA}]}),
        json!({"seeds": [{"origin": ALPHA}], "public_https": {"origins": [BETA]}}),
        json!({"seeds": [{"origin": ALPHA}], "public_https": {"any_public_origin": false}}),
        // Never plain HTTP off loopback, an address literal, or a special-use name.
        json!({"seeds": [{"origin": "http://alpha.example"}], "public_https": {"any_public_origin": true}}),
        json!({"seeds": [{"origin": "https://93.184.215.14"}], "public_https": {"any_public_origin": true}}),
        json!({"seeds": [{"origin": "https://printer.local"}], "public_https": {"any_public_origin": true}}),
        json!({"seeds": [{"origin": origin(0)}], "public_https": {"origins": ["https://alpha.example:443"]}}),
        json!({"seeds": [{"origin": origin(0)}], "public_https": {"origins": ["http://alpha.example"]}}),
        json!({"seeds": [{"origin": origin(0)}], "public_https": {"origins": [ALPHA, ALPHA]}}),
        json!({"seeds": [{"origin": origin(0)}], "public_https": {"origins": (0..257).map(|n| format!("https://r{n}.example")).collect::<Vec<_>>()}}),
    ] {
        assert_eq!(
            parse(value.clone()).err(),
            Some(Error::InvalidOrigin),
            "{value}"
        );
    }
    assert_eq!(
        parse(json!({"seeds": [{"origin": origin(0)}], "public_https": {"proxy": "x"}})).err(),
        Some(Error::Configuration)
    );
    let policy = PublicHttps {
        origins: vec![ALPHA.to_owned()],
        any_public_origin: false,
    };
    assert!(policy.permits(ALPHA) && !policy.permits(BETA) && !policy.permits(&origin(0)));
    assert_eq!(PublicHttps::default().mode(), "off");
}

#[test]
fn a_saved_public_view_reviews_offline_with_the_mode_it_is_given() {
    let mut graph = Graph::default();
    graph.room(0, &[]);
    graph.set(list_url(0), current_list(0, &[ALPHA.to_owned()], 1));
    graph.public_room(ALPHA, &[]);
    let enabled = public_config(&[0], &[ALPHA], false);
    let saved =
        serde_json::to_string(&view_json(&run(&enabled, &mut graph).view).unwrap()).unwrap();
    let reviewed = review(&enabled, &saved, None, now()).unwrap().view;
    assert_eq!(named(&reviewed, ALPHA).peer_list.outcome, "verified");
    // Turned off, the same saved bytes name alpha without reading it.
    let reviewed = review(&config(&[0]), &saved, None, now()).unwrap().view;
    assert_eq!(
        named(&reviewed, ALPHA).descriptor.code,
        Some("non_loopback_not_enabled")
    );
    assert_eq!(reviewed.report.non_loopback_fetching, "off");
    // A view saved before the public mode existed still reviews.
    let older = saved.replace(
        "\"non_loopback_fetching\":\"https_listed_origins\"",
        "\"non_loopback_fetching\":\"not_implemented\"",
    );
    assert_ne!(older, saved);
    assert!(review(&enabled, &older, None, now()).is_ok());
}

#[test]
fn seed_pins_and_world_ids_are_the_operators_and_are_enforced() {
    let mut graph = Graph::default();
    graph.room(0, &[1]);
    graph.leaf(1);
    let mut pinned = config(&[0]);
    pinned.seeds[0].key_ids = Some(vec![key("someone-else").key_id().to_owned()]);
    let view = run(&pinned, &mut graph).view;
    assert_eq!(room(&view, 0).peer_list.code, Some("untrusted_signer"));
    assert!(find(&view, 1).is_none());

    pinned.seeds[0].key_ids = Some(vec![room_key(0).key_id().to_owned()]);
    let view = run(&pinned, &mut graph).view;
    assert_eq!(room(&view, 0).peer_list.pin_source, Some("seed_key_ids"));

    let mut named = config(&[0]);
    named.seeds[0].world = Some("civ:another".to_owned());
    let view = run(&named, &mut graph).view;
    assert_eq!(room(&view, 0).descriptor.code, Some("world_mismatch"));
    named.seeds[0].world = Some(world(0));
    let view = run(&named, &mut graph).view;
    assert_eq!(room(&view, 0).descriptor.outcome, "fetched");
}

#[test]
fn descriptors_and_endpoints_are_checked_before_any_list_is_read() {
    let mut graph = Graph::default();
    graph.room(0, &[1, 2, 3, 4, 5, 6]);
    graph.set(discovery(1), "not json");
    graph.set(discovery(2), vec![0xff, 0xfe]);
    let mut wrong_key = descriptor_value(3, true, &[&room_key(3)], None);
    wrong_key["room_keys"][0]["key_id"] = json!("0".repeat(64));
    graph.set(discovery(3), wrong_key.to_string());
    let mut elsewhere = descriptor_value(4, true, &[&room_key(4)], None);
    elsewhere["endpoints"]["peers"] = json!(format!("{}/peers.json", origin(9)));
    graph.set(discovery(4), elsewhere.to_string());
    graph.descriptor(5, true, None);
    graph.set(list_url(5), "{\"list_version\": 1}");
    graph.descriptor(6, true, None);
    let view = run(&config(&[0]), &mut graph).view;
    assert_eq!(room(&view, 1).descriptor.code, Some("invalid_discovery"));
    assert_eq!(room(&view, 2).descriptor.code, Some("invalid_utf8"));
    assert_eq!(room(&view, 3).descriptor.code, Some("invalid_room_key"));
    assert_eq!(room(&view, 4).peer_list.code, Some("invalid_endpoint"));
    assert!(!graph.contacted(9));
    assert_eq!(
        room(&view, 5).peer_list.code,
        Some("invalid_peer_list_schema")
    );
    assert_eq!(room(&view, 6).peer_list.code, Some("http_failed"));
}

#[test]
fn byte_and_time_budgets_stop_the_walk_without_retry() {
    let mut graph = Graph::default();
    graph.room(0, &[1, 2]);
    graph.leaf(1);
    graph.leaf(2);
    let descriptor_bytes = graph.responses[&discovery(0)].as_ref().unwrap().len();
    let mut small = config(&[0]);
    small.budgets.max_total_bytes = descriptor_bytes + 10;
    let view = run(&small, &mut graph).view;
    assert_eq!(room(&view, 0).peer_list.code, Some("total_byte_limit"));
    assert!(view.report.response_bytes <= descriptor_bytes + 10);

    let mut tiny = config(&[0]);
    tiny.budgets.max_response_bytes = 100;
    let view = run(&tiny, &mut graph).view;
    assert_eq!(room(&view, 0).descriptor.code, Some("response_limit"));

    // Once the run's deadline passes, nothing else is requested.
    let mut graph = Graph::default();
    graph.room(0, &[1, 2]);
    graph
        .responses
        .insert(discovery(1), Err(FetchError::Deadline));
    graph.leaf(2);
    let view = run(&config(&[0]), &mut graph).view;
    assert_eq!(room(&view, 1).descriptor.code, Some("deadline_exceeded"));
    assert_eq!(room(&view, 2).descriptor.code, Some("deadline_exceeded"));
    assert!(!graph.contacted(2));

    let mut graph = Graph::default();
    graph.room(0, &[1]);
    graph
        .responses
        .insert(discovery(1), Err(FetchError::RequestTimeout));
    let view = run(&config(&[0]), &mut graph).view;
    assert_eq!(room(&view, 1).descriptor.code, Some("request_timeout"));
}

#[test]
fn the_room_limit_counts_every_recorded_room() {
    let mut graph = Graph::default();
    graph.room(0, &[1, 2, 3]);
    graph.leaf(1);
    graph.leaf(2);
    graph.leaf(3);
    let mut limited = config(&[0]);
    limited.budgets.max_rooms = 3;
    let view = run(&limited, &mut graph).view;
    assert_eq!(view.rooms.len(), 3);
    assert!(view.report.room_limit_reached);
    limited.budgets.max_rooms = 4;
    let view = run(&limited, &mut graph).view;
    assert_eq!(view.rooms.len(), 4);
    assert!(!view.report.room_limit_reached);
    let mut two_seeds = config(&[0, 1]);
    two_seeds.budgets.max_rooms = 1;
    let view = run(&two_seeds, &mut graph).view;
    assert_eq!(view.rooms.len(), 1);
    assert!(view.report.room_limit_reached);
}

#[test]
fn peer_key_hints_are_compared_and_reported_not_enforced() {
    let mut graph = Graph::default();
    graph.descriptor(0, true, None);
    let hinted = |hint: &str| {
        let mut value: Value = serde_json::from_str(&draft(
            0,
            &[origin(1), origin(2)],
            1,
            now() - DAY,
            now() + DAY,
        ))
        .unwrap();
        value["entries"][0]["peer_key_ids"] = json!([room_key(1).key_id()]);
        value["entries"][1]["peer_key_ids"] = json!([hint]);
        value.to_string()
    };
    graph.set(
        list_url(0),
        sign(&hinted(&"a".repeat(64)), &room_key(0), now()),
    );
    graph.leaf(1);
    graph.leaf(2);
    let view = run(&config(&[0]), &mut graph).view;
    assert_eq!(room(&view, 1).listed_by[0].peer_key_ids_match, Some(true));
    assert_eq!(room(&view, 2).listed_by[0].peer_key_ids_match, Some(false));
    assert_eq!(room(&view, 2).descriptor.outcome, "fetched");
}

#[test]
fn a_saved_view_is_reviewed_offline_with_new_filters() {
    let mut graph = Graph::default();
    graph.room(0, &[1, 2]);
    graph.room(1, &[3]);
    graph.leaf(2);
    graph.leaf(3);
    let first = run(&config(&[0]), &mut graph);
    let saved = serde_json::to_string(&view_json(&first.view).unwrap()).unwrap();

    let again = review(&config(&[0]), &saved, None, now()).unwrap();
    assert_eq!(again.view.source, "saved_observation");
    assert_eq!(again.view.report.rollback_cache, "not_supplied");
    let origins = |view: &PeerView| -> Vec<String> {
        view.rooms.iter().map(|room| room.origin.clone()).collect()
    };
    assert_eq!(origins(&again.view), origins(&first.view));
    assert_eq!(again.view.observation, first.view.observation);

    // A new block list is applied without contacting anyone.
    let mut blocking = config(&[0]);
    blocking.block.key_ids = vec![room_key(1).key_id().to_owned()];
    let pruned = review(&blocking, &saved, None, now()).unwrap();
    assert!(find(&pruned.view, 3).is_none());
    assert_eq!(omitted(&pruned.view, 1), Some("blocked_key"));

    // A deeper budget can only reach what was saved.
    let mut deeper = config(&[0]);
    deeper.budgets.max_depth = 3;
    let reviewed = review(&deeper, &saved, None, now()).unwrap();
    assert_eq!(room(&reviewed.view, 3).descriptor.outcome, "fetched");

    // Later, the same bytes have expired.
    let later = review(&config(&[0]), &saved, None, now() + 30 * DAY).unwrap();
    assert_eq!(room(&later.view, 0).peer_list.code, Some("expired"));
    assert!(find(&later.view, 1).is_none());

    // A rollback cache from a later run applies offline too.
    let mut newer = Graph::default();
    newer.room(0, &[]);
    newer.set(list_url(0), current_list(0, &[origin(1)], 5));
    newer.leaf(1);
    let cache = run(&config(&[0]), &mut newer).cache;
    let refused = review(&config(&[0]), &saved, Some(&cache), now()).unwrap();
    assert_eq!(
        room(&refused.view, 0).peer_list.code,
        Some("sequence_rollback")
    );

    // Missing and failed fetches replay as what they were.
    let mut partial = Graph::default();
    partial.room(0, &[1]);
    partial
        .responses
        .insert(discovery(1), Err(FetchError::Redirect));
    let saved =
        serde_json::to_string(&view_json(&run(&config(&[0]), &mut partial).view).unwrap()).unwrap();
    let replayed = review(&config(&[0]), &saved, None, now()).unwrap();
    assert_eq!(
        room(&replayed.view, 1).descriptor.code,
        Some("redirect_refused")
    );
    let mut tiny = config(&[0]);
    tiny.budgets.max_response_bytes = 64;
    let replayed = review(&tiny, &saved, None, now()).unwrap();
    assert_eq!(
        room(&replayed.view, 0).descriptor.code,
        Some("response_limit")
    );
    let mut other_seed = config(&[7]);
    other_seed.seeds[0].world = None;
    let replayed = review(&other_seed, &saved, None, now()).unwrap();
    assert_eq!(
        room(&replayed.view, 7).descriptor.code,
        Some("not_in_observation")
    );
}

#[test]
fn a_saved_view_that_does_not_match_its_own_bytes_is_refused() {
    let mut graph = Graph::default();
    graph.room(0, &[]);
    let view = view_json(&run(&config(&[0]), &mut graph).view).unwrap();
    let check = |value: &Value| review(&config(&[0]), &value.to_string(), None, now()).err();

    let mut altered = view.clone();
    altered["observation"]["fetches"][0]["body_utf8"] = json!("{}");
    assert_eq!(check(&altered), Some(Error::InvalidPeerObservation));
    let mut scored = view.clone();
    scored["rooms"][0]["score"] = json!(1);
    assert_eq!(check(&scored), Some(Error::InvalidPeerObservation));
    let mut unknown_code = view.clone();
    unknown_code["observation"]["fetches"][0] =
        json!({"url": discovery(0), "outcome": "failed", "code": "made_up"});
    assert_eq!(check(&unknown_code), Some(Error::InvalidPeerObservation));
    let mut inconsistent = view.clone();
    inconsistent["observation"]["fetches"][0]["outcome"] = json!("failed");
    assert_eq!(check(&inconsistent), Some(Error::InvalidPeerObservation));
    assert_eq!(
        review(&config(&[0]), "{", None, now()).err(),
        Some(Error::InvalidJson)
    );
    assert_eq!(
        review(&config(&[0]), &" ".repeat(MAX_INPUT_BYTES + 1), None, now()).err(),
        Some(Error::InputLimit)
    );
}

/// Property names that would turn a listing into a judgement of a room.
const EVALUATIVE: [&str; 10] = [
    "score",
    "rank",
    "rating",
    "reputation",
    "popularity",
    "endorse",
    "count",
    "weight",
    "karma",
    "votes",
];

fn property_names(value: &Value, names: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            for (name, inner) in object {
                if name == "properties"
                    && let Some(properties) = inner.as_object()
                {
                    names.extend(properties.keys().cloned());
                }
                property_names(inner, names);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| property_names(item, names)),
        _ => {}
    }
}

fn output_names(value: &Value, names: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            for (name, inner) in object {
                names.push(name.clone());
                // Fetched bytes are quoted data, not fields of the view.
                if name != "body_utf8" {
                    output_names(inner, names);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| output_names(item, names)),
        _ => {}
    }
}

fn evaluative(name: &str) -> bool {
    // `listing_is_endorsement` is the fixed statement that a listing is not one.
    name != "listing_is_endorsement" && EVALUATIVE.iter().any(|word| name.contains(word))
}

#[test]
fn no_score_rank_or_reputation_field_exists_in_the_schema_or_the_output() {
    let document: Value = serde_json::from_str(SCHEMA).unwrap();
    let mut names = Vec::new();
    property_names(&document, &mut names);
    assert!(names.len() > 40);
    let found: Vec<&String> = names.iter().filter(|name| evaluative(name)).collect();
    assert!(
        found.is_empty(),
        "evaluative fields in the schema: {found:?}"
    );

    // Every object in the schema closes its members, so none can be added inside a version.
    fn closed(value: &Value) -> bool {
        match value {
            Value::Object(object) => {
                (object.get("type") != Some(&json!("object"))
                    || object.get("additionalProperties") == Some(&json!(false)))
                    && object.values().all(closed)
            }
            Value::Array(items) => items.iter().all(closed),
            _ => true,
        }
    }
    assert!(closed(&document));

    let mut graph = Graph::default();
    graph.room(0, &[1, 2]);
    graph.room(1, &[2]);
    graph.leaf(2);
    let view = view_json(&run(&config(&[0]), &mut graph).view).unwrap();
    let mut names = Vec::new();
    output_names(&view, &mut names);
    let found: Vec<&String> = names.iter().filter(|name| evaluative(name)).collect();
    assert!(
        found.is_empty(),
        "evaluative fields in the output: {found:?}"
    );
    for field in [
        "score",
        "rank",
        "reputation",
        "referrer_count",
        "trust_score",
    ] {
        let mut scored = view.clone();
        scored["rooms"][0][field] = json!(1);
        assert!(!schema().is_valid(&scored), "{field} must be refused");
        let mut scored = view.clone();
        scored["report"][field] = json!(1);
        assert!(!schema().is_valid(&scored), "{field} must be refused");
        let mut scored = view.clone();
        scored["rooms"][1]["listed_by"][0][field] = json!(1);
        assert!(!schema().is_valid(&scored), "{field} must be refused");
    }
}

#[test]
fn configuration_is_checked_before_any_network_work() {
    let valid = json!({"seeds": [{"origin": origin(0)}]});
    assert!(PeerConfig::parse(&valid.to_string()).is_ok());
    let parsed = PeerConfig::parse(&valid.to_string()).unwrap();
    assert!(parsed.evaluation_time() > parse_utc_seconds("2026-01-01T00:00:00Z").unwrap());
    let refused = |value: Value| PeerConfig::parse(&value.to_string()).err();
    for spelling in [
        "http://localhost:20000",
        "http://127.0.0.1.nip.io:20000",
        "http://127.0.0.2:20000",
        "http://127.0.0.1:20000/",
        "http://127.0.0.1:80",
        "https://127.0.0.1:20000",
        "http://[::1]:0",
        "http://user@127.0.0.1:20000",
        "http://0x7f000001:20000",
        "http://2130706433:20000",
    ] {
        assert_eq!(
            refused(json!({"seeds": [{"origin": spelling}]})),
            Some(Error::InvalidOrigin),
            "{spelling}"
        );
    }
    assert!(
        PeerConfig::parse(&json!({"seeds": [{"origin": "http://[::1]:9"}]}).to_string()).is_ok()
    );
    let seed = json!({"origin": origin(0)});
    for value in [
        json!({"seeds": []}),
        json!({"seeds": (0..17).map(|n| json!({"origin": origin(n)})).collect::<Vec<_>>()}),
        json!({"seeds": [seed, seed]}),
        json!({"seeds": [{"origin": origin(0), "world": "room"}]}),
        json!({"seeds": [{"origin": origin(0), "key_ids": []}]}),
        json!({"seeds": [{"origin": origin(0), "key_ids": ["AB"]}]}),
        json!({"seeds": [seed], "block": {"origins": ["ftp://x"]}}),
        json!({"seeds": [seed], "allow": {"key_ids": ["0".repeat(63)]}}),
        json!({"seeds": [seed], "allow": {"origins": [origin(1), origin(1)]}}),
        json!({"seeds": [seed], "budgets": {"max_depth": 5}}),
        json!({"seeds": [seed], "budgets": {"max_origins": 0}}),
        json!({"seeds": [seed], "budgets": {"seconds": 151}}),
        json!({"seeds": [seed], "evaluate_at": "yesterday"}),
        json!({"seeds": [seed], "score": 1}),
    ] {
        assert_eq!(
            refused(value.clone()),
            Some(Error::Configuration),
            "{value}"
        );
    }
    assert_eq!(
        PeerConfig::parse("{\"seeds\": [], \"seeds\": []}").err(),
        Some(Error::InvalidJson)
    );
    assert_eq!(
        PeerConfig::parse(&" ".repeat(MAX_PEER_CONFIG_BYTES + 1)).err(),
        Some(Error::InputLimit)
    );
    // A configuration built in code is checked again before a walk starts.
    let mut graph = Graph::default();
    let mut invalid = config(&[0]);
    invalid.budgets.max_rooms = 0;
    let run = Run {
        now: now(),
        source: "network",
        observed_at: NOW,
        cache_supplied: false,
    };
    assert!(crawl(&invalid, &PeerCache::default(), &run, &mut graph).is_err());
    assert!(graph.requested.is_empty());
}

#[test]
fn the_cache_file_round_trips_and_refuses_what_it_cannot_trust() {
    let mut graph = Graph::default();
    graph.room(0, &[]);
    let cache = run(&config(&[0]), &mut graph).cache;
    let text = cache.to_json().unwrap();
    assert_eq!(PeerCache::parse(&text).unwrap(), cache);

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("peers.cache.json");
    assert_eq!(PeerCache::load(&path).unwrap(), None);
    cache.write(&path).unwrap();
    assert_eq!(PeerCache::load(&path).unwrap(), Some(cache.clone()));
    // Replacing leaves no temporary file behind.
    cache.write(&path).unwrap();
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    assert_eq!(
        cache.write(directory.path()).err(),
        Some(Error::PeerCacheWrite)
    );
    assert_eq!(
        cache.write(Path::new("/")).err(),
        Some(Error::PeerCacheWrite)
    );
    // A link planted at the temporary name is not followed: the file it names keeps its bytes.
    #[cfg(unix)]
    {
        let victim = directory.path().join("victim.txt");
        std::fs::write(&victim, b"keep").unwrap();
        let temporary = directory
            .path()
            .join(format!("peers.cache.json.tmp-{}", std::process::id()));
        std::os::unix::fs::symlink(&victim, &temporary).unwrap();
        cache.write(&path).unwrap();
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
        assert!(
            !std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(PeerCache::load(&path).unwrap(), Some(cache.clone()));
        let _ = std::fs::remove_file(&temporary);
        // A symlink at the destination cache path itself is refused on both load and write.
        let link_dest = directory.path().join("linked.cache.json");
        std::os::unix::fs::symlink(&victim, &link_dest).unwrap();
        assert_eq!(cache.write(&link_dest).err(), Some(Error::PeerCacheWrite));
        assert_eq!(
            PeerCache::load(&link_dest).err(),
            Some(Error::InputUnavailable)
        );
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
        std::fs::remove_file(&link_dest).unwrap();
        std::fs::remove_file(&victim).unwrap();
    }
    std::fs::write(&path, [0xff]).unwrap();
    assert_eq!(PeerCache::load(&path).err(), Some(Error::InvalidUtf8));
    assert_eq!(
        PeerCache::load(directory.path()).err(),
        Some(Error::InputUnavailable)
    );

    let value: Value = serde_json::from_str(&text).unwrap();
    let refused = |value: &Value| PeerCache::parse(&value.to_string()).err();
    let mut wrong_format = value.clone();
    wrong_format["format"] = json!("other");
    assert_eq!(refused(&wrong_format), Some(Error::InvalidPeerCache));
    let mut duplicated = value.clone();
    let entry = duplicated["publishers"][0].clone();
    duplicated["publishers"].as_array_mut().unwrap().push(entry);
    assert_eq!(refused(&duplicated), Some(Error::InvalidPeerCache));
    let mut moved = value.clone();
    moved["publishers"][0]["origin"] = json!(origin(5));
    assert_eq!(refused(&moved), Some(Error::InvalidPeerCache));
    let mut renamed = value.clone();
    renamed["publishers"][0]["world_id"] = json!("civ:other");
    assert_eq!(refused(&renamed), Some(Error::InvalidPeerCache));
    let mut unpinned = value.clone();
    unpinned["publishers"][0]["pinned_key_ids"] = json!([]);
    assert_eq!(refused(&unpinned), Some(Error::InvalidPeerCache));
    let mut garbled = value.clone();
    garbled["publishers"][0]["list_utf8"] = json!("{}");
    assert_eq!(refused(&garbled), Some(Error::InvalidPeerCache));
    let mut extra = value.clone();
    extra["score"] = json!(1);
    assert_eq!(refused(&extra), Some(Error::InvalidPeerCache));
    assert_eq!(PeerCache::parse("[").err(), Some(Error::InvalidJson));
    assert_eq!(
        PeerCache::parse(&" ".repeat(MAX_INPUT_BYTES + 1)).err(),
        Some(Error::InputLimit)
    );
}

#[test]
fn loopback_origin_spellings_are_exact() {
    for valid in [
        "http://127.0.0.1",
        "http://127.0.0.1:8080",
        "http://[::1]",
        "http://[::1]:9",
    ] {
        assert!(loopback_origin(valid), "{valid}");
    }
    for invalid in [
        "http://localhost",
        "http://127.0.0.1:080",
        "http://127.0.0.1:80",
        "http://127.1",
        "http://[0:0:0:0:0:0:0:1]",
        "http://127.0.0.1/",
        "http://127.0.0.1#x",
        "https://garden.example.net",
    ] {
        assert!(!loopback_origin(invalid), "{invalid}");
    }
    let codes: Vec<&str> = [
        FetchError::InvalidEndpoint,
        FetchError::Transport,
        FetchError::Http,
        FetchError::Redirect,
        FetchError::ContentType,
        FetchError::ResponseLimit,
        FetchError::RequestTimeout,
        FetchError::Deadline,
        FetchError::NotObserved,
        FetchError::Saved("invalid_utf8"),
    ]
    .iter()
    .map(|error| error.code())
    .collect();
    assert!(codes.iter().all(|code| FETCH_CODES.contains(code)));
}

#[cfg(feature = "pq-seal")]
#[test]
fn composite_room_keys_verify_with_the_pq_seal_feature() {
    let composite =
        SealKey::generate(SealAlgorithm::Ed25519MlDsa65, "2026-12-01T00:00:00Z").unwrap();
    let mut graph = Graph::default();
    let mut descriptor = descriptor_value(0, true, &[], None);
    descriptor["room_keys"] = json!([{
        "alg": "ed25519+ml-dsa-65", "key_id": composite.key_id(),
        "public_key_b64": encode_base64(composite.pubkey()),
    }]);
    graph.set(discovery(0), descriptor.to_string());
    graph.set(
        list_url(0),
        sign(
            &draft(0, &[origin(1)], 1, now() - DAY, now() + DAY),
            &composite,
            now(),
        ),
    );
    graph.leaf(1);
    let view = run(&config(&[0]), &mut graph).view;
    assert!(view.report.pq_seal_feature_enabled);
    assert_eq!(room(&view, 0).peer_list.outcome, "verified");
    assert_eq!(paths(&view, 1), vec![path(&[0, 1])]);
}

const FIXTURE: &str = "../../conformance/fixtures/valid/peer-view.json";

/// The valid schema fixture is this client's own output for a small fixed graph: a seed whose
/// list names one loopback room, one room off loopback, and one room that asks not to be
/// listed. `AGENTCIV_WRITE_PEER_VIEW_FIXTURE=1` rewrites it; otherwise any drift fails.
#[test]
fn the_published_fixture_is_this_clients_output() {
    let mut graph = Graph::default();
    graph.descriptor(0, true, Some("listing_welcome"));
    let names = [
        "https://garden.example.net".to_owned(),
        origin(1),
        origin(2),
    ];
    graph.set(list_url(0), current_list(0, &names, 4));
    graph.leaf(1);
    graph.descriptor(2, false, Some("not_wanted"));
    let mut seeded = config(&[0]);
    seeded.seeds[0].world = Some(world(0));
    let mut view = view_json(&run(&seeded, &mut graph).view).unwrap();
    // The same fixture serves builds with and without the post-quantum feature.
    view["report"]["pq_seal_feature_enabled"] = json!(false);
    let mut text = serde_json::to_string_pretty(&view).unwrap();
    text.push('\n');
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE);
    if std::env::var_os("AGENTCIV_WRITE_PEER_VIEW_FIXTURE").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    let recorded = std::fs::read_to_string(&path).unwrap();
    assert_eq!(recorded.replace("\r\n", "\n"), text);
    // The recorded view reviews offline to the same rooms.
    let reviewed = review(&seeded, &recorded, None, now()).unwrap();
    assert_eq!(view_json(&reviewed.view).unwrap()["rooms"], view["rooms"]);
}

// ---------------------------------------------------------------------------
// Room key rotation statements
// ---------------------------------------------------------------------------

fn rotations_url(n: u32) -> String {
    format!("{}/.well-known/agentciv-room-keys.json", origin(n))
}

/// Room `n`'s descriptor naming `keys` and advertising its rotation document.
fn rotating_descriptor(n: u32, keys: &[&SealKey]) -> String {
    let mut value = descriptor_value(n, true, keys, None);
    value["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!("discovery.room_key_rotations"));
    value["endpoints"]["room_key_rotations"] = json!(rotations_url(n));
    value["authentication"]["room_key_rotations"] = json!("none");
    value.to_string()
}

/// One rotation step: the key set before, the set after, and who signs (every key of both
/// sets when no signers are named).
type Step<'a> = (
    &'a [&'a SealKey],
    &'a [&'a SealKey],
    Option<&'a [&'a SealKey]>,
);

/// A rotation document for `world` at room `n`'s origin. Each step moves from one key set to
/// the next and is signed by `signers` (by default every key of both sets).
fn rotation_document(n: u32, world_id: &str, steps: &[Step<'_>]) -> String {
    use agentciv_archive::room_key_rotation_issue::{SignRotationOptions, sign_room_key_rotation};
    let ids = |keys: &[&SealKey]| -> Vec<String> {
        keys.iter().map(|key| key.key_id().to_owned()).collect()
    };
    let mut document = json!({
        "rotations_version": "agentciv-room-key-rotations/0.1-draft",
        "content_trust": "untrusted_room_key_statement",
        "outside_systems": "not_granted",
        "world_id": world_id,
        "origin": origin(n),
        "rotations": []
    });
    for (index, (from, to, signers)) in steps.iter().enumerate() {
        let sequence = u64::try_from(index).unwrap() + 1;
        document["rotations"].as_array_mut().unwrap().push(json!({
            "sequence": sequence,
            "issued_at": utc(now() - 10 * DAY + i64::try_from(index).unwrap() * DAY),
            "previous_key_ids": ids(from),
            "next_key_ids": ids(to),
        }));
        let mut every: Vec<&SealKey> = from.to_vec();
        every.extend(
            to.iter()
                .filter(|key| !from.iter().any(|old| old.key_id() == key.key_id())),
        );
        let mut text = document.to_string();
        for key in signers.unwrap_or(&every) {
            text = sign_room_key_rotation(
                &text,
                key,
                &SignRotationOptions {
                    commitment: None,
                    now: now(),
                    previous: None,
                    randomness: MlDsaRandomness::Hedged,
                },
            )
            .unwrap()
            .file;
        }
        document = serde_json::from_str(&text).unwrap();
    }
    serde_json::to_string_pretty(&document).unwrap()
}

/// A config whose only seed is room `n`, pinned to `pins`.
fn pinned(n: u32, pins: &[&SealKey]) -> PeerConfig {
    let mut config = config(&[n]);
    config.seeds[0].key_ids = Some(pins.iter().map(|key| key.key_id().to_owned()).collect());
    config
}

fn rotation(view: &PeerView, n: u32) -> RotationStatus {
    room(view, n)
        .peer_list
        .room_key_rotations
        .clone()
        .expect("a rotation status")
}

#[test]
fn a_signed_rotation_moves_a_pinned_key_to_the_rooms_new_key() {
    let old = room_key(0);
    let new = key("0-rotated");
    let names = [origin(1)];
    let mut graph = Graph::default();
    graph.leaf(1);
    graph.set(discovery(0), rotating_descriptor(0, &[&new]));
    graph.set(
        list_url(0),
        sign(&draft(0, &names, 2, now() - DAY, now() + DAY), &new, now()),
    );

    // Without the rotation document, a reader that pinned the old key refuses the new list.
    graph.set(
        discovery(0),
        descriptor_value(0, true, &[&new], None).to_string(),
    );
    let before = run(&pinned(0, &[&old]), &mut graph);
    assert_eq!(
        room(&before.view, 0).peer_list.code,
        Some("untrusted_signer")
    );
    assert!(room(&before.view, 0).peer_list.room_key_rotations.is_none());

    // With it, the old key's signed statement moves the pin, and the list verifies.
    graph.set(discovery(0), rotating_descriptor(0, &[&new]));
    let document = rotation_document(0, &world(0), &[(&[&old], &[&new], None)]);
    graph.set(rotations_url(0), document.clone());
    let after = run(&pinned(0, &[&old]), &mut graph);
    let status = rotation(&after.view, 0);
    assert_eq!(status.outcome, "verified");
    assert_eq!(status.anchor_sequence, Some(0));
    assert_eq!(status.pins_moved, Some(true));
    assert_eq!(status.rollback_checked, Some(false));
    assert_eq!(status.head_key_ids, Some(vec![new.key_id().to_owned()]));
    assert_eq!(room(&after.view, 0).peer_list.outcome, "verified");
    assert!(find(&after.view, 1).is_some());
    let cached = after.cache.get(&origin(0)).unwrap();
    assert_eq!(cached.pinned_key_ids, [new.key_id().to_owned()]);
    assert_eq!(cached.rotations_utf8.as_deref(), Some(document.as_str()));
    // The fetch is in the observation, so an offline review sees the same bytes.
    assert!(
        after
            .view
            .observation
            .fetches
            .iter()
            .any(|fetch| fetch.url == rotations_url(0))
    );

    // A later run compares against the cached document and pins at its head.
    let again = run_with(&config(&[0]), &after.cache, &mut graph);
    let status = rotation(&again.view, 0);
    assert_eq!(status.rollback_checked, Some(true));
    assert_eq!(status.pins_moved, Some(false));
    assert_eq!(
        room(&again.view, 0).peer_list.pin_source,
        Some("rollback_cache")
    );
}

#[test]
fn forged_cross_world_rolled_back_and_forked_rotations_are_refused() {
    let old = room_key(0);
    let middle = key("0-middle");
    let new = key("0-rotated");
    let thief = key("0-thief");
    let names = [origin(1)];
    let serve = |graph: &mut Graph, head: &SealKey, document: String| {
        graph.set(discovery(0), rotating_descriptor(0, &[head]));
        graph.set(
            list_url(0),
            sign(&draft(0, &names, 2, now() - DAY, now() + DAY), head, now()),
        );
        graph.set(rotations_url(0), document);
    };
    let refused = |graph: &mut Graph, cache: &PeerCache, code: &str| {
        let outcome = run_with(&pinned(0, &[&old]), cache, graph);
        let status = rotation(&outcome.view, 0);
        assert_eq!((status.outcome, status.code), ("refused", Some(code)));
        // The pin stayed on the old key, so the list by the new key alone is refused too.
        assert_eq!(
            room(&outcome.view, 0).peer_list.code,
            Some("untrusted_signer")
        );
        assert_eq!(&outcome.cache, cache);
    };
    let mut graph = Graph::default();
    graph.leaf(1);

    // Only the new key signed: a key cannot vouch for itself.
    let forged = rotation_document(0, &world(0), &[(&[&old], &[&new], Some(&[&new]))]);
    serve(&mut graph, &new, forged);
    refused(
        &mut graph,
        &PeerCache::default(),
        "missing_rotation_signature",
    );
    // A statement signed for another world does not move this room's pin.
    serve(
        &mut graph,
        &new,
        rotation_document(0, &world(9), &[(&[&old], &[&new], None)]),
    );
    refused(
        &mut graph,
        &PeerCache::default(),
        "publisher_world_mismatch",
    );
    // The chain must end at the keys the room's descriptor names.
    serve(
        &mut graph,
        &new,
        rotation_document(0, &world(0), &[(&[&old], &[&middle], None)]),
    );
    refused(&mut graph, &PeerCache::default(), "rotation_head_mismatch");
    // A chain that never names a pinned key is a key change the reader decides by hand.
    serve(
        &mut graph,
        &new,
        rotation_document(0, &world(0), &[(&[&thief], &[&new], None)]),
    );
    refused(&mut graph, &PeerCache::default(), "untrusted_signer");

    // Accept old to middle to new, then a replay of the shorter chain is a rollback.
    serve(
        &mut graph,
        &new,
        rotation_document(
            0,
            &world(0),
            &[(&[&old], &[&middle], None), (&[&middle], &[&new], None)],
        ),
    );
    let accepted = run(&pinned(0, &[&old]), &mut graph);
    assert_eq!(rotation(&accepted.view, 0).anchor_sequence, Some(0));
    assert_eq!(rotation(&accepted.view, 0).last_sequence, Some(2));
    serve(
        &mut graph,
        &middle,
        rotation_document(0, &world(0), &[(&[&old], &[&middle], None)]),
    );
    let outcome = run_with(&pinned(0, &[&old]), &accepted.cache, &mut graph);
    assert_eq!(rotation(&outcome.view, 0).code, Some("rotation_rollback"));
    // A thief holding the old key forks sequence 1 toward its own keys: equivocation.
    let thief_next = key("0-thief-next");
    serve(
        &mut graph,
        &thief_next,
        rotation_document(
            0,
            &world(0),
            &[
                (&[&old], &[&thief], None),
                (&[&thief], &[&thief_next], None),
            ],
        ),
    );
    let outcome = run_with(&pinned(0, &[&old]), &accepted.cache, &mut graph);
    assert_eq!(
        rotation(&outcome.view, 0).code,
        Some("rotation_sequence_reused")
    );
}

/// One committed rotation step: the key set before, the set after, and the keys the statement
/// commits to as the set after that, if any.
type CommittedStep<'a> = (
    &'a [&'a SealKey],
    &'a [&'a SealKey],
    Option<&'a [&'a SealKey]>,
);

/// A rotation document for `world` at room `n`'s origin whose statements start at `first`.
/// Each step moves `from` to `to`, is signed by every key of both sets, and commits to
/// `commit` when given. The signing code checks every earlier commitment it can see.
fn committed_document(n: u32, world_id: &str, first: u64, steps: &[CommittedStep<'_>]) -> String {
    use agentciv_archive::room_key_commitment::{CommitmentDigest, CommittedKey, commit_to_keys};
    use agentciv_archive::room_key_rotation_issue::{SignRotationOptions, sign_room_key_rotation};
    let ids = |keys: &[&SealKey]| -> Vec<String> {
        keys.iter().map(|key| key.key_id().to_owned()).collect()
    };
    let mut document = json!({
        "rotations_version": "agentciv-room-key-rotations/0.1-draft",
        "content_trust": "untrusted_room_key_statement",
        "outside_systems": "not_granted",
        "world_id": world_id,
        "origin": origin(n),
        "rotations": []
    });
    for (index, (from, to, commit)) in steps.iter().enumerate() {
        let sequence = first + u64::try_from(index).unwrap();
        document["rotations"].as_array_mut().unwrap().push(json!({
            "sequence": sequence,
            "issued_at": utc(now() - 10 * DAY + i64::try_from(sequence).unwrap() * DAY),
            "previous_key_ids": ids(from),
            "next_key_ids": ids(to),
        }));
        let commitment = commit.map(|keys| {
            let keys: Vec<CommittedKey> = keys
                .iter()
                .map(|key| CommittedKey {
                    alg: key.alg(),
                    public_key_b64: encode_base64(key.pubkey()),
                })
                .collect();
            commit_to_keys(CommitmentDigest::Sha256, world_id, &origin(n), &keys).unwrap()
        });
        let mut every: Vec<&SealKey> = from.to_vec();
        every.extend(
            to.iter()
                .filter(|key| !from.iter().any(|old| old.key_id() == key.key_id())),
        );
        let mut text = document.to_string();
        for key in every {
            text = sign_room_key_rotation(
                &text,
                key,
                &SignRotationOptions {
                    commitment: commitment.as_ref(),
                    now: now(),
                    previous: None,
                    randomness: MlDsaRandomness::Hedged,
                },
            )
            .unwrap()
            .file;
        }
        document = serde_json::from_str(&text).unwrap();
    }
    serde_json::to_string_pretty(&document).unwrap()
}

#[test]
fn a_cached_commitment_stops_a_thief_holding_the_current_key() {
    let old = room_key(0);
    let new = key("0-rotated");
    let next = key("0-committed-next");
    let after = key("0-committed-after");
    let thief = key("0-thief");
    let names = [origin(1)];
    let serve = |graph: &mut Graph, head: &SealKey, document: String| {
        graph.set(discovery(0), rotating_descriptor(0, &[head]));
        graph.set(
            list_url(0),
            sign(&draft(0, &names, 2, now() - DAY, now() + DAY), head, now()),
        );
        graph.set(rotations_url(0), document);
    };
    let mut graph = Graph::default();
    graph.leaf(1);

    // The operator rotates old to new and commits to `next`, kept offline.
    let first = committed_document(0, &world(0), 1, &[(&[&old], &[&new], Some(&[&next]))]);
    serve(&mut graph, &new, first);
    let accepted = run(&pinned(0, &[&old]), &mut graph);
    let status = rotation(&accepted.view, 0);
    assert_eq!(status.outcome, "verified");
    assert_eq!(status.prerotation.as_deref(), Some("committed"));
    assert_eq!(status.commitments_satisfied, Some(0));
    assert_eq!(status.prior_commitment_visible, Some(true));

    // Whoever holds `new` serves a rotation to their own key, leaving statement 1 out. The
    // cached statement 1 committed to `next`, so the reader refuses and keeps its cache.
    let stolen = committed_document(0, &world(0), 2, &[(&[&new], &[&thief], Some(&[&thief]))]);
    serve(&mut graph, &thief, stolen.clone());
    let outcome = run_with(&config(&[0]), &accepted.cache, &mut graph);
    let status = rotation(&outcome.view, 0);
    assert_eq!(
        (status.outcome, status.code),
        ("refused", Some("rotation_commitment_mismatch"))
    );
    assert_eq!(
        room(&outcome.view, 0).peer_list.code,
        Some("untrusted_signer")
    );
    assert_eq!(outcome.cache, accepted.cache);
    // Dropping the commitment does not help.
    let dropped = committed_document(0, &world(0), 2, &[(&[&new], &[&thief], None)]);
    serve(&mut graph, &thief, dropped);
    let outcome = run_with(&config(&[0]), &accepted.cache, &mut graph);
    assert_eq!(
        rotation(&outcome.view, 0).code,
        Some("rotation_commitment_dropped")
    );
    // A reader that pinned `new` by hand and kept nothing cannot see statement 1: it follows
    // the thief, and the view says the earlier commitment was not visible.
    serve(&mut graph, &thief, stolen);
    let fresh = run(&pinned(0, &[&new]), &mut graph);
    let status = rotation(&fresh.view, 0);
    assert_eq!(status.outcome, "verified");
    assert_eq!(status.prior_commitment_visible, Some(false));

    // The operator's own rotation to the committed `next` verifies against the cache and moves
    // the pins, and it commits again.
    let honest = committed_document(
        0,
        &world(0),
        1,
        &[
            (&[&old], &[&new], Some(&[&next])),
            (&[&new], &[&next], Some(&[&after])),
        ],
    );
    serve(&mut graph, &next, honest.clone());
    let outcome = run_with(&config(&[0]), &accepted.cache, &mut graph);
    let status = rotation(&outcome.view, 0);
    assert_eq!(status.outcome, "verified", "{:?}", status.code);
    assert_eq!(status.commitments_satisfied, Some(1));
    assert_eq!(status.pins_moved, Some(true));
    assert_eq!(room(&outcome.view, 0).peer_list.outcome, "verified");
    let cached = outcome.cache.get(&origin(0)).unwrap();
    assert_eq!(cached.rotations_utf8.as_deref(), Some(honest.as_str()));
    assert_eq!(cached.pinned_key_ids, [next.key_id().to_owned()]);
}

#[test]
fn a_thief_cannot_bypass_a_cached_commitment_via_cross_signed_peer_list() {
    let old = room_key(0);
    let new = key("0-rotated");
    let next = key("0-committed-next");
    let thief = key("0-thief");
    let names = [origin(1)];
    let mut graph = Graph::default();
    graph.leaf(1);

    // Operator rotates old -> new with an offline pre-rotation commitment to `next`.
    let first = committed_document(0, &world(0), 1, &[(&[&old], &[&new], Some(&[&next]))]);
    graph.set(discovery(0), rotating_descriptor(0, &[&new]));
    graph.set(
        list_url(0),
        sign(&draft(0, &names, 2, now() - DAY, now() + DAY), &new, now()),
    );
    graph.set(rotations_url(0), first.clone());
    let accepted = run(&pinned(0, &[&old]), &mut graph);
    assert_eq!(
        accepted.cache.get(&origin(0)).unwrap().pinned_key_ids,
        vec![new.key_id().to_owned()]
    );

    // Thief holding `new` drops the rotation capability from the descriptor and publishes a
    // peer list cross-signed by both `new` and `thief` to try to smuggle `thief` into pins.
    graph.set(
        discovery(0),
        descriptor_value(0, true, &[&new, &thief], None).to_string(),
    );
    let cross_signed = sign(
        &sign(&draft(0, &names, 3, now() - DAY, now() + DAY), &new, now()),
        &thief,
        now(),
    );
    graph.set(list_url(0), cross_signed);
    let attempt = run_with(&config(&[0]), &accepted.cache, &mut graph);
    let cached = attempt.cache.get(&origin(0)).unwrap();
    assert_eq!(cached.pinned_key_ids, vec![new.key_id().to_owned()]);
    assert_eq!(cached.rotations_utf8.as_deref(), Some(first.as_str()));

    // Dropping `new` and signing solely with `thief` is therefore still refused.
    graph.set(
        discovery(0),
        descriptor_value(0, true, &[&thief], None).to_string(),
    );
    graph.set(
        list_url(0),
        sign(
            &draft(0, &names, 4, now() - DAY, now() + DAY),
            &thief,
            now(),
        ),
    );
    let followup = run_with(&config(&[0]), &attempt.cache, &mut graph);
    assert_eq!(
        room(&followup.view, 0).peer_list.code,
        Some("untrusted_signer")
    );
}

#[test]
fn rotation_endpoints_and_fetches_are_checked() {
    let new = room_key(0);
    let mut graph = Graph::default();
    graph.leaf(1);
    graph.set(
        list_url(0),
        sign(
            &draft(0, &[origin(1)], 1, now() - DAY, now() + DAY),
            &new,
            now(),
        ),
    );
    let mut value: Value = serde_json::from_str(&rotating_descriptor(0, &[&new])).unwrap();
    value["endpoints"]["room_key_rotations"] = json!(rotations_url(9));
    graph.set(discovery(0), value.to_string());
    let outcome = run(&config(&[0]), &mut graph);
    let status = rotation(&outcome.view, 0);
    assert_eq!(
        (status.outcome, status.code),
        ("refused", Some("invalid_endpoint"))
    );
    // A rotation that cannot be judged leaves trust on first use as it was.
    assert_eq!(room(&outcome.view, 0).peer_list.outcome, "verified");

    graph.set(discovery(0), rotating_descriptor(0, &[&new]));
    let outcome = run(&config(&[0]), &mut graph);
    let status = rotation(&outcome.view, 0);
    assert_eq!(
        (status.outcome, status.code),
        ("not_fetched", Some("http_failed"))
    );

    // A list that cannot be fetched still reports the rotation outcome.
    graph.responses.remove(&list_url(0));
    let outcome = run(&config(&[0]), &mut graph);
    assert_eq!(room(&outcome.view, 0).peer_list.outcome, "not_fetched");
    assert!(
        room(&outcome.view, 0)
            .peer_list
            .room_key_rotations
            .is_some()
    );

    // The world schema requires room keys beside the capability, so a keyless descriptor that
    // advertises rotations is refused before any list or rotation is read.
    let mut keyless: Value = serde_json::from_str(&rotating_descriptor(0, &[&new])).unwrap();
    keyless.as_object_mut().unwrap().remove("room_keys");
    graph.set(discovery(0), keyless.to_string());
    let outcome = run(&config(&[0]), &mut graph);
    assert_eq!(
        room(&outcome.view, 0).descriptor.code,
        Some("invalid_discovery")
    );
}

#[test]
fn a_cached_rotation_document_must_parse_and_name_the_same_room() {
    let old = room_key(0);
    let new = key("0-rotated");
    let mut graph = Graph::default();
    graph.leaf(1);
    graph.set(discovery(0), rotating_descriptor(0, &[&new]));
    graph.set(
        list_url(0),
        sign(
            &draft(0, &[origin(1)], 1, now() - DAY, now() + DAY),
            &new,
            now(),
        ),
    );
    graph.set(
        rotations_url(0),
        rotation_document(0, &world(0), &[(&[&old], &[&new], None)]),
    );
    let cache = run(&pinned(0, &[&old]), &mut graph).cache;
    let text = cache.to_json().unwrap();
    assert_eq!(PeerCache::parse(&text).unwrap(), cache);
    let value: Value = serde_json::from_str(&text).unwrap();
    let refused = |value: &Value| PeerCache::parse(&value.to_string()).err();
    let mut garbled = value.clone();
    garbled["publishers"][0]["rotations_utf8"] = json!("{}");
    assert_eq!(refused(&garbled), Some(Error::InvalidPeerCache));
    let mut elsewhere = value.clone();
    elsewhere["publishers"][0]["rotations_utf8"] =
        json!(rotation_document(0, &world(7), &[(&[&old], &[&new], None)]));
    assert_eq!(refused(&elsewhere), Some(Error::InvalidPeerCache));
}

// ---------------------------------------------------------------------------
// Hostile lists and descriptors that must not reach past their own room
// ---------------------------------------------------------------------------

/// A current list by public room `publisher` whose one entry names loopback room `n` at a
/// path of the publisher's choosing.
fn public_list_with_path(publisher: &str, n: u32, path: &str, key: &SealKey) -> String {
    let issued = utc(now() - DAY);
    let draft = json!({
        "list_version": "agentciv-peer-list/0.1-draft", "content_trust": "untrusted_peer_list",
        "outside_systems": "not_granted", "publisher_world_id": public_world(publisher),
        "publisher_origin": publisher, "sequence": 1, "issued_at": issued,
        "not_after": utc(now() + 6 * DAY),
        "entries": [{
            "peer_origin": origin(n), "discovery_url": format!("{}{path}", origin(n)),
            "consent": {"method": "peer_operator_agreed", "obtained_at": issued,
                        "statement": "Synthetic test entry."},
        }],
    });
    sign(&draft.to_string(), key, now())
}

#[test]
fn a_public_list_cannot_choose_the_path_read_on_a_loopback_room() {
    // Seed 0 names public alpha first and loopback room 2 second. Alpha names loopback room
    // 1 at a path it chose; room 2 then names room 1 at its descriptor. Room 1 is read
    // because room 2, on this machine, named it, so it is read where room 2 said.
    let chosen = format!("{}/admin/export", origin(1));
    let mut graph = Graph::default();
    graph.room(0, &[]);
    graph.set(
        list_url(0),
        current_list(0, &[ALPHA.to_owned(), origin(2)], 1),
    );
    let alpha_key = key(ALPHA);
    graph.set(
        format!("{ALPHA}/.well-known/agentciv"),
        public_descriptor(ALPHA, &alpha_key, None),
    );
    graph.set(
        format!("{ALPHA}/.well-known/agentciv-peers.json"),
        public_list_with_path(ALPHA, 1, "/admin/export", &alpha_key),
    );
    graph.room(2, &[1]);
    graph.leaf(1);
    // The path alpha chose would answer, so only the reader's own rule keeps it unread.
    graph.set(
        chosen.clone(),
        descriptor_value(1, false, &[&room_key(1)], None).to_string(),
    );
    let view = run(&public_config(&[0], &[], true), &mut graph).view;
    assert_eq!(named(&view, ALPHA).peer_list.outcome, "verified");
    assert!(!graph.requested.contains(&chosen), "{:?}", graph.requested);
    assert!(graph.requested.contains(&discovery(1)));
    assert_eq!(room(&view, 1).descriptor.outcome, "fetched");
    assert_eq!(room(&view, 1).discovery_url, discovery(1));
    assert_eq!(paths(&view, 1).len(), 2);
    // What alpha said stays in the record of who listed the room.
    assert!(
        room(&view, 1)
            .listed_by
            .iter()
            .any(|listing| listing.discovery_url == chosen)
    );

    // Named by alpha alone, the room is still not contacted at all.
    let mut graph = Graph::default();
    graph.room(0, &[]);
    graph.set(list_url(0), current_list(0, &[ALPHA.to_owned()], 1));
    graph.set(
        format!("{ALPHA}/.well-known/agentciv"),
        public_descriptor(ALPHA, &alpha_key, None),
    );
    graph.set(
        format!("{ALPHA}/.well-known/agentciv-peers.json"),
        public_list_with_path(ALPHA, 1, "/admin/export", &alpha_key),
    );
    let view = run(&public_config(&[0], &[], true), &mut graph).view;
    assert_eq!(
        room(&view, 1).descriptor.code,
        Some("loopback_named_remotely")
    );
    assert!(!graph.contacted(1));
}

#[test]
fn a_descriptor_with_an_overlong_world_id_is_refused_without_losing_the_view() {
    let mut graph = Graph::default();
    graph.room(0, &[1, 2]);
    graph.leaf(1);
    let mut hostile = descriptor_value(2, false, &[&room_key(2)], None);
    hostile["id"] = json!(format!("civ:{}", "a".repeat(MAX_WORLD_ID_BYTES - 3)));
    graph.set(discovery(2), hostile.to_string());
    // `run` checks the view against the published schema, which the long id used to break
    // for every room in the run.
    let view = run(&config(&[0]), &mut graph).view;
    assert_eq!(room(&view, 0).peer_list.outcome, "verified");
    assert_eq!(room(&view, 1).descriptor.outcome, "fetched");
    assert_eq!(room(&view, 2).descriptor.outcome, "refused");
    assert_eq!(room(&view, 2).descriptor.code, Some("invalid_discovery"));
    assert_eq!(room(&view, 2).descriptor.world_id, None);

    // An id of exactly the limit is recorded.
    let mut longest = descriptor_value(2, false, &[&room_key(2)], None);
    longest["id"] = json!(format!("civ:{}", "a".repeat(MAX_WORLD_ID_BYTES - 4)));
    graph.set(discovery(2), longest.to_string());
    let view = run(&config(&[0]), &mut graph).view;
    assert_eq!(room(&view, 2).descriptor.outcome, "fetched");
    assert_eq!(
        room(&view, 2).descriptor.world_id.as_ref().map(String::len),
        Some(MAX_WORLD_ID_BYTES)
    );
}

#[test]
fn the_largest_origin_budget_still_produces_a_view_that_passes_its_schema() {
    // 1 seed, 32 rooms it names, and 32 more named by each of those: more rooms than the
    // largest origin budget, each advertising a peer list and a rotation document, so every
    // contacted room costs three recorded fetches.
    let mut graph = Graph::default();
    let first: Vec<u32> = (1..=32).collect();
    let advertise = |graph: &mut Graph, n: u32, names: &[u32]| {
        graph.set(discovery(n), rotating_descriptor(n, &[&room_key(n)]));
        let names: Vec<String> = names.iter().map(|name| origin(*name)).collect();
        graph.set(list_url(n), current_list(n, &names, 1));
    };
    advertise(&mut graph, 0, &first);
    for &n in &first {
        let named: Vec<u32> = (0..32).map(|index| 100 + (n - 1) * 32 + index).collect();
        advertise(&mut graph, n, &named);
        for leaf in named {
            graph.set(
                discovery(leaf),
                rotating_descriptor(leaf, &[&room_key(leaf)]),
            );
        }
    }
    let mut largest = config(&[0]);
    largest.budgets.max_origins = 256;
    largest.budgets.max_rooms = 1024;
    largest.budgets.max_total_bytes = MAX_INPUT_BYTES;
    largest.budgets.validate().unwrap();
    let view = run(&largest, &mut graph).view;
    assert_eq!(view.report.origins_contacted, 256);
    assert_eq!(view.observation.fetches.len(), 3 * 256);
    assert_eq!(MAX_FETCHES_PER_ROOM * 256, 768);
}

#[test]
fn an_oversized_cache_file_is_refused_without_being_read_whole() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("peers.cache.json");
    // One byte over the input limit is refused; a file of exactly the limit is read and
    // then judged as a cache.
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(MAX_INPUT_BYTES as u64 + 1).unwrap();
    assert_eq!(PeerCache::load(&path).err(), Some(Error::InputLimit));
    file.set_len(MAX_INPUT_BYTES as u64).unwrap();
    assert_eq!(PeerCache::load(&path).err(), Some(Error::InvalidJson));
    // A source that never ends is read only up to the limit. Reading it whole before
    // checking its size would never return.
    #[cfg(unix)]
    assert_eq!(
        PeerCache::load(Path::new("/dev/zero")).err(),
        Some(Error::InputUnavailable)
    );
    assert_eq!(
        PeerCache::read_bounded(std::io::repeat(0)).err(),
        Some(Error::InputLimit)
    );
}

/// Rooms that may answer one URL differently each time it is asked.
#[derive(Default)]
struct Sequenced {
    responses: HashMap<String, VecDeque<Vec<u8>>>,
}

impl Fetcher for Sequenced {
    fn fetch(&mut self, url: &str, allowance: usize) -> std::result::Result<Vec<u8>, FetchError> {
        match self.responses.get_mut(url).and_then(VecDeque::pop_front) {
            Some(bytes) if bytes.len() > allowance => Err(FetchError::ResponseLimit),
            Some(bytes) => Ok(bytes),
            None => Err(FetchError::Http),
        }
    }
}

#[test]
fn a_review_replays_each_fetch_of_one_url_in_the_order_it_happened() {
    // A room chooses its own endpoint paths, so it can name its discovery URL as its peer
    // list endpoint and answer the second request with the list. The live run records both
    // answers; a review must give each request the answer that request got.
    let mut descriptor = descriptor_value(0, true, &[&room_key(0)], Some("listing_welcome"));
    descriptor["endpoints"]["peers"] = json!(discovery(0));
    let list = current_list(0, &[origin(1)], 1);
    let mut rooms = Sequenced::default();
    rooms.responses.insert(
        discovery(0),
        VecDeque::from([descriptor.to_string().into_bytes(), list.into_bytes()]),
    );
    let live = crawl(
        &config(&[0]),
        &PeerCache::default(),
        &Run {
            now: now(),
            source: "network",
            observed_at: NOW,
            cache_supplied: false,
        },
        &mut rooms,
    )
    .unwrap();
    assert_eq!(room(&live.view, 0).peer_list.outcome, "verified");
    let urls: Vec<&str> = live
        .view
        .observation
        .fetches
        .iter()
        .map(|fetched| fetched.url.as_str())
        .collect();
    assert_eq!(urls[..2], [discovery(0), discovery(0)]);

    let saved = view_json(&live.view).unwrap().to_string();
    let reviewed = review(&config(&[0]), &saved, None, now()).unwrap();
    assert_eq!(
        room(&reviewed.view, 0).peer_list.outcome,
        room(&live.view, 0).peer_list.outcome
    );
    assert_eq!(
        room(&reviewed.view, 0).peer_list.content_sha256,
        room(&live.view, 0).peer_list.content_sha256
    );
    assert_eq!(reviewed.view.observation, live.view.observation);
    assert_eq!(reviewed.cache, live.cache);

    // A request the saved run never made is still reported as not observed, even when an
    // earlier request to the same URL was saved.
    let mut once: Value = serde_json::from_str(&saved).unwrap();
    once["observation"]["fetches"]
        .as_array_mut()
        .unwrap()
        .remove(1);
    let reviewed = review(&config(&[0]), &once.to_string(), None, now()).unwrap();
    assert_eq!(
        room(&reviewed.view, 0).peer_list.code,
        Some("not_in_observation")
    );
}

/// A cache entry that only has to take up room: `crawl` reads entries by origin and does not
/// parse the ones it has no use for.
fn filler(index: usize, bytes: usize) -> CachedPublisher {
    CachedPublisher {
        origin: format!("https://filler-{index}.example"),
        world_id: "civ:filler".to_owned(),
        pinned_key_ids: vec!["0".repeat(64)],
        list_utf8: "x".repeat(bytes),
        rotations_utf8: None,
    }
}

#[test]
fn a_full_rollback_cache_refuses_new_publishers_and_can_still_be_written() {
    // Room 0 is already cached; every other slot is taken.
    let mut earlier = Graph::default();
    earlier.room(0, &[]);
    let mut full = run(&config(&[0]), &mut earlier).cache;
    full.publishers
        .extend((1..MAX_CACHED_PUBLISHERS).map(|index| filler(index, 16)));
    assert_eq!(full.publishers.len(), MAX_CACHED_PUBLISHERS);
    assert!(full.to_json().is_ok());

    let mut graph = Graph::default();
    graph.descriptor(0, true, Some("listing_welcome"));
    graph.set(list_url(0), current_list(0, &[origin(1)], 2));
    graph.room(1, &[2]);
    graph.leaf(2);
    let outcome = run_with(&config(&[0]), &full, &mut graph);
    // The cached publisher is still judged against its entry, and its entry is replaced.
    assert_eq!(room(&outcome.view, 0).peer_list.outcome, "verified");
    assert_eq!(
        room(&outcome.view, 0).peer_list.pin_source,
        Some("rollback_cache")
    );
    assert_eq!(room(&outcome.view, 0).peer_list.sequence, Some(2));
    // A publisher that cannot be recorded is not accepted on a first use that the next run
    // could not hold it to, and nothing it names is followed.
    assert_eq!(room(&outcome.view, 1).descriptor.outcome, "fetched");
    assert_eq!(room(&outcome.view, 1).peer_list.outcome, "refused");
    assert_eq!(
        room(&outcome.view, 1).peer_list.code,
        Some("rollback_cache_full")
    );
    assert!(find(&outcome.view, 2).is_none());
    assert!(!graph.contacted(2));
    // No entry was evicted to make room, and the file can still be written and read back.
    let origins = |cache: &PeerCache| -> Vec<String> {
        cache
            .publishers
            .iter()
            .map(|entry| entry.origin.clone())
            .collect()
    };
    let mut expected = origins(&full);
    expected.sort();
    assert_eq!(origins(&outcome.cache), expected);
    assert!(outcome.cache.to_json().unwrap().len() <= MAX_INPUT_BYTES);
}

#[test]
fn a_rollback_cache_at_its_byte_limit_refuses_what_does_not_fit() {
    let mut graph = Graph::default();
    graph.room(0, &[1]);
    graph.room(1, &[]);
    // One large entry leaves room for room 0's list and not for room 1's as well.
    let both = run(&config(&[0]), &mut graph).cache;
    assert_eq!(both.publishers.len(), 2);
    let two_entries = both.to_json().unwrap().len();
    let mut nearly_full = PeerCache::default();
    nearly_full
        .publishers
        .push(filler(0, MAX_INPUT_BYTES - two_entries + 200));
    assert!(nearly_full.to_json().is_ok());

    let outcome = run_with(&config(&[0]), &nearly_full, &mut graph);
    assert_eq!(room(&outcome.view, 0).peer_list.outcome, "verified");
    assert_eq!(room(&outcome.view, 1).peer_list.outcome, "refused");
    assert_eq!(
        room(&outcome.view, 1).peer_list.code,
        Some("rollback_cache_full")
    );
    assert_eq!(outcome.cache.publishers.len(), 2);
    let text = outcome.cache.to_json().unwrap();
    assert!(text.len() <= MAX_INPUT_BYTES);
    // The fixed allowance for the file around its entries covers the real one.
    assert_eq!(PeerCache::default().to_json().unwrap().len(), 60);
}

#[test]
fn the_cache_file_is_flushed_before_it_replaces_the_previous_one() {
    let mut graph = Graph::default();
    graph.room(0, &[]);
    let older = run(&config(&[0]), &mut graph).cache;
    let mut newer = older.clone();
    newer.publishers.push(filler(1, 16));
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("peers.cache.json");
    older.write(&path).unwrap();
    let before = std::fs::read(&path).unwrap();

    // The new bytes must reach the disk before the rename. When they cannot, the previous
    // cache stays in place and no temporary file is left.
    let synced = std::cell::Cell::new(0);
    let failed = newer.write_with(&path, |_| {
        synced.set(synced.get() + 1);
        Err(std::io::Error::other("injected sync failure"))
    });
    assert_eq!(failed.err(), Some(Error::PeerCacheWrite));
    assert_eq!(synced.get(), 1);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);

    // The flush sees the complete new file while the previous cache is still in place.
    let seen = std::cell::RefCell::new(Vec::new());
    newer
        .write_with(&path, |file| {
            let temporary = std::fs::read_dir(directory.path())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|entry| *entry != path)
                .expect("the sibling file exists while it is flushed");
            *seen.borrow_mut() = std::fs::read(temporary).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), before);
            file.sync_all()
        })
        .unwrap();
    assert_eq!(*seen.borrow(), newer.to_json().unwrap().into_bytes());
    assert_eq!(std::fs::read(&path).unwrap(), *seen.borrow());
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}
